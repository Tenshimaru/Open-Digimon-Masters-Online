use odmo_application::Feature14Repository;

use super::PgRepository;

impl Feature14Repository for PgRepository {
    fn upsert_damage_skin(
        &self,
        character_id: u64,
        skin_type: i16,
        skin_id: i32,
        equipped_slot: Option<i16>,
    ) -> anyhow::Result<()> {
        self.block_on(async {
            sqlx::query(
                "INSERT INTO character_damage_skins (character_id, skin_type, skin_id, equipped_slot)
                 VALUES ($1, $2, $3, $4)
                 ON CONFLICT (character_id, skin_id)
                 DO UPDATE SET skin_type = EXCLUDED.skin_type, equipped_slot = EXCLUDED.equipped_slot",
            )
            .bind(character_id as i64)
            .bind(skin_type)
            .bind(skin_id)
            .bind(equipped_slot)
            .execute(&self.pool)
            .await?;
            Ok(())
        })
    }

    fn claim_recompense(&self, character_id: u64, reward_id: i32) -> anyhow::Result<bool> {
        self.block_on(async {
            let result = sqlx::query(
                "INSERT INTO character_recompenses (character_id, reward_id, status)
                 VALUES ($1, $2, 1)
                 ON CONFLICT (character_id, reward_id)
                 DO UPDATE SET status = 1, updated_at = NOW()
                 WHERE character_recompenses.status = 0",
            )
            .bind(character_id as i64)
            .bind(reward_id)
            .execute(&self.pool)
            .await?;
            Ok(result.rows_affected() > 0)
        })
    }

    fn list_presets(&self, character_id: u64) -> anyhow::Result<Vec<(i16, bool, String, i32)>> {
        self.block_on(async {
            let rows: Vec<(i16, bool, String, i32)> = sqlx::query_as(
                "SELECT preset_slot, unlocked, name, value
                 FROM character_presets
                 WHERE character_id = $1
                 ORDER BY preset_slot",
            )
            .bind(character_id as i64)
            .fetch_all(&self.pool)
            .await?;
            Ok(rows)
        })
    }

    fn upsert_circuit_module(
        &self,
        character_id: u64,
        module_index: i32,
        flag: i16,
        item_record: &[u8],
        equipped_slot: Option<i16>,
    ) -> anyhow::Result<()> {
        self.block_on(async {
            sqlx::query(
                "INSERT INTO character_circuit_modules (character_id, module_index, flag, item_record, equipped_slot)
                 VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (character_id, module_index)
                 DO UPDATE SET flag = EXCLUDED.flag, item_record = EXCLUDED.item_record, equipped_slot = EXCLUDED.equipped_slot",
            )
            .bind(character_id as i64)
            .bind(module_index)
            .bind(flag)
            .bind(item_record)
            .bind(equipped_slot)
            .execute(&self.pool)
            .await?;
            Ok(())
        })
    }

    fn upsert_explore_slot(
        &self,
        character_id: u64,
        slot_key: i32,
        unlocked: bool,
        digimon_type: i32,
        flag: i16,
        started_at_unix: i64,
        duration_secs: i32,
    ) -> anyhow::Result<()> {
        self.block_on(async {
            sqlx::query(
                "INSERT INTO character_explore_slots (character_id, slot_key, unlocked, digimon_type, flag, started_at_unix, duration_secs)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)
                 ON CONFLICT (character_id, slot_key)
                 DO UPDATE SET unlocked = EXCLUDED.unlocked, digimon_type = EXCLUDED.digimon_type, flag = EXCLUDED.flag, started_at_unix = EXCLUDED.started_at_unix, duration_secs = EXCLUDED.duration_secs",
            )
            .bind(character_id as i64)
            .bind(slot_key)
            .bind(unlocked)
            .bind(digimon_type)
            .bind(flag)
            .bind(started_at_unix)
            .bind(duration_secs)
            .execute(&self.pool)
            .await?;
            Ok(())
        })
    }

    fn upsert_breakthrough(
        &self,
        character_id: u64,
        partner_slot: i16,
        level: i32,
        exp: i32,
    ) -> anyhow::Result<()> {
        self.block_on(async {
            sqlx::query(
                "INSERT INTO character_breakthroughs (character_id, partner_slot, level, exp)
                 VALUES ($1, $2, $3, $4)
                 ON CONFLICT (character_id, partner_slot)
                 DO UPDATE SET level = EXCLUDED.level, exp = EXCLUDED.exp",
            )
            .bind(character_id as i64)
            .bind(partner_slot)
            .bind(level)
            .bind(exp)
            .execute(&self.pool)
            .await?;
            Ok(())
        })
    }

    fn increment_make_limit(
        &self,
        character_id: u64,
        limit_key: i32,
        reset_key: &str,
    ) -> anyhow::Result<i32> {
        self.block_on(async {
            let (used_count,): (i32,) = sqlx::query_as(
                "INSERT INTO character_make_limits (character_id, limit_key, used_count, reset_key)
                 VALUES ($1, $2, 1, $3)
                 ON CONFLICT (character_id, limit_key, reset_key)
                 DO UPDATE SET used_count = character_make_limits.used_count + 1
                 RETURNING used_count",
            )
            .bind(character_id as i64)
            .bind(limit_key)
            .bind(reset_key)
            .fetch_one(&self.pool)
            .await?;
            Ok(used_count)
        })
    }
}
