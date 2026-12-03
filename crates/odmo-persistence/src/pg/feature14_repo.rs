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
}
