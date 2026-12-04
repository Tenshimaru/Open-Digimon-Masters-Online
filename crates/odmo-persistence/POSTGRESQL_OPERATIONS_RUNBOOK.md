# ODMO PostgreSQL 16 Production Operations Runbook & Legacy JSONB Deprecation Audit

This runbook documents the production deployment, connection-pool tuning, observability, backup/recovery, and legacy JSONB deprecation status for the ODMO Rust server workspace (`odmo-account-service`, `odmo-character-service`, `odmo-game-service`).

---

## 1. Legacy JSONB Deprecation Audit

All hot-churn JSONB aggregates on `characters` and `guilds` have been normalized in migrations `008_normalize_hot_aggregates.sql` and `009_backfill_hot_aggregates.sql`, with 100% normalized read-path hydration verified by `crates/odmo-persistence/tests/pg_normalized_parity.rs` (which wipes every legacy JSONB column and asserts full round-trip fidelity) and `crates/odmo-persistence/tests/pg_explain.rs` (`20/20` hot queries with `0` sequential scans).

| Legacy Column | Normalized Replacement | Write Path | Read Path | Safe Deprecation Gate |
|---|---|---|---|---|
| `guilds.snapshot` | `guilds.{level,current_experience,extra_slots,rank_position}` + `guild_members`, `guild_authorities`, `guild_history` | Dual-write (`pg/guild_repo.rs`) | Normalized-first (`load_guilds`) | Drop after 1 full release cycle with `009` applied |
| `characters.partner_slots` | `character_partners` (unique partial index on `is_active`) | Dual-write (`update_partner_roster`) | Normalized-first (`hydrate_character_normalized`) | Drop after all partner mutators write `character_partners` |
| `characters.inventory`, `warehouse`, `extra_inventory` | `character_containers` + `character_items` (`69B` `record_bytes`) | Dual-write (`sync_character_container`) | Normalized-first (`hydrate_character_normalized`) | Drop after 1 full release cycle with `009` applied |
| `characters.account_warehouse` | `account_warehouses` + `account_warehouse_items` (`69B` `record_bytes`) | Dual-write (`sync_account_warehouse`) | Normalized-first (`hydrate_character_normalized`) | Drop after 1 full release cycle with `009` applied |
| `characters.seal_list` | `character_seals` (unique partial index on `is_leader`) | Dual-write (`update_seal_list`) | Normalized-first (`hydrate_character_normalized`) | Drop after 1 full release cycle with `009` applied |
| `characters.quest_progress` | `character_active_quests` + `characters.completed_quests_bitmap` (`1152B`) | Dual-write (`update_quest_progress`) | Normalized-first (`row_to_character` + `hydrate_character_normalized`) | Retain `daily_quest_data` until normalized or dropped |
| `characters.map_regions` | `characters.map_regions_bytes` (`319B` `BYTEA`) | Dual-write (`update_character_map_region_bit`) | Normalized-first (`row_to_character`) | Drop after 1 full release cycle with `009` applied |

---

## 2. Production PostgreSQL 16 Pool & Configuration Tuning

### Service Connection Budgets (`crates/odmo-persistence/src/pg/mod.rs`)
- `odmo-account-service`: `default_max_connections = 8`, `min = 1`
- `odmo-character-service`: `default_max_connections = 8`, `min = 1`
- `odmo-game-service`: `default_max_connections = 32`, `min = 4`

### Environment Variables
| Variable | Default | Bounds / Notes |
|---|---|---|
| `DATABASE_URL` | Required for PG | `postgres://user:pass@host:5432/odmo` |
| `ODMO_PG_MAX_CONNECTIONS` | Role default (`8`/`32`) | `1..=128` |
| `ODMO_PG_ACQUIRE_TIMEOUT_SECS` | `5` (or `ODMO_PG_ACQUIRE_TIMEOUT_MS=5000`) | `1..=60` seconds |
| `ODMO_PG_SLOW_QUERY_MS` | `100` | `1..=60000` ms (`WARN` log threshold) |
| `ODMO_PG_SSL_MODE` | Unset (libpq default) | `disable\|allow\|prefer\|require\|verify-ca\|verify-full` |
| `ODMO_PG_SSL_ROOT_CERT` | Unset | Path to CA certificate bundle |
| `ODMO_PG_RETENTION_INTERVAL_SECS` | `60` | `0` disables background retention sweeper |

### Session-Level Safety Guards (Enforced on Every Connection)
- `statement_timeout = 10000` (10s)
- `lock_timeout = 3000` (3s)
- `idle_in_transaction_session_timeout = 15000` (15s)

### Recommended `postgresql.conf` Baseline (16 GB RAM Host)
```ini
max_connections = 100
shared_buffers = 4GB
effective_cache_size = 12GB
work_mem = 16MB
maintenance_work_mem = 512MB
wal_level = replica
max_wal_size = 4GB
checkpoint_completion_target = 0.9
random_page_cost = 1.1
autovacuum_vacuum_scale_factor = 0.05
autovacuum_analyze_scale_factor = 0.02
```

---

## 3. Startup Health-Checks, Observability & Graceful Shutdown

- **Startup Health-Check**: All three services execute `PgRepository::health_check()` (`SELECT 1`) before binding TCP listeners and log `PostgreSQL pool health-check OK`.
- **Hot-Path Telemetry**: `PgRepository::telemetry_snapshot()` exposes lock-free counters (`hydrate_calls`, `hydrate_avg_us`, `asset_cache_hits`, `asset_cache_misses`), logged periodically by `odmo-game-service` and on shutdown by all three services.
- **Graceful Shutdown**: All three services trap `SIGINT` / `Ctrl-C` (`tokio::signal::ctrl_c()`), stop accepting new TCP connections, drain active session state, emit final telemetry, and close the `PgPool` cleanly.

---

## 4. Migrations, Offline SQLx Verification & Backups

- **Migrations**: Apply idempotently via `sqlx migrate run` (migrations `001` through `009`).
- **Offline Build Verification**: Run `pwsh -File scripts/prepare_sqlx_offline.ps1` against an ephemeral PG 16 instance whenever SQL queries change, then verify `SQLX_OFFLINE=true RUSTFLAGS="-D warnings" cargo test --workspace -- --test-threads=1`.
- **Logical Backup**:
  ```bash
  pg_dump -Fc --no-owner --no-privileges "$DATABASE_URL" -f odmo_$(date +%Y%m%d_%H%M%S).dump
  ```
- **Point-in-Time Recovery (PITR)**: Enable `archive_mode = on` with `archive_command` shipping WAL segments to durable object storage alongside daily `pg_basebackup -Ft -z` snapshots.
