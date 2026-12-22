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

    async fn add_arena_daily_points(
        &self,
        character_id: u64,
        delta: i32,
    ) -> anyhow::Result<Option<i32>> {
        Ok(Some(PgRepository::add_arena_daily_points(self, character_id, delta).await?))
    }

    async fn get_arena_daily_points(&self, character_id: u64) -> anyhow::Result<Option<i32>> {
        Ok(Some(PgRepository::get_arena_daily_points(self, character_id).await?))
    }

    async fn list_arena_daily_rankings(
        &self,
        limit: i64,
    ) -> anyhow::Result<Option<Vec<(u64, i32)>>> {
        Ok(Some(PgRepository::list_arena_daily_rankings(self, limit).await?))
    }

    async fn get_daily_check_bitmap(
        &self,
        character_id: u64,
        event_id: i32,
    ) -> anyhow::Result<Option<u64>> {
        Ok(Some(PgRepository::get_daily_check_bitmap(self, character_id, event_id).await?))
    }

    async fn set_daily_check_bitmap(
        &self,
        character_id: u64,
        event_id: i32,
        bitmap: u64,
    ) -> anyhow::Result<bool> {
        PgRepository::set_daily_check_bitmap(self, character_id, event_id, bitmap).await?;
        Ok(true)
    }

    async fn quest_catalog_reward(
        &self,
        quest_id: i32,
    ) -> anyhow::Result<Option<odmo_application::game::QuestCatalogReward>> {
        Ok(
            PgRepository::quest_catalog_by_id(self, quest_id)
                .await?
                .map(|entry| odmo_application::game::QuestCatalogReward {
                    exp: entry.reward_exp,
                    bits: entry.reward_bits,
                    items: entry
                        .reward_items
                        .into_iter()
                        .map(|item| (item.item_id, item.amount))
                        .collect(),
                    required_goals: entry
                        .required_goals
                        .into_iter()
                        .map(|g| odmo_application::game::QuestGoalRequirement {
                            goal_type: g.goal_type,
                            target_id: g.target_id,
                            required_count: g.required_count,
                        })
                        .collect(),
                }),
        )
    }
}

impl PgRepository {
    pub async fn add_arena_daily_points(
        &self,
        character_id: u64,
        delta: i32,
    ) -> anyhow::Result<i32> {
        let points: i32 = sqlx::query_scalar(
            "INSERT INTO character_arena_daily_points (character_id, points, updated_at)
             VALUES ($1, GREATEST($2, 0), NOW())
             ON CONFLICT (character_id)
             DO UPDATE SET points = CASE
                 WHEN (character_arena_daily_points.updated_at AT TIME ZONE 'UTC')::date
                    = (NOW() AT TIME ZONE 'UTC')::date
                 THEN character_arena_daily_points.points + GREATEST($2, 0)
                 ELSE GREATEST($2, 0)
             END,
             updated_at = NOW()
             RETURNING points",
        )
        .bind(character_id as i64)
        .bind(delta)
        .fetch_one(&self.pool)
        .await?;
        Ok(points)
    }

    pub async fn get_arena_daily_points(&self, character_id: u64) -> anyhow::Result<i32> {
        let points: Option<i32> = sqlx::query_scalar(
            "SELECT points
             FROM character_arena_daily_points
             WHERE character_id = $1
               AND (updated_at AT TIME ZONE 'UTC')::date = (NOW() AT TIME ZONE 'UTC')::date",
        )
        .bind(character_id as i64)
        .fetch_optional(&self.pool)
        .await?;
        Ok(points.unwrap_or(0))
    }

    pub async fn list_arena_daily_rankings(&self, limit: i64) -> anyhow::Result<Vec<(u64, i32)>> {
        let rows: Vec<(i64, i32)> = sqlx::query_as(
            "SELECT character_id, points
             FROM character_arena_daily_points
             WHERE points > 0
               AND (updated_at AT TIME ZONE 'UTC')::date = (NOW() AT TIME ZONE 'UTC')::date
             ORDER BY points DESC, character_id ASC
             LIMIT $1",
        )
        .bind(limit.max(1))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(cid, pts)| u64::try_from(cid).ok().map(|id| (id, pts)))
            .collect())
    }

    pub async fn get_daily_check_bitmap(
        &self,
        character_id: u64,
        event_id: i32,
    ) -> anyhow::Result<u64> {
        let bitmap: Option<i64> = sqlx::query_scalar(
            "SELECT claim_bitmap
             FROM character_daily_check_claims
             WHERE character_id = $1 AND event_id = $2",
        )
        .bind(character_id as i64)
        .bind(event_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(bitmap.map_or(0, |b| b as u64))
    }

    pub async fn set_daily_check_bitmap(
        &self,
        character_id: u64,
        event_id: i32,
        bitmap: u64,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO character_daily_check_claims (character_id, event_id, claim_bitmap, updated_at)
             VALUES ($1, $2, $3, NOW())
             ON CONFLICT (character_id, event_id)
             DO UPDATE SET claim_bitmap = EXCLUDED.claim_bitmap,
                           updated_at = NOW()",
        )
        .bind(character_id as i64)
        .bind(event_id)
        .bind(bitmap as i64)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
