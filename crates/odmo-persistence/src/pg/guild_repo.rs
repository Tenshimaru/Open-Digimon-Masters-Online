use odmo_application::game::GuildRepository;
use odmo_types::GuildSnapshot;

use super::PgRepository;
use super::convert::{decode_jsonb, u32_to_i32, u64_to_i64};

impl GuildRepository for PgRepository {
    fn load_guilds(&self) -> anyhow::Result<Vec<GuildSnapshot>> {
        let pool = self.pool().clone();
        self.block_on(async move {
            let rows: Vec<(i32, serde_json::Value)> =
                sqlx::query_as("SELECT id, snapshot FROM guilds ORDER BY id")
                    .fetch_all(&pool)
                    .await
                    .map_err(|e| anyhow::anyhow!("load_guilds: {e}"))?;

            rows.into_iter()
                .map(|(id, value)| decode_jsonb::<GuildSnapshot>(value, "guilds", "snapshot", i64::from(id)))
                .collect()
        })
    }

    fn save_guild(&self, guild: &GuildSnapshot) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let guild_id_i32 = u32_to_i32(guild.id, "guilds.id")?;
        let snapshot_json = serde_json::to_value(guild)?;
        let leader_id: Option<i64> = guild
            .members
            .iter()
            .find(|m| m.authority == 1 && m.character_id > 0)
            .or_else(|| guild.members.iter().find(|m| m.character_id > 0))
            .map(|m| u64_to_i64(m.character_id, "guilds.leader_id"))
            .transpose()?;
        let member_ids: Vec<i64> = guild
            .members
            .iter()
            .filter(|m| m.character_id > 0)
            .map(|m| u64_to_i64(m.character_id, "guild_members.character_id"))
            .collect::<anyhow::Result<Vec<_>>>()?;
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
                "UPDATE characters SET guild_id = NULL, guild_snapshot = NULL \
                 WHERE guild_id = $1 AND NOT (id = ANY($2))",
            )
            .bind(guild_id_i32)
            .bind(&member_ids)
            .execute(&mut *tx)
            .await?;

            if !member_ids.is_empty() {
                sqlx::query(
                    "UPDATE characters SET guild_id = $1, guild_snapshot = $2 WHERE id = ANY($3)",
                )
                .bind(guild_id_i32)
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
        let guild_id_i32 = u32_to_i32(guild_id, "guilds.id")?;
        let member_ids_i64: Vec<i64> = member_ids
            .iter()
            .map(|id| u64_to_i64(*id, "characters.id"))
            .collect::<anyhow::Result<Vec<_>>>()?;

        self.block_on(async move {
            let mut tx = pool.begin().await?;
            sqlx::query(
                "UPDATE characters SET guild_id = NULL, guild_snapshot = NULL \
                 WHERE guild_id = $1 OR id = ANY($2)",
            )
            .bind(guild_id_i32)
            .bind(&member_ids_i64)
            .execute(&mut *tx)
            .await?;

            sqlx::query("DELETE FROM guilds WHERE id = $1")
                .bind(guild_id_i32)
                .execute(&mut *tx)
                .await?;

            tx.commit().await?;
            Ok(())
        })
    }
}
