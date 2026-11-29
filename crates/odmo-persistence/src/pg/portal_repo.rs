use odmo_application::game::{PortalDefinition, PortalRepository};

use super::PgRepository;

#[derive(sqlx::FromRow)]
struct PortalRow {
    id: i32,
    is_local: bool,
    destination_map_id: i16,
    destination_x: i32,
    destination_y: i32,
}

impl PortalRepository for PgRepository {
    fn portal_by_id(&self, portal_id: i32) -> anyhow::Result<Option<PortalDefinition>> {
        let pool = self.pool().clone();
        self.block_on(async move {
            let row: Option<PortalRow> = sqlx::query_as(
                "SELECT id, is_local, destination_map_id, destination_x, destination_y \
                 FROM portals WHERE id = $1",
            )
            .bind(portal_id)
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
        })
    }
}
