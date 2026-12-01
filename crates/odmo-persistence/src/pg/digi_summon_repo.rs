use std::collections::HashMap;

use odmo_application::game::DigiSummonRepository;
use odmo_types::{DigiSummonProduct, DigiSummonReward, DigiSummonTicket};

use super::PgRepository;

impl DigiSummonRepository for PgRepository {
    fn digi_summon_products(&self) -> anyhow::Result<Vec<DigiSummonProduct>> {
        let pool = self.pool().clone();
        self.block_on(async move {
            let mut tx = pool.begin().await?;
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
                .execute(&mut *tx)
                .await?;

            let rows: Vec<(i64, i32, i32, i32, i32, i32, String, String, String)> = sqlx::query_as(
                "SELECT id, product_id, string_id, draw_count, rank, remaining_daily_limit, \
                 icon, name, description \
                 FROM digi_summon_products ORDER BY product_id",
            )
            .fetch_all(&mut *tx)
            .await?;

            if rows.is_empty() {
                tx.commit().await?;
                return Ok(Vec::new());
            }

            let tickets: Vec<(i64, i32, i32)> = sqlx::query_as(
                "SELECT product_row_id, item_id, cost FROM digi_summon_tickets ORDER BY id",
            )
            .fetch_all(&mut *tx)
            .await?;

            let rewards: Vec<(i64, i32, i32, i32, i32, i32, i32, i32)> = sqlx::query_as(
                "SELECT product_row_id, item_list_id, item_id, grade, amount, weight, \
                 reward_group, group_code \
                 FROM digi_summon_rewards ORDER BY id",
            )
            .fetch_all(&mut *tx)
            .await?;

            tx.commit().await?;

            let mut tickets_by_product: HashMap<i64, Vec<DigiSummonTicket>> = HashMap::new();
            for (product_row_id, item_id, cost) in tickets {
                tickets_by_product
                    .entry(product_row_id)
                    .or_default()
                    .push(DigiSummonTicket { item_id, cost });
            }

            let mut rewards_by_product: HashMap<i64, Vec<DigiSummonReward>> = HashMap::new();
            for (
                product_row_id,
                item_list_id,
                item_id,
                grade,
                amount,
                weight,
                group,
                group_code,
            ) in rewards
            {
                rewards_by_product
                    .entry(product_row_id)
                    .or_default()
                    .push(DigiSummonReward {
                        item_list_id,
                        item_id,
                        grade,
                        amount,
                        weight,
                        group,
                        group_code,
                    });
            }

            Ok(rows
                .into_iter()
                .map(
                    |(
                        row_id,
                        product_id,
                        string_id,
                        draw_count,
                        rank,
                        remaining_daily_limit,
                        icon,
                        name,
                        description,
                    )| DigiSummonProduct {
                        product_id,
                        string_id,
                        draw_count,
                        rank,
                        remaining_daily_limit,
                        icon,
                        name,
                        description,
                        tickets: tickets_by_product.remove(&row_id).unwrap_or_default(),
                        rewards: rewards_by_product.remove(&row_id).unwrap_or_default(),
                    },
                )
                .collect())
        })
    }
}
