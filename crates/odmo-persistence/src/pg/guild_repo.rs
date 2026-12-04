use odmo_application::game::GuildRepository;
use odmo_types::GuildSnapshot;

use super::PgRepository;
use super::convert::{decode_jsonb, u32_to_i32, u64_to_i64};

#[async_trait::async_trait]
impl GuildRepository for PgRepository {
    async fn load_guilds(&self) -> anyhow::Result<Vec<GuildSnapshot>> {
        let pool = self.pool().clone();
        let rows = sqlx::query!(
            "SELECT id, name, notice, level, current_experience, extra_slots, rank_position, snapshot \
             FROM guilds ORDER BY id"
        )
        .fetch_all(&pool)
        .await
        .map_err(|e| anyhow::anyhow!("load_guilds: {e}"))?;

        rows.into_iter()
            .map(|r| {
                let mut guild = decode_jsonb::<GuildSnapshot>(
                    r.snapshot,
                    "guilds",
                    "snapshot",
                    i64::from(r.id),
                )?;
                guild.name = r.name;
                guild.notice = r.notice;
                guild.level = r.level.clamp(1, 255) as u8;
                guild.current_experience = r.current_experience.max(0);
                guild.extra_slots = r.extra_slots.max(0);
                guild.rank_position = r.rank_position;
                Ok(guild)
            })
            .collect()
    }

    async fn save_guild(&self, guild: &GuildSnapshot) -> anyhow::Result<()> {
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
        let guild_level = i16::from(guild.level.max(1));
        let guild_exp = guild.current_experience.max(0);
        let guild_extra_slots = guild.extra_slots.max(0);
        let guild_rank = guild.rank_position;

        let mut tx = pool.begin().await?;
        sqlx::query!(
            "INSERT INTO guilds (id, name, notice, leader_id, level, current_experience, extra_slots, rank_position, snapshot) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
             ON CONFLICT (id) DO UPDATE \
             SET name = EXCLUDED.name, notice = EXCLUDED.notice, \
                 leader_id = EXCLUDED.leader_id, level = EXCLUDED.level, \
                 current_experience = EXCLUDED.current_experience, \
                 extra_slots = EXCLUDED.extra_slots, \
                 rank_position = EXCLUDED.rank_position, \
                 snapshot = EXCLUDED.snapshot",
            guild_id_i32,
            &guild_name,
            &guild_notice,
            leader_id,
            guild_level,
            guild_exp,
            guild_extra_slots,
            guild_rank,
            &snapshot_json
        )
        .execute(&mut *tx)
        .await?;

        sqlx::query!(
            "DELETE FROM guild_members WHERE guild_id = $1 AND NOT (character_id = ANY($2))",
            guild_id_i32,
            &member_ids
        )
        .execute(&mut *tx)
        .await?;

        for member in &guild.members {
            if member.character_id == 0 {
                continue;
            }
            let char_id_i64 = u64_to_i64(member.character_id, "guild_members.character_id")?;
            let authority = i16::from(member.authority.clamp(1, 5));
            let contribution = member.contribution.max(0);
            sqlx::query!(
                "INSERT INTO guild_members (guild_id, character_id, authority, contribution) \
                 VALUES ($1, $2, $3, $4) \
                 ON CONFLICT (guild_id, character_id) DO UPDATE \
                 SET authority = EXCLUDED.authority, contribution = EXCLUDED.contribution",
                guild_id_i32,
                char_id_i64,
                authority,
                contribution
            )
            .execute(&mut *tx)
            .await?;
        }

        sqlx::query!("DELETE FROM guild_authorities WHERE guild_id = $1", guild_id_i32)
            .execute(&mut *tx)
            .await?;
        for auth in &guild.authorities {
            let class_id = i16::from(auth.class.clamp(1, 5));
            sqlx::query!(
                "INSERT INTO guild_authorities (guild_id, class_id, title, duty) \
                 VALUES ($1, $2, $3, $4) \
                 ON CONFLICT (guild_id, class_id) DO UPDATE \
                 SET title = EXCLUDED.title, duty = EXCLUDED.duty",
                guild_id_i32,
                class_id,
                &auth.title,
                &auth.duty
            )
            .execute(&mut *tx)
            .await?;
        }

        sqlx::query!("DELETE FROM guild_history WHERE guild_id = $1", guild_id_i32)
            .execute(&mut *tx)
            .await?;
        for entry in &guild.historic {
            let historic_type = i16::from(entry.historic_type);
            let date_utc = i64::from(entry.date_utc_seconds);
            let master_class = i16::from(entry.master_class);
            let member_class = i16::from(entry.member_class);
            sqlx::query!(
                "INSERT INTO guild_history (guild_id, historic_type, date_utc_seconds, master_class, master_name, member_class, member_name) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7)",
                guild_id_i32,
                historic_type,
                date_utc,
                master_class,
                &entry.master_name,
                member_class,
                &entry.member_name
            )
            .execute(&mut *tx)
            .await?;
        }

        sqlx::query!(
            "UPDATE characters SET guild_id = NULL, guild_snapshot = NULL \
             WHERE guild_id = $1 AND NOT (id = ANY($2))",
            guild_id_i32,
            &member_ids
        )
        .execute(&mut *tx)
        .await?;

        if !member_ids.is_empty() {
            sqlx::query!(
                "UPDATE characters SET guild_id = $1, guild_snapshot = $2 WHERE id = ANY($3)",
                guild_id_i32,
                &snapshot_json,
                &member_ids
            )
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
    
    }

    async fn delete_guild(&self, guild_id: u32, member_ids: &[u64]) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let guild_id_i32 = u32_to_i32(guild_id, "guilds.id")?;
        let member_ids_i64: Vec<i64> = member_ids
            .iter()
            .map(|id| u64_to_i64(*id, "characters.id"))
            .collect::<anyhow::Result<Vec<_>>>()?;

        let mut tx = pool.begin().await?;
        sqlx::query!(
            "UPDATE characters SET guild_id = NULL, guild_snapshot = NULL \
             WHERE guild_id = $1 OR id = ANY($2)",
            guild_id_i32,
            &member_ids_i64
        )
        .execute(&mut *tx)
        .await?;

        sqlx::query!("DELETE FROM guilds WHERE id = $1", guild_id_i32)
            .execute(&mut *tx)
            .await?;

        tx.commit().await?;
        Ok(())
    
    }
}
