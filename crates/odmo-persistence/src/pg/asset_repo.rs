use anyhow::Context;
use odmo_application::game::{
    DigimonAssetRepository, EvolutionAssetRepository, ItemAssetRepository,
};
use odmo_types::{DigimonAsset, EvolutionAsset, ItemAsset};
use sqlx::types::Json;

use super::PgRepository;

impl EvolutionAssetRepository for PgRepository {
    fn evolution_assets(&self) -> anyhow::Result<Vec<EvolutionAsset>> {
        let pool = self.pool().clone();
        self.block_on(async move {
            let rows = sqlx::query_scalar!(
                r#"SELECT payload AS "payload: Json<EvolutionAsset>" FROM evolution_assets ORDER BY base_type"#
            )
            .fetch_all(&pool)
            .await
            .context("failed to load evolution_assets")?;
            Ok(rows.into_iter().map(|Json(asset)| asset).collect())
        })
    }
}

impl ItemAssetRepository for PgRepository {
    fn item_assets(&self) -> anyhow::Result<Vec<ItemAsset>> {
        let pool = self.pool().clone();
        self.block_on(async move {
            let rows = sqlx::query_scalar!(
                r#"SELECT payload AS "payload: Json<ItemAsset>" FROM item_assets ORDER BY item_id"#
            )
            .fetch_all(&pool)
            .await
            .context("failed to load item_assets")?;
            Ok(rows.into_iter().map(|Json(asset)| asset).collect())
        })
    }
}

impl DigimonAssetRepository for PgRepository {
    fn digimon_assets(&self) -> anyhow::Result<Vec<DigimonAsset>> {
        let pool = self.pool().clone();
        self.block_on(async move {
            let rows = sqlx::query_scalar!(
                r#"SELECT payload AS "payload: Json<DigimonAsset>" FROM digimon_assets ORDER BY digimon_id"#
            )
            .fetch_all(&pool)
            .await
            .context("failed to load digimon_assets")?;
            Ok(rows.into_iter().map(|Json(asset)| asset).collect())
        })
    }
}
