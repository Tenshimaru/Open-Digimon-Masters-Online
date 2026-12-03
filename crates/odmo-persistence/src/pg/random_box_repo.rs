use odmo_application::game::RandomBoxRepository;
use odmo_types::RandomBoxReward;

use super::PgRepository;
use super::convert::{i32_to_u16, i64_to_u32};

impl RandomBoxRepository for PgRepository {
    fn random_box_rewards(&self) -> anyhow::Result<Vec<RandomBoxReward>> {
        let pool = self.pool().clone();
        self.block_on(async move {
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
        })
    }
}
