#[allow(dead_code)]
mod support;

use sqlx::Row;
use support::TestDb;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hot_queries_use_indexes_with_zero_seq_scans() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let pool = db.pool();

    // Seed representative bulk volume so the PostgreSQL planner chooses realistic index plans.
    sqlx::query(
        "INSERT INTO accounts (username, password_hash, email) \
         SELECT 'bench_acc_' || g, 'hash', 'b' || g || '@odmo.local' \
         FROM generate_series(1, 1000) AS g",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO characters (account_id, slot, name, current_map_id, channel, general_handler, partner_handler) \
         SELECT a.id, 0, 'BenchTamer' || a.id, \
                (CASE WHEN a.id % 5 = 0 THEN 105 ELSE 3 END)::smallint, \
                (a.id % 3)::smallint, \
                20000 + a.id::int, 30000 + a.id::int \
         FROM accounts a \
         WHERE a.username LIKE 'bench_acc_%'",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO guilds (id, name, leader_id, snapshot) \
         SELECT g, 'BenchGuild_' || g, NULL, jsonb_build_object('id', g, 'name', 'BenchGuild_' || g) \
         FROM generate_series(1, 1000) AS g",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "UPDATE characters \
            SET guild_id = ((id % 1000) + 1)::int \
          WHERE name LIKE 'BenchTamer%'",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO mails (recipient_character_id, sender_name, title, bits, created_at_unix, expires_at_unix) \
         SELECT c.id, 'System', 'Notice ' || s, 100, 1700000000 + s, \
                CASE WHEN s % 2 = 0 THEN 1700086400 + s ELSE 0 END \
         FROM (SELECT id FROM characters WHERE name LIKE 'BenchTamer%' LIMIT 1000) c \
         CROSS JOIN generate_series(1, 5) AS s",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO map_mobs (map_id, channel, handler, type_id, model, name, level, current_hp, max_hp) \
         SELECT (100 + (g % 20))::smallint, (g % 3)::smallint, 34000 + g, 30331, 31033, 'Mob_' || g, 15, 1000, 1000 \
         FROM generate_series(1, 2000) AS g",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO map_drops (map_id, channel, handler, item_id, amount, collected, expires_at_unix) \
         SELECT (100 + (g % 20))::smallint, (g % 3)::smallint, 49200 + g, 5101, 1, (g % 4 = 0), 1700086400 + g \
         FROM generate_series(1, 2000) AS g",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO social_notifications (character_id, kind, payload) \
         SELECT c.id, 'FriendConnect', '{\"kind\":{\"FriendConnect\":{\"name\":\"Peer\"}}}'::jsonb \
         FROM (SELECT id FROM characters WHERE name LIKE 'BenchTamer%' LIMIT 500) c \
         CROSS JOIN generate_series(1, 4) AS s",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO map_presence (character_id, map_id, channel, name, model, partner_model, x, y) \
         SELECT c.id, (100 + (c.id % 20))::smallint, (c.id % 3)::smallint, c.name, 80001, 31001, 1000, 2000 \
         FROM (SELECT id, name FROM characters WHERE name LIKE 'BenchTamer%' LIMIT 500) c",
    )
    .execute(pool)
    .await?;

    // Seed DB-Cycle 4 normalized child tables with bulk volume for planner verification.
    sqlx::query(
        "INSERT INTO guild_members (guild_id, character_id, authority, contribution) \
         SELECT ((c.id % 1000) + 1)::int, c.id, 5, 100 \
         FROM (SELECT id FROM characters WHERE name LIKE 'BenchTamer%' LIMIT 1000) c \
         ON CONFLICT DO NOTHING",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO guild_authorities (guild_id, class_id, title, duty) \
         SELECT g, cls::smallint, 'Rank ' || cls, 'Duty' \
         FROM generate_series(1, 500) AS g \
         CROSS JOIN generate_series(1, 5) AS cls \
         ON CONFLICT DO NOTHING",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO guild_history (guild_id, historic_type, date_utc_seconds, master_class, master_name, member_class, member_name) \
         SELECT g, 1, 1700000000 + s, 1, 'Leader', 5, 'Member' \
         FROM generate_series(1, 500) AS g \
         CROSS JOIN generate_series(1, 4) AS s",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO character_partners (character_id, slot, is_active, digimon_type, model, name, level) \
         SELECT c.id, s::smallint, (s = 1), 31001, 31001, 'Partner' || s, 10 \
         FROM (SELECT id FROM characters WHERE name LIKE 'BenchTamer%' LIMIT 1000) c \
         CROSS JOIN generate_series(1, 3) AS s \
         ON CONFLICT DO NOTHING",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO character_containers (character_id, container_kind, size_slots) \
         SELECT c.id, k::smallint, 35 \
         FROM (SELECT id FROM characters WHERE name LIKE 'BenchTamer%' LIMIT 1000) c \
         CROSS JOIN generate_series(0, 2) AS k \
         ON CONFLICT DO NOTHING",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO character_items (character_id, container_kind, slot_idx, item_id, amount, record_bytes) \
         SELECT c.id, 0, s::smallint, 5101 + s, 1, repeat(E'\\\\x00'::text, 0)::bytea || decode(repeat('00', 69), 'hex') \
         FROM (SELECT id FROM characters WHERE name LIKE 'BenchTamer%' LIMIT 1000) c \
         CROSS JOIN generate_series(0, 4) AS s \
         ON CONFLICT DO NOTHING",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO account_warehouses (account_id, size_slots, bits) \
         SELECT a.id, 14, 500 \
         FROM (SELECT id FROM accounts WHERE username LIKE 'bench_acc_%' LIMIT 1000) a \
         ON CONFLICT DO NOTHING",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO account_warehouse_items (account_id, slot_idx, item_id, amount, record_bytes) \
         SELECT a.id, s::smallint, 5201 + s, 1, decode(repeat('00', 69), 'hex') \
         FROM (SELECT id FROM accounts WHERE username LIKE 'bench_acc_%' LIMIT 1000) a \
         CROSS JOIN generate_series(0, 3) AS s \
         ON CONFLICT DO NOTHING",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO character_seals (character_id, seal_id, sequential_id, amount, favorite, is_leader) \
         SELECT c.id, 1000 + s, s::smallint, 10, FALSE, (s = 1) \
         FROM (SELECT id FROM characters WHERE name LIKE 'BenchTamer%' LIMIT 1000) c \
         CROSS JOIN generate_series(1, 4) AS s \
         ON CONFLICT DO NOTHING",
    )
    .execute(pool)
    .await?;

    sqlx::query(
        "INSERT INTO character_active_quests (character_id, quest_id, goal_0) \
         SELECT c.id, s::smallint, 1 \
         FROM (SELECT id FROM characters WHERE name LIKE 'BenchTamer%' LIMIT 1000) c \
         CROSS JOIN generate_series(1, 3) AS s \
         ON CONFLICT DO NOTHING",
    )
    .execute(pool)
    .await?;

    sqlx::query("VACUUM ANALYZE").execute(pool).await?;

    let sample_char_id: i64 =
        sqlx::query_scalar("SELECT id FROM characters WHERE name LIKE 'BenchTamer%' ORDER BY id LIMIT 1 OFFSET 499")
            .fetch_one(pool)
            .await?;
    let sample_account_id: i64 =
        sqlx::query_scalar("SELECT account_id FROM characters WHERE id = $1")
            .bind(sample_char_id)
            .fetch_one(pool)
            .await?;
    let sample_char_name: String =
        sqlx::query_scalar("SELECT name FROM characters WHERE id = $1")
            .bind(sample_char_id)
            .fetch_one(pool)
            .await?;
    let search_needle = format!(
        "%{}%",
        &sample_char_name[sample_char_name.len().saturating_sub(5)..]
    );

    let queries: Vec<(&str, String)> = vec![
        (
            "account_by_username (LOWER)",
            "EXPLAIN (ANALYZE, BUFFERS) SELECT id, username FROM accounts WHERE LOWER(username) = LOWER('bench_acc_500')".to_string(),
        ),
        (
            "character_by_name (LOWER)",
            format!(
                "EXPLAIN (ANALYZE, BUFFERS) SELECT id, name FROM characters WHERE LOWER(name) = LOWER('{}')",
                sample_char_name.to_lowercase()
            ),
        ),
        (
            "search_characters_by_name (pg_trgm GIN ILIKE)",
            format!(
                "EXPLAIN (ANALYZE, BUFFERS) SELECT id, name FROM characters WHERE name ILIKE '{search_needle}' LIMIT 20"
            ),
        ),
        (
            "characters_by_guild_id",
            "EXPLAIN (ANALYZE, BUFFERS) SELECT id FROM characters WHERE guild_id = 42".to_string(),
        ),
        (
            "list_mails_by_character (DESC index)",
            format!(
                "EXPLAIN (ANALYZE, BUFFERS) SELECT id, created_at_unix FROM mails WHERE recipient_character_id = {sample_char_id} ORDER BY created_at_unix DESC, id DESC"
            ),
        ),
        (
            "purge_expired_mails (partial index)",
            format!(
                "EXPLAIN (ANALYZE, BUFFERS) SELECT id FROM mails WHERE recipient_character_id = {sample_char_id} AND expires_at_unix > 0 AND expires_at_unix <= 1700086403"
            ),
        ),
        (
            "mobs_by_map",
            "EXPLAIN (ANALYZE, BUFFERS) SELECT id, handler FROM map_mobs WHERE map_id = 105 AND channel = 0".to_string(),
        ),
        (
            "drops_by_map (partial index WHERE NOT collected)",
            "EXPLAIN (ANALYZE, BUFFERS) SELECT id, handler FROM map_drops WHERE map_id = 105 AND channel = 0 AND NOT collected".to_string(),
        ),
        (
            "consume_social_notifications (FIFO)",
            format!(
                "EXPLAIN (ANALYZE, BUFFERS) SELECT id, kind, payload FROM social_notifications WHERE character_id = {sample_char_id} ORDER BY created_at, id"
            ),
        ),
        (
            "load_map_presence",
            "EXPLAIN (ANALYZE, BUFFERS) SELECT character_id, name FROM map_presence WHERE map_id = 105 AND channel = 0".to_string(),
        ),
        (
            "guild_by_lower_name",
            "EXPLAIN (ANALYZE, BUFFERS) SELECT id, name FROM guilds WHERE LOWER(name) = LOWER('benchguild_42')".to_string(),
        ),
        (
            "guild_members_by_guild_id",
            "EXPLAIN (ANALYZE, BUFFERS) SELECT character_id, authority FROM guild_members WHERE guild_id = 42".to_string(),
        ),
        (
            "guild_authorities_by_guild_id",
            "EXPLAIN (ANALYZE, BUFFERS) SELECT class_id, title FROM guild_authorities WHERE guild_id = 42 ORDER BY class_id".to_string(),
        ),
        (
            "guild_history_recent_by_guild_id",
            "EXPLAIN (ANALYZE, BUFFERS) SELECT id, historic_type FROM guild_history WHERE guild_id = 42 ORDER BY date_utc_seconds DESC, id DESC LIMIT 20".to_string(),
        ),
        (
            "character_partners_by_character_id",
            format!(
                "EXPLAIN (ANALYZE, BUFFERS) SELECT slot, digimon_type FROM character_partners WHERE character_id = {sample_char_id} ORDER BY slot ASC"
            ),
        ),
        (
            "character_containers_by_character_id",
            format!(
                "EXPLAIN (ANALYZE, BUFFERS) SELECT container_kind, size_slots FROM character_containers WHERE character_id = {sample_char_id} AND container_kind IN (0, 1, 2)"
            ),
        ),
        (
            "character_items_by_character_id",
            format!(
                "EXPLAIN (ANALYZE, BUFFERS) SELECT container_kind, slot_idx, item_id FROM character_items WHERE character_id = {sample_char_id} AND container_kind IN (0, 1, 2) ORDER BY container_kind ASC, slot_idx ASC"
            ),
        ),
        (
            "account_warehouse_items_by_account_id",
            format!(
                "EXPLAIN (ANALYZE, BUFFERS) SELECT slot_idx, item_id FROM account_warehouse_items WHERE account_id = {sample_account_id} ORDER BY slot_idx ASC"
            ),
        ),
        (
            "character_seals_by_character_id",
            format!(
                "EXPLAIN (ANALYZE, BUFFERS) SELECT seal_id, sequential_id FROM character_seals WHERE character_id = {sample_char_id}"
            ),
        ),
        (
            "character_active_quests_by_character_id",
            format!(
                "EXPLAIN (ANALYZE, BUFFERS) SELECT quest_id, goal_0 FROM character_active_quests WHERE character_id = {sample_char_id} ORDER BY quest_id ASC"
            ),
        ),
    ];

    assert_eq!(queries.len(), 20);

    for (label, sql) in queries {
        let rows = sqlx::query(&sql).fetch_all(pool).await?;
        let plan: String = rows
            .into_iter()
            .map(|row| row.get::<String, _>(0))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !plan.contains("Seq Scan"),
            "hot query '{label}' unexpectedly used a Seq Scan:\n{plan}"
        );
        assert!(
            plan.contains("Index Scan")
                || plan.contains("Index Only Scan")
                || plan.contains("Bitmap Index Scan"),
            "hot query '{label}' did not use an index scan:\n{plan}"
        );
    }

    Ok(())
}
