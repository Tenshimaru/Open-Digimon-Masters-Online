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
