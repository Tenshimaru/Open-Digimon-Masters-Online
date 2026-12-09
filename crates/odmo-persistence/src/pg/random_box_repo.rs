use odmo_application::game::RandomBoxRepository;
use odmo_types::{RandomBoxProduct, RandomBoxReward};

use super::PgRepository;
use super::convert::{i32_to_u16, i64_to_u32};

#[async_trait::async_trait]
impl RandomBoxRepository for PgRepository {
    async fn random_box_rewards(&self) -> anyhow::Result<Vec<RandomBoxReward>> {
        let pool = self.pool().clone();
        let rows = sqlx::query!(
            "SELECT item_id, amount, weight FROM random_box_rewards ORDER BY sort_order ASC"
        )
        .fetch_all(&pool)
        .await?;

        rows.into_iter()
            .map(|row| {
                Ok(RandomBoxReward {
                    item_id: row.item_id,
                    amount: i32_to_u16(row.amount, "random_box_rewards.amount")?,
                    weight: i64_to_u32(row.weight, "random_box_rewards.weight")?,
                })
            })
            .collect()
    
    }

    async fn random_box_products(&self) -> anyhow::Result<Vec<RandomBoxProduct>> {
        let pool = self.pool().clone();
        let rows: Vec<(i32, i32, i32, i32, i32)> = sqlx::query_as(
            "SELECT product_id, box_item_id, field_u16, rate, group_id \
             FROM random_box_products ORDER BY product_id ASC",
        )
        .fetch_all(&pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|(product_id, box_item_id, field_u16, rate, group_id)| RandomBoxProduct {
                product_id,
                box_item_id,
                field_u16,
                rate,
                group_id,
            })
            .collect())
    }

    async fn random_box_product(&self, product_id: i32) -> anyhow::Result<Option<RandomBoxProduct>> {
        let pool = self.pool().clone();
        let row: Option<(i32, i32, i32, i32, i32)> = sqlx::query_as(
            "SELECT product_id, box_item_id, field_u16, rate, group_id \
             FROM random_box_products WHERE product_id = $1",
        )
        .bind(product_id)
        .fetch_optional(&pool)
        .await?;

        Ok(row.map(
            |(product_id, box_item_id, field_u16, rate, group_id)| RandomBoxProduct {
                product_id,
                box_item_id,
                field_u16,
                rate,
                group_id,
            },
        ))
    }
}
