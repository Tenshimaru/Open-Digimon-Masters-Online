mod account_repo;
mod asset_repo;
mod cash_shop_repo;
mod character_repo;
mod combine_repo;
mod convert;
mod digi_summon_repo;
mod drop_repo;
mod extra_evolution_repo;
mod feature14_repo;
mod guild_repo;
mod mail_repo;
mod mob_repo;
mod npc_shop_repo;
mod portal_bridge;
mod portal_repo;
mod random_box_repo;

use std::str::FromStr;
use std::time::Duration;

use anyhow::{Context, bail};
use sha2::{Digest, Sha256};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgSslMode};
use sqlx::{ConnectOptions, PgPool};

pub use portal_bridge::PgPortalStore;
pub use portal_repo::{
    PortalCatalogEntry, QuestCatalogEntry, QuestGoalRequirementEntry, QuestRewardItemEntry,
    parse_portal_catalog_json, parse_quest_catalog_json,
};

use self::convert::{access_level_to_i16, u32_to_i32, u64_to_i64};

/// Identifies which server binary is opening the PostgreSQL pool so connection
/// budgets, `application_name`, and catalog bootstrap stay tailored per role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceRole {
    Account,
    Character,
    Game,
}

impl ServiceRole {
    pub fn application_name(self) -> &'static str {
        match self {
            ServiceRole::Account => "odmo-account-service",
            ServiceRole::Character => "odmo-character-service",
            ServiceRole::Game => "odmo-game-service",
        }
    }

    pub fn default_max_connections(self) -> u32 {
        match self {
            ServiceRole::Account => 8,
            ServiceRole::Character => 8,
            ServiceRole::Game => 32,
        }
    }

    pub fn default_min_connections(self) -> u32 {
        match self {
            ServiceRole::Account | ServiceRole::Character => 1,
            ServiceRole::Game => 4,
        }
    }
}

/// Configurable TTL thresholds for the bounded PostgreSQL retention sweeper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetentionConfig {
    pub transfer_ticket_ttl_secs: i64,
    pub game_session_ticket_ttl_secs: i64,
    pub social_notification_ttl_secs: i64,
    pub map_presence_ttl_secs: i64,
    pub batch_limit: i64,
}

impl Default for RetentionConfig {
    fn default() -> Self {
        Self {
            transfer_ticket_ttl_secs: 300,
            game_session_ticket_ttl_secs: 86_400,
            social_notification_ttl_secs: 86_400,
            map_presence_ttl_secs: 300,
            batch_limit: 1_000,
        }
    }
}

/// Row counts removed by a single advisory-locked retention sweep tick.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RetentionSweepReport {
    pub acquired_lock: bool,
    pub transfer_tickets: u64,
    pub game_session_tickets: u64,
    pub social_notifications: u64,
    pub map_presence: u64,
    pub expired_drops: u64,
    pub collected_drops: u64,
    pub expired_mails: u64,
}

impl RetentionSweepReport {
    pub fn total_pruned(&self) -> u64 {
        self.transfer_tickets
            + self.game_session_tickets
            + self.social_notifications
            + self.map_presence
            + self.expired_drops
            + self.collected_drops
            + self.expired_mails
    }
}

#[derive(Debug, Default)]
pub(crate) struct AssetCatalogCache {
    pub(crate) evolution_assets: tokio::sync::OnceCell<Vec<odmo_types::EvolutionAsset>>,
    pub(crate) item_assets: tokio::sync::OnceCell<Vec<odmo_types::ItemAsset>>,
    pub(crate) digimon_assets: tokio::sync::OnceCell<Vec<odmo_types::DigimonAsset>>,
}

/// Lock-free hot-path latency and cache hit-rate counters for PostgreSQL operations.
#[derive(Debug, Default)]
pub(crate) struct PgTelemetry {
    pub(crate) hydrate_calls: std::sync::atomic::AtomicU64,
    pub(crate) hydrate_total_us: std::sync::atomic::AtomicU64,
    pub(crate) asset_cache_hits: std::sync::atomic::AtomicU64,
    pub(crate) asset_cache_misses: std::sync::atomic::AtomicU64,
}

/// Point-in-time snapshot of `PgRepository` hot-path telemetry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PgTelemetrySnapshot {
    pub hydrate_calls: u64,
    pub hydrate_total_us: u64,
    pub hydrate_avg_us: u64,
    pub asset_cache_hits: u64,
    pub asset_cache_misses: u64,
}

#[derive(Debug, Clone)]
pub struct PgRepository {
    pool: PgPool,
    pub(crate) asset_cache: std::sync::Arc<AssetCatalogCache>,
    pub(crate) telemetry: std::sync::Arc<PgTelemetry>,
}

impl PgRepository {
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            asset_cache: std::sync::Arc::new(AssetCatalogCache::default()),
            telemetry: std::sync::Arc::new(PgTelemetry::default()),
        }
    }

    pub async fn health_check(&self) -> anyhow::Result<()> {
        sqlx::query("SELECT 1")
            .execute(&self.pool)
            .await
            .context("PostgreSQL startup health-check failed")?;
        Ok(())
    }

    pub fn telemetry_snapshot(&self) -> PgTelemetrySnapshot {
        let calls = self
            .telemetry
            .hydrate_calls
            .load(std::sync::atomic::Ordering::Relaxed);
        let total_us = self
            .telemetry
            .hydrate_total_us
            .load(std::sync::atomic::Ordering::Relaxed);
        let asset_cache_hits = self
            .telemetry
            .asset_cache_hits
            .load(std::sync::atomic::Ordering::Relaxed);
        let asset_cache_misses = self
            .telemetry
            .asset_cache_misses
            .load(std::sync::atomic::Ordering::Relaxed);
        PgTelemetrySnapshot {
            hydrate_calls: calls,
            hydrate_total_us: total_us,
            hydrate_avg_us: total_us.checked_div(calls).unwrap_or(0),
            asset_cache_hits,
            asset_cache_misses,
        }
    }

    pub async fn open(database_url: &str) -> anyhow::Result<Self> {
        Self::open_for(database_url, ServiceRole::Game).await
    }

    pub async fn open_for(database_url: &str, role: ServiceRole) -> anyhow::Result<Self> {
        let max_connections = parse_env_u32(
            "ODMO_PG_MAX_CONNECTIONS",
            role.default_max_connections(),
            1,
            128,
        )?;
        let min_connections = role.default_min_connections().min(max_connections);
        let acquire_timeout_ms = if std::env::var("ODMO_PG_ACQUIRE_TIMEOUT_SECS").is_ok() {
            parse_env_u64("ODMO_PG_ACQUIRE_TIMEOUT_SECS", 5, 1, 60)?.saturating_mul(1_000)
        } else {
            parse_env_u64("ODMO_PG_ACQUIRE_TIMEOUT_MS", 5_000, 500, 60_000)?
        };
        let slow_query_ms = parse_env_u64("ODMO_PG_SLOW_QUERY_MS", 100, 1, 60_000)?;

        let mut connect_opts = PgConnectOptions::from_str(database_url)
            .context("invalid PostgreSQL connection URL")?
            .application_name(role.application_name())
            .options([
                ("statement_timeout", "10000"),
                ("lock_timeout", "3000"),
                ("idle_in_transaction_session_timeout", "15000"),
            ])
            .log_statements(tracing::log::LevelFilter::Debug)
            .log_slow_statements(
                tracing::log::LevelFilter::Warn,
                Duration::from_millis(slow_query_ms),
            );

        if let Ok(raw_ssl) = std::env::var("ODMO_PG_SSL_MODE") {
            let trimmed = raw_ssl.trim();
            if !trimmed.is_empty() {
                let ssl_mode = PgSslMode::from_str(trimmed).with_context(|| {
                    format!("invalid ODMO_PG_SSL_MODE '{trimmed}' (expected disable|allow|prefer|require|verify-ca|verify-full)")
                })?;
                connect_opts = connect_opts.ssl_mode(ssl_mode);
            }
        }
        if let Ok(cert_path) = std::env::var("ODMO_PG_SSL_ROOT_CERT") {
            let trimmed = cert_path.trim();
            if !trimmed.is_empty() {
                connect_opts = connect_opts.ssl_root_cert(trimmed);
            }
        }

        // Redacted diagnostics: never log raw credentials or passwords.
        tracing::info!(
            service = role.application_name(),
            host = connect_opts.get_host(),
            port = connect_opts.get_port(),
            database = connect_opts.get_database().unwrap_or("postgres"),
            max_connections,
            min_connections,
            acquire_timeout_ms,
            slow_query_ms,
            "opening PostgreSQL connection pool"
        );

        let pool = PgPoolOptions::new()
            .max_connections(max_connections)
            .min_connections(min_connections)
            .acquire_timeout(Duration::from_millis(acquire_timeout_ms))
            .idle_timeout(Duration::from_secs(300))
            .max_lifetime(Duration::from_secs(1800))
            .connect_with(connect_opts)
            .await
            .context("failed to establish PostgreSQL pool")?;

        Ok(Self::new(pool))
    }

    pub fn portal_store(&self) -> PgPortalStore {
        PgPortalStore::new(self.pool.clone())
    }

    pub async fn migrate(&self) -> anyhow::Result<()> {
        let ver = sqlx::query!(
            r#"SELECT current_setting('server_version_num')::int AS "server_version_num!", current_database() AS "db_name!""#
        )
        .fetch_one(&self.pool)
        .await
        .context("failed to query PostgreSQL server version")?;
        let (server_version_num, db_name) = (ver.server_version_num, ver.db_name);

        if server_version_num < 150_000 {
            bail!(
                "PostgreSQL version {server_version_num} on database '{db_name}' is unsupported; \
                 PostgreSQL 15+ (target 16.x) is required"
            );
        }

        sqlx::migrate!("./migrations")
            .run(&self.pool)
            .await
            .context("failed to apply embedded SQLx migrations")?;

        let trgm_version =
            sqlx::query_scalar!("SELECT extversion FROM pg_extension WHERE extname = 'pg_trgm'")
                .fetch_optional(&self.pool)
                .await
                .context("failed to verify pg_trgm extension")?;
        if trgm_version.is_none() {
            bail!("required extension pg_trgm is missing after migrations on '{db_name}'");
        }

        let failed_migrations = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "count!" FROM _sqlx_migrations WHERE NOT success"#
        )
        .fetch_one(&self.pool)
        .await
        .context("failed to audit _sqlx_migrations table")?;
        if failed_migrations > 0 {
            bail!("detected {failed_migrations} failed migration row(s) in _sqlx_migrations");
        }

        Ok(())
    }

    pub async fn prepare_runtime(&self) -> anyhow::Result<()> {
        self.prepare_runtime_for(ServiceRole::Game).await
    }

    pub async fn prepare_runtime_for(&self, role: ServiceRole) -> anyhow::Result<()> {
        if role == ServiceRole::Game {
            self.seed_server_asset_catalogs().await?;
        }
        if matches!(role, ServiceRole::Account | ServiceRole::Game) {
            self.upsert_resource_hash(configured_resource_hash_hex())
                .await?;
        }
        Ok(())
    }

    /// Seed the deterministic demo world directly from `crate::demo_world_snapshot()`
    /// inside a single advisory-locked transaction and advance all serial sequences.
    pub async fn seed_demo_world(&self) -> anyhow::Result<()> {
        let snapshot = crate::demo_world_snapshot();
        let mut tx = self.pool.begin().await?;

        sqlx::query!("SELECT pg_advisory_xact_lock(hashtext('odmo_seed_demo_world'))")
            .execute(&mut *tx)
            .await?;

        let existing =
            sqlx::query_scalar!("SELECT id FROM accounts WHERE LOWER(username) = 'admin' LIMIT 1")
                .fetch_optional(&mut *tx)
                .await?;

        if existing.is_none() {
            // Accounts (deterministic order by id)
            let mut accounts: Vec<_> = snapshot.accounts.values().cloned().collect();
            accounts.sort_by_key(|a| a.id);
            for account in &accounts {
                let id_i64 = u64_to_i64(account.id, "accounts.id")?;
                let susp_secs = account
                    .suspension
                    .as_ref()
                    .map(|s| i64::from(s.remaining_seconds));
                let susp_reason = account.suspension.as_ref().map(|s| s.reason.as_str());
                sqlx::query!(
                    "INSERT INTO accounts \
                     (id, username, password_hash, email, access_level, secondary_password, \
                      suspension_remaining_seconds, suspension_reason) \
                     VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
                    id_i64,
                    &account.username,
                    &account.password_hash,
                    &account.email,
                    access_level_to_i16(account.access_level),
                    account.secondary_password.as_deref(),
                    susp_secs,
                    susp_reason,
                )
                .execute(&mut *tx)
                .await?;
            }

            // Servers
            for server in &snapshot.servers {
                sqlx::query!(
                    "INSERT INTO servers (id, name, maintenance, overloaded, is_new, character_count) \
                     VALUES ($1, $2, $3, $4, $5, $6) \
                     ON CONFLICT (id) DO UPDATE SET \
                       name = EXCLUDED.name, maintenance = EXCLUDED.maintenance, \
                       overloaded = EXCLUDED.overloaded, is_new = EXCLUDED.is_new, \
                       character_count = EXCLUDED.character_count",
                    u32_to_i32(server.id, "servers.id")?,
                    &server.name,
                    server.maintenance,
                    server.overloaded,
                    server.is_new,
                    i16::from(server.character_count),
                )
                .execute(&mut *tx)
                .await?;
            }

            // Characters (deterministic order by id)
            let mut characters: Vec<_> = snapshot
                .characters_by_account
                .values()
                .flatten()
                .cloned()
                .collect();
            characters.sort_by_key(|c| c.id);
            for mut ch in characters {
                ch.digivice.normalize();
                sqlx::query!(
                    "INSERT INTO characters ( \
                         id, account_id, slot, name, model, level, current_experience, \
                         general_handler, partner_handler, \
                         current_map_id, current_x, current_y, current_z, \
                         partner_current_x, partner_current_y, partner_current_z, \
                         hp, ds, current_hp, current_ds, state, channel, current_condition, \
                         xgauge, xcrystals, bits, server_experience, premium, silk, membership_seconds, \
                         digimon_slots, archive_slots, current_title, damage_skin_id, deck_buff_id, jump_booster_count, \
                         partner_current_slot, partner_name, partner_level, partner_model, partner_current_type, \
                         partner_hp, partner_ds, partner_current_hp, partner_current_ds, \
                         partner_exp, partner_transcendence_exp, partner_memory_skills, \
                         inventory, warehouse, extra_inventory, account_warehouse, seal_list, \
                         guild_snapshot, xai_snapshot, active_buffs, friends, foes, friended_character_ids, \
                         friend_list, map_regions, equipment, digivice, daily_reward, attendance, \
                         available_channels, partner_slots, encyclopedia, union_hack_slots, quest_progress, \
                         npc_repurchase_log, hatch_state, digimon_archive, user_settings, owned_titles, \
                         cash_shop_history, reward_storage, gift_storage, tamer_shop_listings, season_pass \
                     ) VALUES ( \
                         $1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20, \
                         $21,$22,$23,$24,$25,$26,$27,$28,$29,$30,$31,$32,$33,$34,$35,$36,$37,$38,$39,$40, \
                         $41,$42,$43,$44,$45,$46,$47,$48,$49,$50,$51,$52,$53,$54,$55,$56,$57,$58,$59,$60, \
                         $61,$62,$63,$64,$65,$66,$67,$68,$69,$70,$71,$72,$73,$74,$75,$76,$77,$78,$79,$80 \
                     )",
                    u64_to_i64(ch.id, "characters.id")?,
                    u64_to_i64(ch.account_id, "characters.account_id")?,
                    i16::from(ch.slot),
                    &ch.name,
                    ch.model,
                    i16::from(ch.level.max(1)),
                    ch.current_experience.max(0),
                    u32_to_i32(ch.general_handler, "characters.general_handler")?,
                    u32_to_i32(ch.partner_handler, "characters.partner_handler")?,
                    ch.map_id,
                    ch.x,
                    ch.y,
                    ch.z,
                    ch.partner_x,
                    ch.partner_y,
                    ch.partner_z,
                    ch.hp.max(1),
                    ch.ds.max(1),
                    ch.current_hp.max(0),
                    ch.current_ds.max(0),
                    0i16,
                    i16::from(ch.channel),
                    ch.current_condition,
                    ch.current_xgauge.max(0),
                    ch.current_xcrystals.max(0),
                    ch.inventory_bits.max(0),
                    ch.server_experience.max(0),
                    ch.premium.max(0),
                    ch.silk.max(0),
                    i64::from(ch.membership_seconds),
                    i16::from(ch.digimon_slots.max(1)),
                    ch.archive_slots.max(0),
                    i32::from(ch.current_title),
                    ch.damage_skin_id,
                    ch.deck_buff_id,
                    ch.jump_booster_count.max(0),
                    i16::from(ch.partner_current_slot.max(1)),
                    &ch.partner_name,
                    i16::from(ch.partner_level.max(1)),
                    ch.partner_model,
                    ch.partner_current_type,
                    ch.partner_hp.max(1),
                    ch.partner_ds.max(1),
                    ch.partner_current_hp.max(0),
                    ch.partner_current_ds.max(0),
                    ch.partner_current_experience.max(0),
                    ch.partner_transcendence_experience.max(0),
                    serde_json::to_value(ch.partner_memory_skills)?,
                    serde_json::to_value(&ch.inventory)?,
                    serde_json::to_value(&ch.warehouse)?,
                    serde_json::to_value(&ch.extra_inventory)?,
                    ch.account_warehouse.as_ref().map(serde_json::to_value).transpose()?,
                    serde_json::to_value(&ch.seal_list)?,
                    ch.guild.as_ref().map(serde_json::to_value).transpose()?,
                    ch.xai.as_ref().map(serde_json::to_value).transpose()?,
                    serde_json::to_value(&ch.active_buffs)?,
                    serde_json::to_value(&ch.friends)?,
                    serde_json::to_value(&ch.foes)?,
                    serde_json::to_value(&ch.friended_character_ids)?,
                    serde_json::to_value(&ch.friend_list)?,
                    serde_json::to_value(&ch.map_region)?,
                    serde_json::to_value(&ch.equipment)?,
                    serde_json::to_value(&ch.digivice)?,
                    serde_json::to_value(&ch.daily_reward)?,
                    serde_json::to_value(&ch.attendance)?,
                    serde_json::to_value(&ch.available_channels)?,
                    serde_json::to_value(&ch.partner_slots)?,
                    serde_json::to_value(&ch.encyclopedia)?,
                    serde_json::to_value(&ch.union_hack_slots)?,
                    serde_json::to_value(&ch.quest_progress)?,
                    serde_json::to_value(&ch.npc_repurchase_log)?,
                    serde_json::to_value(&ch.hatch_state)?,
                    serde_json::to_value(&ch.digimon_archive)?,
                    serde_json::to_value(&ch.user_settings)?,
                    serde_json::to_value(&ch.owned_titles)?,
                    serde_json::to_value(&ch.cash_shop_history)?,
                    serde_json::to_value(&ch.reward_storage)?,
                    serde_json::to_value(&ch.gift_storage)?,
                    serde_json::to_value(&ch.tamer_shop_listings)?,
                    serde_json::to_value(&ch.season_pass)?,
                )
                .execute(&mut *tx)
                .await?;
            }

            // Mobs (explicit IDs 400, 401 matching JSON seed)
            let mut mobs: Vec<_> = snapshot.mobs_by_map.values().flatten().cloned().collect();
            mobs.sort_by_key(|m| m.id);
            for mob in &mobs {
                sqlx::query!(
                    "INSERT INTO map_mobs \
                     (id, map_id, channel, handler, type_id, model, name, level, \
                      x, y, previous_x, previous_y, current_hp, max_hp, alive, respawn, active_debuffs) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17)",
                    u64_to_i64(mob.id, "map_mobs.id")?,
                    mob.map_id,
                    i16::from(mob.channel),
                    u32_to_i32(mob.handler, "map_mobs.handler")?,
                    mob.type_id,
                    mob.model,
                    &mob.name,
                    i16::from(mob.level.max(1)),
                    mob.x,
                    mob.y,
                    mob.previous_x,
                    mob.previous_y,
                    mob.current_hp.max(0),
                    mob.max_hp.max(1),
                    mob.current_hp > 0,
                    mob.respawn,
                    serde_json::to_value(&mob.active_debuffs)?,
                )
                .execute(&mut *tx)
                .await?;
            }

            // Drops (explicit IDs 500, 501 with nullable owner_character_id FK)
            let mut drops: Vec<_> = snapshot.drops_by_map.values().flatten().cloned().collect();
            drops.sort_by_key(|d| d.id);
            for drop in &drops {
                let owner_char_id = if drop.owner_id == 0 {
                    None
                } else {
                    Some(u64_to_i64(drop.owner_id, "map_drops.owner_character_id")?)
                };
                sqlx::query!(
                    "INSERT INTO map_drops \
                     (id, map_id, channel, handler, owner_character_id, owner_handler, \
                      item_id, amount, x, y, owner_expires_at_unix, expires_at_unix, \
                      bits_drop, no_owner, collected) \
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15)",
                    u64_to_i64(drop.id, "map_drops.id")?,
                    drop.map_id,
                    i16::from(drop.channel),
                    u32_to_i32(drop.handler, "map_drops.handler")?,
                    owner_char_id,
                    u32_to_i32(drop.owner_handler, "map_drops.owner_handler")?,
                    drop.item_id,
                    drop.amount.max(1),
                    drop.x,
                    drop.y,
                    u64_to_i64(
                        drop.owner_expires_at_unix,
                        "map_drops.owner_expires_at_unix",
                    )?,
                    u64_to_i64(drop.expires_at_unix, "map_drops.expires_at_unix")?,
                    drop.bits_drop,
                    drop.no_owner,
                    drop.collected,
                )
                .execute(&mut *tx)
                .await?;
            }

            // Advance all serial sequences past explicit demo IDs so subsequent INSERTs never collide.
            sqlx::query!(
                "SELECT setval(pg_get_serial_sequence('accounts', 'id'), COALESCE((SELECT MAX(id) FROM accounts), 1), true)"
            )
            .fetch_one(&mut *tx)
            .await?;
            sqlx::query!(
                "SELECT setval(pg_get_serial_sequence('characters', 'id'), COALESCE((SELECT MAX(id) FROM characters), 1), true)"
            )
            .fetch_one(&mut *tx)
            .await?;
            sqlx::query!(
                "SELECT setval(pg_get_serial_sequence('map_mobs', 'id'), COALESCE((SELECT MAX(id) FROM map_mobs), 1), true)"
            )
            .fetch_one(&mut *tx)
            .await?;
            sqlx::query!(
                "SELECT setval(pg_get_serial_sequence('map_drops', 'id'), COALESCE((SELECT MAX(id) FROM map_drops), 1), true)"
            )
            .fetch_one(&mut *tx)
            .await?;
            sqlx::query!(
                "SELECT setval('character_general_handler_seq', GREATEST(COALESCE((SELECT MAX(general_handler) FROM characters), 14000), 14000), true)"
            )
            .fetch_one(&mut *tx)
            .await?;
        }

        // Seed gameplay catalogs idempotently from the single-source WorldSnapshot::demo().
        seed_digi_summon_demo_tx(&mut tx, &snapshot.digi_summon_products).await?;
        seed_extra_evolution_demo_tx(&mut tx, &snapshot.extra_evolution_npcs).await?;
        seed_combine_demo_tx(&mut tx, 0, &snapshot.digi_combine_catalog).await?;
        seed_combine_demo_tx(&mut tx, 1, &snapshot.union_combine_catalog).await?;

        let hash_hex = configured_resource_hash_hex().or(snapshot.resource_hash_hex);
        if let Some(hash_hex) = hash_hex.filter(|v| !v.trim().is_empty()) {
            sqlx::query!(
                "INSERT INTO server_config (key, value) VALUES ('resource_hash_hex', $1) \
                 ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value",
                &hash_hex,
            )
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
    }

    async fn seed_server_asset_catalogs(&self) -> anyhow::Result<()> {
        const CHUNK_SIZE: usize = 500;
        let digest = crate::server_asset_catalogs_sha256()?;

        let mut tx = self.pool.begin().await?;
        sqlx::query!("SELECT pg_advisory_xact_lock(hashtext('odmo_seed_asset_catalogs'))")
            .execute(&mut *tx)
            .await?;
        sqlx::query!("SET LOCAL statement_timeout = '60s'")
            .execute(&mut *tx)
            .await?;

        let existing_digest = sqlx::query_scalar!(
            "SELECT value FROM server_config WHERE key = 'asset_catalog_sha256'"
        )
        .fetch_optional(&mut *tx)
        .await?;

        let evo_cnt = sqlx::query_scalar!(r#"SELECT COUNT(*) AS "count!" FROM evolution_assets"#)
            .fetch_one(&mut *tx)
            .await?;
        let item_cnt = sqlx::query_scalar!(r#"SELECT COUNT(*) AS "count!" FROM item_assets"#)
            .fetch_one(&mut *tx)
            .await?;
        let digi_cnt = sqlx::query_scalar!(r#"SELECT COUNT(*) AS "count!" FROM digimon_assets"#)
            .fetch_one(&mut *tx)
            .await?;

        if existing_digest.as_deref() == Some(digest.as_str())
            && evo_cnt > 0
            && item_cnt > 0
            && digi_cnt > 0
        {
            tx.commit().await?;
            return Ok(());
        }

        let evolution_assets = crate::load_evolution_asset_catalog()?;
        let item_assets = crate::load_item_asset_catalog()?;
        let digimon_assets = crate::load_digimon_asset_catalog()?;

        sqlx::query!("TRUNCATE TABLE evolution_assets, item_assets, digimon_assets")
            .execute(&mut *tx)
            .await?;

        for chunk in evolution_assets.chunks(CHUNK_SIZE) {
            let mut ids = Vec::with_capacity(chunk.len());
            let mut payloads = Vec::with_capacity(chunk.len());
            for asset in chunk {
                ids.push(asset.base_type);
                payloads.push(serde_json::to_value(asset)?);
            }
            sqlx::query!(
                "INSERT INTO evolution_assets (base_type, payload) \
                 SELECT * FROM UNNEST($1::int4[], $2::jsonb[]) \
                 ON CONFLICT (base_type) DO UPDATE SET payload = EXCLUDED.payload",
                &ids,
                &payloads,
            )
            .execute(&mut *tx)
            .await?;
        }

        for chunk in item_assets.chunks(CHUNK_SIZE) {
            let mut ids = Vec::with_capacity(chunk.len());
            let mut payloads = Vec::with_capacity(chunk.len());
            for asset in chunk {
                ids.push(asset.item_id);
                payloads.push(serde_json::to_value(asset)?);
            }
            sqlx::query!(
                "INSERT INTO item_assets (item_id, payload) \
                 SELECT * FROM UNNEST($1::int4[], $2::jsonb[]) \
                 ON CONFLICT (item_id) DO UPDATE SET payload = EXCLUDED.payload",
                &ids,
                &payloads,
            )
            .execute(&mut *tx)
            .await?;
        }

        for chunk in digimon_assets.chunks(CHUNK_SIZE) {
            let mut ids = Vec::with_capacity(chunk.len());
            let mut payloads = Vec::with_capacity(chunk.len());
            for asset in chunk {
                ids.push(asset.digimon_id);
                payloads.push(serde_json::to_value(asset)?);
            }
            sqlx::query!(
                "INSERT INTO digimon_assets (digimon_id, payload) \
                 SELECT * FROM UNNEST($1::int4[], $2::jsonb[]) \
                 ON CONFLICT (digimon_id) DO UPDATE SET payload = EXCLUDED.payload",
                &ids,
                &payloads,
            )
            .execute(&mut *tx)
            .await?;
        }

        sqlx::query!(
            "INSERT INTO server_config (key, value) VALUES ('asset_catalog_sha256', $1) \
             ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value",
            &digest,
        )
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(())
    }

    /// Runs one leader-serialized, bounded retention sweep across all transient
    /// portal bridge tables, expired/collected ground drops, and expired mails.
    pub async fn run_retention_sweep(
        &self,
        config: &RetentionConfig,
        now_unix: u64,
    ) -> anyhow::Result<RetentionSweepReport> {
        let now_i64 = u64_to_i64(now_unix, "retention.now_unix")?;
        let batch = config.batch_limit.max(1);
        let mut tx = self.pool.begin().await?;

        let acquired = sqlx::query_scalar!(
            r#"SELECT pg_try_advisory_xact_lock(hashtext('odmo_retention_sweep')) AS "acquired!""#
        )
        .fetch_one(&mut *tx)
        .await?;
        if !acquired {
            tx.rollback().await?;
            return Ok(RetentionSweepReport::default());
        }

        let transfer_tickets = sqlx::query!(
            "DELETE FROM transfer_tickets \
             WHERE account_id IN ( \
                 SELECT account_id FROM transfer_tickets \
                 WHERE created_at < NOW() - make_interval(secs => $1::double precision) \
                 LIMIT $2 \
             )",
            config.transfer_ticket_ttl_secs as f64,
            batch,
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();

        let game_session_tickets = sqlx::query!(
            "DELETE FROM game_session_tickets \
             WHERE account_id IN ( \
                 SELECT account_id FROM game_session_tickets \
                 WHERE created_at < NOW() - make_interval(secs => $1::double precision) \
                 LIMIT $2 \
             )",
            config.game_session_ticket_ttl_secs as f64,
            batch,
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();

        let social_notifications = sqlx::query!(
            "DELETE FROM social_notifications \
             WHERE id IN ( \
                 SELECT id FROM social_notifications \
                 WHERE created_at < NOW() - make_interval(secs => $1::double precision) \
                 LIMIT $2 \
             )",
            config.social_notification_ttl_secs as f64,
            batch,
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();

        let map_presence = sqlx::query!(
            "DELETE FROM map_presence \
             WHERE character_id IN ( \
                 SELECT character_id FROM map_presence \
                 WHERE updated_at < NOW() - make_interval(secs => $1::double precision) \
                 LIMIT $2 \
             )",
            config.map_presence_ttl_secs as f64,
            batch,
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();

        let expired_drops = sqlx::query!(
            "DELETE FROM map_drops \
             WHERE id IN ( \
                 SELECT id FROM map_drops \
                 WHERE NOT collected AND expires_at_unix > 0 AND expires_at_unix <= $1 \
                 LIMIT $2 \
             )",
            now_i64,
            batch,
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();

        let collected_drops = sqlx::query!(
            "DELETE FROM map_drops \
             WHERE id IN ( \
                 SELECT id FROM map_drops WHERE collected LIMIT $1 \
             )",
            batch,
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();

        let expired_mails = sqlx::query!(
            "DELETE FROM mails \
             WHERE id IN ( \
                 SELECT id FROM mails \
                 WHERE expires_at_unix > 0 AND expires_at_unix <= $1 \
                 LIMIT $2 \
             )",
            now_i64,
            batch,
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();

        tx.commit().await?;

        Ok(RetentionSweepReport {
            acquired_lock: true,
            transfer_tickets,
            game_session_tickets,
            social_notifications,
            map_presence,
            expired_drops,
            collected_drops,
            expired_mails,
        })
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    async fn upsert_resource_hash(&self, hash_hex: Option<String>) -> anyhow::Result<()> {
        let Some(hash_hex) = hash_hex.filter(|value| !value.trim().is_empty()) else {
            return Ok(());
        };

        sqlx::query!(
            "INSERT INTO server_config (key, value) VALUES ('resource_hash_hex', $1) \
             ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value",
            hash_hex,
        )
        .execute(&self.pool)
        .await?;

        Ok(())
    }
}

async fn seed_digi_summon_demo_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    products: &[odmo_types::DigiSummonProduct],
) -> anyhow::Result<()> {
    for product in products {
        let existing = sqlx::query_scalar!(
            "SELECT id FROM digi_summon_products WHERE product_id = $1",
            product.product_id,
        )
        .fetch_optional(&mut **tx)
        .await?;
        if existing.is_some() {
            continue;
        }

        let product_row_id = sqlx::query_scalar!(
            "INSERT INTO digi_summon_products \
             (product_id, string_id, draw_count, rank, remaining_daily_limit, icon, name, description) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8) RETURNING id",
            product.product_id,
            product.string_id,
            product.draw_count.max(1),
            product.rank.max(0),
            product.remaining_daily_limit.max(0),
            &product.icon,
            &product.name,
            &product.description,
        )
        .fetch_one(&mut **tx)
        .await?;

        for ticket in &product.tickets {
            sqlx::query!(
                "INSERT INTO digi_summon_tickets (product_row_id, item_id, cost) \
                 VALUES ($1, $2, $3)",
                product_row_id,
                ticket.item_id,
                ticket.cost.max(1),
            )
            .execute(&mut **tx)
            .await?;
        }

        for reward in &product.rewards {
            sqlx::query!(
                "INSERT INTO digi_summon_rewards \
                 (product_row_id, item_list_id, item_id, grade, amount, weight, reward_group, group_code) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
                product_row_id,
                reward.item_list_id,
                reward.item_id,
                reward.grade.max(0),
                reward.amount.max(1),
                reward.weight.max(0),
                reward.group,
                reward.group_code,
            )
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}

async fn seed_extra_evolution_demo_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    npcs: &[odmo_types::ExtraEvolutionNpc],
) -> anyhow::Result<()> {
    for npc in npcs {
        let existing = sqlx::query_scalar!(
            "SELECT id FROM extra_evolution_npcs WHERE npc_id = $1",
            npc.npc_id,
        )
        .fetch_optional(&mut **tx)
        .await?;
        if existing.is_some() {
            continue;
        }

        let npc_row_id = sqlx::query_scalar!(
            "INSERT INTO extra_evolution_npcs (npc_id) VALUES ($1) RETURNING id",
            npc.npc_id,
        )
        .fetch_one(&mut **tx)
        .await?;

        for recipe in &npc.recipes {
            let recipe_row_id = sqlx::query_scalar!(
                "INSERT INTO extra_evolution_recipes \
                 (npc_row_id, exchange_type, object_id, material_type, need_material_value, price, way_type) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7) RETURNING id",
                npc_row_id,
                i32::from(recipe.exchange_type),
                recipe.object_id,
                i32::from(recipe.material_type),
                recipe.need_material_value.max(0),
                recipe.price.max(0),
                i32::from(recipe.way_type),
            )
            .fetch_one(&mut **tx)
            .await?;

            for mat in &recipe.main_materials {
                sqlx::query!(
                    "INSERT INTO extra_evolution_materials (recipe_row_id, material_scope, material_id, amount) \
                     VALUES ($1, 1, $2, $3)",
                    recipe_row_id,
                    mat.material_id,
                    mat.amount.max(1),
                )
                .execute(&mut **tx)
                .await?;
            }
            for mat in &recipe.sub_materials {
                sqlx::query!(
                    "INSERT INTO extra_evolution_materials (recipe_row_id, material_scope, material_id, amount) \
                     VALUES ($1, 2, $2, $3)",
                    recipe_row_id,
                    mat.material_id,
                    mat.amount.max(1),
                )
                .execute(&mut **tx)
                .await?;
            }
        }
    }
    Ok(())
}

async fn seed_combine_demo_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    variant: i16,
    catalog: &odmo_types::DigiCombineCatalog,
) -> anyhow::Result<()> {
    let existing = sqlx::query_scalar!(
        "SELECT id FROM combine_ranks WHERE variant = $1 LIMIT 1",
        variant,
    )
    .fetch_optional(&mut **tx)
    .await?;
    if existing.is_some() {
        return Ok(());
    }

    for rank in &catalog.rank_rows {
        let rank_row_id = sqlx::query_scalar!(
            "INSERT INTO combine_ranks (variant, ceiling_type, weight) VALUES ($1,$2,$3) RETURNING id",
            variant,
            i16::from(rank.ceiling_type),
            i64::from(rank.weight),
        )
        .fetch_one(&mut **tx)
        .await?;

        for reward in &rank.rewards {
            sqlx::query!(
                "INSERT INTO combine_rank_rewards (rank_row_id, item_id, amount, grade) \
                 VALUES ($1,$2,$3,$4)",
                rank_row_id,
                reward.item_id,
                i32::from(reward.amount.max(1)),
                i16::from(reward.grade),
            )
            .execute(&mut **tx)
            .await?;
        }
    }

    for item in &catalog.item_list {
        sqlx::query!(
            "INSERT INTO combine_items (variant, item_id, group_id) VALUES ($1,$2,$3) \
             ON CONFLICT (variant, item_id, group_id) DO NOTHING",
            variant,
            item.item_id,
            item.group_id,
        )
        .execute(&mut **tx)
        .await?;
    }

    for group in &catalog.item_groups {
        let group_row_id = sqlx::query_scalar!(
            "INSERT INTO combine_groups (variant, group_id) VALUES ($1,$2) RETURNING id",
            variant,
            group.group_id,
        )
        .fetch_one(&mut **tx)
        .await?;

        for &member_id in &group.members {
            sqlx::query!(
                "INSERT INTO combine_group_members (group_row_id, member_id) VALUES ($1,$2) \
                 ON CONFLICT (group_row_id, member_id) DO NOTHING",
                group_row_id,
                member_id,
            )
            .execute(&mut **tx)
            .await?;
        }
    }

    for ceil in &catalog.ceil_groups {
        let ceil_row_id = sqlx::query_scalar!(
            "INSERT INTO combine_ceils (variant, ceiling_type) VALUES ($1,$2) RETURNING id",
            variant,
            i16::from(ceil.ceiling_type),
        )
        .fetch_one(&mut **tx)
        .await?;

        for entry in &ceil.entries {
            sqlx::query!(
                "INSERT INTO combine_ceil_entries (ceil_row_id, tier, value_a, value_b) \
                 VALUES ($1,$2,$3,$4) ON CONFLICT (ceil_row_id, tier) DO NOTHING",
                ceil_row_id,
                i16::from(entry.tier),
                i16::from(entry.value_a),
                i32::from(entry.value_b),
            )
            .execute(&mut **tx)
            .await?;
        }
    }

    Ok(())
}

fn configured_resource_hash_hex() -> Option<String> {
    std::env::var("ODMO_RESOURCE_HASH_HEX")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn parse_env_u32(name: &str, default: u32, min: u32, max: u32) -> anyhow::Result<u32> {
    match std::env::var(name) {
        Ok(raw) if !raw.trim().is_empty() => {
            let val: u32 = raw
                .trim()
                .parse()
                .with_context(|| format!("invalid integer for {name}='{raw}'"))?;
            if !(min..=max).contains(&val) {
                bail!("{name}={val} out of allowed range [{min}..={max}]");
            }
            Ok(val)
        }
        _ => Ok(default),
    }
}

fn parse_env_u64(name: &str, default: u64, min: u64, max: u64) -> anyhow::Result<u64> {
    match std::env::var(name) {
        Ok(raw) if !raw.trim().is_empty() => {
            let val: u64 = raw
                .trim()
                .parse()
                .with_context(|| format!("invalid integer for {name}='{raw}'"))?;
            if !(min..=max).contains(&val) {
                bail!("{name}={val} out of allowed range [{min}..={max}]");
            }
            Ok(val)
        }
        _ => Ok(default),
    }
}

pub(crate) fn compute_catalog_sha256(parts: &[&[u8]]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part);
    }
    let bytes = hasher.finalize();
    let mut hex = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

#[cfg(test)]
mod migration_tests {
    use std::path::PathBuf;

    #[test]
    fn migrations_are_monotonically_numbered_non_empty_and_use_idempotent_ddl() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("migrations");
        let mut files: Vec<String> = std::fs::read_dir(&dir)
            .expect("migrations directory must exist")
            .filter_map(|entry| {
                let name = entry.ok()?.file_name().to_string_lossy().into_owned();
                name.ends_with(".sql").then_some(name)
            })
            .collect();
        files.sort();
        assert!(
            files.len() >= 11,
            "expected at least 11 SQL migrations, found {}",
            files.len()
        );

        for (idx, file_name) in files.iter().enumerate() {
            let expected_prefix = format!("{:03}_", idx + 1);
            assert!(
                file_name.starts_with(&expected_prefix),
                "migration '{file_name}' must start with monotonic prefix '{expected_prefix}'"
            );
            let content = std::fs::read_to_string(dir.join(file_name))
                .expect("migration file must be readable UTF-8");
            assert!(
                !content.trim().is_empty(),
                "migration '{file_name}' must not be empty"
            );

            for (line_no, raw_line) in content.lines().enumerate() {
                let code = raw_line.split("--").next().unwrap_or("").trim();
                let upper = code.to_ascii_uppercase();
                for keyword in ["CREATE TABLE ", "CREATE INDEX ", "CREATE UNIQUE INDEX "] {
                    if upper.starts_with(keyword) {
                        assert!(
                            upper.contains("IF NOT EXISTS"),
                            "non-idempotent DDL in {file_name}:{}: {code}",
                            line_no + 1
                        );
                    }
                }
            }
        }
    }
}
