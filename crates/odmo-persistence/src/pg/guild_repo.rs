use odmo_application::game::GuildRepository;
use odmo_types::GuildSnapshot;

use super::PgRepository;

impl GuildRepository for PgRepository {
    fn load_guilds(&self) -> anyhow::Result<Vec<GuildSnapshot>> {
        let pool = self.pool().clone();
        self.block_on(async move {
            let rows: Vec<serde_json::Value> =
                sqlx::query_scalar("SELECT snapshot FROM guilds ORDER BY id")
                    .fetch_all(&pool)
                    .await
                    .map_err(|e| anyhow::anyhow!("load_guilds: {e}"))?;
            let guilds = rows
                .into_iter()
                .filter_map(|v| serde_json::from_value::<GuildSnapshot>(v).ok())
                .collect();
            Ok(guilds)
        })
    }

    fn save_guild(&self, guild: &GuildSnapshot) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let guild_id_str = guild.id.to_string();
        let snapshot_json = serde_json::to_value(guild)?;
        let leader_id = guild
            .members
            .iter()
            .find(|m| m.authority == 1)
            .or_else(|| guild.members.first())
            .map(|m| m.character_id as i64)
            .unwrap_or(0);
        let member_ids: Vec<i64> = guild
            .members
            .iter()
            .map(|m| m.character_id as i64)
            .collect();
        let guild_id_i32 = guild.id as i32;
        let guild_name = guild.name.clone();
        let guild_notice = guild.notice.clone();

        self.block_on(async move {
            let mut tx = pool.begin().await?;
            sqlx::query(
                "INSERT INTO guilds (id, name, notice, leader_id, snapshot) \
                 VALUES ($1, $2, $3, $4, $5) \
                 ON CONFLICT (id) DO UPDATE \
                 SET name = EXCLUDED.name, notice = EXCLUDED.notice, \
                     leader_id = EXCLUDED.leader_id, snapshot = EXCLUDED.snapshot",
            )
            .bind(guild_id_i32)
            .bind(&guild_name)
            .bind(&guild_notice)
            .bind(leader_id)
            .bind(&snapshot_json)
            .execute(&mut *tx)
            .await?;

            sqlx::query(
                "UPDATE characters SET guild_snapshot = NULL \
                 WHERE guild_snapshot IS NOT NULL \
                   AND (guild_snapshot->>'id') = $1 \
                   AND NOT (id = ANY($2))",
            )
            .bind(&guild_id_str)
            .bind(&member_ids)
            .execute(&mut *tx)
            .await?;

            if !member_ids.is_empty() {
                sqlx::query("UPDATE characters SET guild_snapshot = $1 WHERE id = ANY($2)")
                    .bind(&snapshot_json)
                    .bind(&member_ids)
                    .execute(&mut *tx)
                    .await?;
            }

            tx.commit().await?;
            Ok(())
        })
    }

    fn delete_guild(&self, guild_id: u32, member_ids: &[u64]) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let guild_id_i32 = guild_id as i32;
        let guild_id_str = guild_id.to_string();
        let member_ids_i64: Vec<i64> = member_ids.iter().map(|id| *id as i64).collect();
        self.block_on(async move {
            let mut tx = pool.begin().await?;
            sqlx::query("DELETE FROM guilds WHERE id = $1")
                .bind(guild_id_i32)
                .execute(&mut *tx)
                .await?;

            sqlx::query(
                "UPDATE characters SET guild_snapshot = NULL \
                 WHERE (guild_snapshot IS NOT NULL AND (guild_snapshot->>'id') = $1) \
                    OR id = ANY($2)",
            )
            .bind(&guild_id_str)
            .bind(&member_ids_i64)
            .execute(&mut *tx)
            .await?;

            tx.commit().await?;
            Ok(())
        })
    }
}
