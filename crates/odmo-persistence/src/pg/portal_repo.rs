use odmo_application::game::{PortalDefinition, PortalRepository};
use serde::{Deserialize, Serialize};

use super::PgRepository;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortalCatalogEntry {
    pub id: i32,
    #[serde(default)]
    pub source_map_id: Option<i16>,
    #[serde(default)]
    pub is_local: bool,
    pub destination_map_id: i16,
    pub destination_x: i32,
    pub destination_y: i32,
}

/// Parses a JSON array of portal catalog entries, rejecting non-positive IDs and
/// returning entries in deterministic ascending `id` order.
pub fn parse_portal_catalog_json(json: &str) -> anyhow::Result<Vec<PortalCatalogEntry>> {
    let mut entries: Vec<PortalCatalogEntry> = serde_json::from_str(json)
        .map_err(|error| anyhow::anyhow!("invalid portal catalog JSON: {error}"))?;
    for entry in &entries {
        if entry.id <= 0 {
            anyhow::bail!("portal catalog entry has non-positive id {}", entry.id);
        }
    }
    entries.sort_by_key(|entry| entry.id);
    entries.dedup_by_key(|entry| entry.id);
    Ok(entries)
}

impl PgRepository {
    /// Atomically upserts a batch of portal definitions into PostgreSQL.
    pub async fn upsert_portals(&self, portals: &[PortalCatalogEntry]) -> anyhow::Result<usize> {
        let mut tx = self.pool().begin().await?;
        for portal in portals {
            sqlx::query(
                "INSERT INTO portals (id, is_local, destination_map_id, destination_x, destination_y)
                 VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (id)
                 DO UPDATE SET is_local = EXCLUDED.is_local,
                               destination_map_id = EXCLUDED.destination_map_id,
                               destination_x = EXCLUDED.destination_x,
                               destination_y = EXCLUDED.destination_y",
            )
            .bind(portal.id)
            .bind(portal.is_local)
            .bind(portal.destination_map_id)
            .bind(portal.destination_x)
            .bind(portal.destination_y)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(portals.len())
    }

    /// Atomically upserts a batch of quest catalog definitions into PostgreSQL.
    pub async fn upsert_quest_catalog(&self, quests: &[QuestCatalogEntry]) -> anyhow::Result<usize> {
        let mut tx = self.pool().begin().await?;
        for quest in quests {
            let items_json = serde_json::to_value(&quest.reward_items)?;
            let goals_json = serde_json::to_value(&quest.required_goals)?;
            sqlx::query(
                "INSERT INTO quest_catalog (quest_id, reward_exp, reward_bits, reward_items, required_goals, updated_at)
                 VALUES ($1, $2, $3, $4, $5, NOW())
                 ON CONFLICT (quest_id)
                 DO UPDATE SET reward_exp = EXCLUDED.reward_exp,
                               reward_bits = EXCLUDED.reward_bits,
                               reward_items = EXCLUDED.reward_items,
                               required_goals = EXCLUDED.required_goals,
                               updated_at = NOW()",
            )
            .bind(quest.quest_id)
            .bind(quest.reward_exp.max(0))
            .bind(quest.reward_bits.max(0))
            .bind(items_json)
            .bind(goals_json)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(quests.len())
    }

    /// Loads a single quest catalog definition by `quest_id`.
    pub async fn quest_catalog_by_id(
        &self,
        quest_id: i32,
    ) -> anyhow::Result<Option<QuestCatalogEntry>> {
        let row: Option<(i32, i64, i64, serde_json::Value, serde_json::Value)> = sqlx::query_as(
            "SELECT quest_id, reward_exp, reward_bits, reward_items, required_goals
             FROM quest_catalog
             WHERE quest_id = $1",
        )
        .bind(quest_id)
        .fetch_optional(self.pool())
        .await?;
        match row {
            Some((quest_id, reward_exp, reward_bits, items_val, goals_val)) => {
                let reward_items: Vec<QuestRewardItemEntry> = serde_json::from_value(items_val)?;
                let required_goals: Vec<QuestGoalRequirementEntry> =
                    serde_json::from_value(goals_val)?;
                Ok(Some(QuestCatalogEntry {
                    quest_id,
                    reward_exp,
                    reward_bits,
                    reward_items,
                    required_goals,
                }))
            }
            None => Ok(None),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestGoalRequirementEntry {
    pub goal_type: u8,
    pub target_id: i32,
    pub required_count: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestRewardItemEntry {
    pub item_id: i32,
    pub amount: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestCatalogEntry {
    pub quest_id: i32,
    #[serde(default)]
    pub reward_exp: i64,
    #[serde(default)]
    pub reward_bits: i64,
    #[serde(default)]
    pub reward_items: Vec<QuestRewardItemEntry>,
    #[serde(default)]
    pub required_goals: Vec<QuestGoalRequirementEntry>,
}

/// Parses a JSON array of quest catalog entries, rejecting non-positive `quest_id`
/// values and returning entries in deterministic ascending `quest_id` order.
pub fn parse_quest_catalog_json(json: &str) -> anyhow::Result<Vec<QuestCatalogEntry>> {
    let mut entries: Vec<QuestCatalogEntry> = serde_json::from_str(json)
        .map_err(|error| anyhow::anyhow!("invalid quest catalog JSON: {error}"))?;
    for entry in &entries {
        if entry.quest_id <= 0 {
            anyhow::bail!("quest catalog entry has non-positive quest_id {}", entry.quest_id);
        }
        if entry.reward_exp < 0 || entry.reward_bits < 0 {
            anyhow::bail!("quest catalog entry {} has negative reward", entry.quest_id);
        }
    }
    entries.sort_by_key(|entry| entry.quest_id);
    entries.dedup_by_key(|entry| entry.quest_id);
    Ok(entries)
}

struct PortalRow {
    id: i32,
    is_local: bool,
    destination_map_id: i16,
    destination_x: i32,
    destination_y: i32,
}

#[async_trait::async_trait]
impl PortalRepository for PgRepository {
    async fn portal_by_id(&self, portal_id: i32) -> anyhow::Result<Option<PortalDefinition>> {
        let pool = self.pool().clone();
        let row = sqlx::query_as!(
            PortalRow,
            "SELECT id, is_local, destination_map_id, destination_x, destination_y \
             FROM portals WHERE id = $1",
            portal_id,
        )
        .fetch_optional(&pool)
        .await
        .map_err(|e| anyhow::anyhow!("portal_by_id: {e}"))?;

        Ok(row.map(|r| PortalDefinition {
            id: r.id,
            is_local: r.is_local,
            destination_map_id: r.destination_map_id,
            destination_x: r.destination_x,
            destination_y: r.destination_y,
        }))
    
    }
}
