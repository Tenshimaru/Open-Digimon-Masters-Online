use anyhow::Context;
use odmo_application::game::{
    DigimonAssetRepository, EvolutionAssetRepository, ItemAssetRepository,
};
use odmo_types::{DigimonAsset, EvolutionAsset, ItemAsset};
use sqlx::types::Json;

use super::PgRepository;

#[async_trait::async_trait]
impl EvolutionAssetRepository for PgRepository {
    async fn evolution_assets(&self) -> anyhow::Result<Vec<EvolutionAsset>> {
        let pool = self.pool().clone();
        let cached = self
            .asset_cache
            .evolution_assets
            .get_or_try_init(|| async move {
                let rows = sqlx::query_scalar!(
                    r#"SELECT payload AS "payload: Json<EvolutionAsset>" FROM evolution_assets ORDER BY base_type"#
                )
                .fetch_all(&pool)
                .await
                .context("failed to load evolution_assets")?;
                Ok::<_, anyhow::Error>(rows.into_iter().map(|Json(asset)| asset).collect())
            })
            .await?;
        Ok(cached.clone())
    }
}

#[async_trait::async_trait]
impl ItemAssetRepository for PgRepository {
    async fn item_assets(&self) -> anyhow::Result<Vec<ItemAsset>> {
        let pool = self.pool().clone();
        let cached = self
            .asset_cache
            .item_assets
            .get_or_try_init(|| async move {
                let rows = sqlx::query_scalar!(
                    r#"SELECT payload AS "payload: Json<ItemAsset>" FROM item_assets ORDER BY item_id"#
                )
                .fetch_all(&pool)
                .await
                .context("failed to load item_assets")?;
                Ok::<_, anyhow::Error>(rows.into_iter().map(|Json(asset)| asset).collect())
            })
            .await?;
        Ok(cached.clone())
    }
}

#[async_trait::async_trait]
impl DigimonAssetRepository for PgRepository {
    async fn digimon_assets(&self) -> anyhow::Result<Vec<DigimonAsset>> {
        let pool = self.pool().clone();
        let cached = self
            .asset_cache
            .digimon_assets
            .get_or_try_init(|| async move {
                let rows = sqlx::query_scalar!(
                    r#"SELECT payload AS "payload: Json<DigimonAsset>" FROM digimon_assets ORDER BY digimon_id"#
                )
                .fetch_all(&pool)
                .await
                .context("failed to load digimon_assets")?;
                Ok::<_, anyhow::Error>(rows.into_iter().map(|Json(asset)| asset).collect())
            })
            .await?;
        Ok(cached.clone())
    }
}
