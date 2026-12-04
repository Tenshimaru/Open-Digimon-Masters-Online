use odmo_application::Feature14Repository;

use super::PgRepository;

#[async_trait::async_trait]
impl Feature14Repository for PgRepository {
    async fn upsert_damage_skin(
        &self,
        character_id: u64,
        skin_type: i16,
        skin_id: i32,
        equipped_slot: Option<i16>,
    ) -> anyhow::Result<()> {
                    sqlx::query!(
                "INSERT INTO character_damage_skins (character_id, skin_type, skin_id, equipped_slot)
                 VALUES ($1, $2, $3, $4)
                 ON CONFLICT (character_id, skin_id)
                 DO UPDATE SET skin_type = EXCLUDED.skin_type, equipped_slot = EXCLUDED.equipped_slot",
                character_id as i64,
                skin_type,
                skin_id,
                equipped_slot
            )
            .execute(&self.pool)
            .await?;
            Ok(())
        
    }

    async fn claim_recompense(&self, character_id: u64, reward_id: i32) -> anyhow::Result<bool> {
                    let result = sqlx::query!(
                "INSERT INTO character_recompenses (character_id, reward_id, status)
                 VALUES ($1, $2, 1)
                 ON CONFLICT (character_id, reward_id)
                 DO UPDATE SET status = 1, updated_at = NOW()
                 WHERE character_recompenses.status = 0",
                character_id as i64,
                reward_id
            )
            .execute(&self.pool)
            .await?;
            Ok(result.rows_affected() > 0)
        
    }

    async fn list_presets(&self, character_id: u64) -> anyhow::Result<Vec<(i16, bool, String, i32)>> {
                    let rows = sqlx::query!(
                "SELECT preset_slot, unlocked, name, value
                 FROM character_presets
                 WHERE character_id = $1
                 ORDER BY preset_slot",
                character_id as i64
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows
                .into_iter()
                .map(|r| (r.preset_slot, r.unlocked, r.name, r.value))
                .collect())
        
    }

    async fn upsert_circuit_module(
        &self,
        character_id: u64,
        module_index: i32,
        flag: i16,
        item_record: &[u8],
        equipped_slot: Option<i16>,
    ) -> anyhow::Result<()> {
                    sqlx::query!(
                "INSERT INTO character_circuit_modules (character_id, module_index, flag, item_record, equipped_slot)
                 VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (character_id, module_index)
                 DO UPDATE SET flag = EXCLUDED.flag, item_record = EXCLUDED.item_record, equipped_slot = EXCLUDED.equipped_slot",
                character_id as i64,
                module_index,
                flag,
                item_record,
                equipped_slot
            )
            .execute(&self.pool)
            .await?;
            Ok(())
        
    }

    async fn upsert_explore_slot(
        &self,
        character_id: u64,
        slot_key: i32,
        unlocked: bool,
        digimon_type: i32,
        flag: i16,
        started_at_unix: i64,
        duration_secs: i32,
    ) -> anyhow::Result<()> {
                    sqlx::query!(
                "INSERT INTO character_explore_slots (character_id, slot_key, unlocked, digimon_type, flag, started_at_unix, duration_secs)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)
                 ON CONFLICT (character_id, slot_key)
                 DO UPDATE SET unlocked = EXCLUDED.unlocked, digimon_type = EXCLUDED.digimon_type, flag = EXCLUDED.flag, started_at_unix = EXCLUDED.started_at_unix, duration_secs = EXCLUDED.duration_secs",
                character_id as i64,
                slot_key,
                unlocked,
                digimon_type,
                flag,
                started_at_unix,
                duration_secs
            )
            .execute(&self.pool)
            .await?;
            Ok(())
        
    }

    async fn upsert_breakthrough(
        &self,
        character_id: u64,
        partner_slot: i16,
        level: i32,
        exp: i32,
    ) -> anyhow::Result<()> {
                    sqlx::query!(
                "INSERT INTO character_breakthroughs (character_id, partner_slot, level, exp)
                 VALUES ($1, $2, $3, $4)
                 ON CONFLICT (character_id, partner_slot)
                 DO UPDATE SET level = EXCLUDED.level, exp = EXCLUDED.exp",
                character_id as i64,
                partner_slot,
                level,
                exp
            )
            .execute(&self.pool)
            .await?;
            Ok(())
        
    }

    async fn increment_make_limit(
        &self,
        character_id: u64,
        limit_key: i32,
        reset_key: &str,
    ) -> anyhow::Result<i32> {
                    let row = sqlx::query!(
                "INSERT INTO character_make_limits (character_id, limit_key, used_count, reset_key)
                 VALUES ($1, $2, 1, $3)
                 ON CONFLICT (character_id, limit_key, reset_key)
                 DO UPDATE SET used_count = character_make_limits.used_count + 1
                 RETURNING used_count",
                character_id as i64,
                limit_key,
                reset_key
            )
            .fetch_one(&self.pool)
            .await?;
            Ok(row.used_count)
        
    }
}
