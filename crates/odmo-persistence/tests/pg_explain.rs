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

    sqlx::query("VACUUM ANALYZE").execute(pool).await?;

    let sample_char_id: i64 =
        sqlx::query_scalar("SELECT id FROM characters WHERE name LIKE 'BenchTamer%' ORDER BY id LIMIT 1 OFFSET 499")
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
    ];

    assert_eq!(queries.len(), 11);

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
