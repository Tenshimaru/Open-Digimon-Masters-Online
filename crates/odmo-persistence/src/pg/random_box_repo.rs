use odmo_application::game::RandomBoxRepository;
use odmo_types::RandomBoxReward;

use super::PgRepository;
use super::convert::{i32_to_u16, i64_to_u32};

impl RandomBoxRepository for PgRepository {
    fn random_box_rewards(&self) -> anyhow::Result<Vec<RandomBoxReward>> {
        let pool = self.pool().clone();
        self.block_on(async move {
            let rows: Vec<(i32, i32, i64)> = sqlx::query_as(
                "SELECT item_id, amount, weight FROM random_box_rewards ORDER BY sort_order ASC",
            )
            .fetch_all(&pool)
            .await?;

            rows.into_iter()
                .map(|(item_id, amount, weight)| {
                    Ok(RandomBoxReward {
                        item_id,
                        amount: i32_to_u16(amount, "random_box_rewards.amount")?,
                        weight: i64_to_u32(weight, "random_box_rewards.weight")?,
                    })
                })
                .collect()
        })
    }
}
