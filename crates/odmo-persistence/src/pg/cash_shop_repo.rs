use anyhow::Context;

use odmo_application::game::CashShopRepository;

use super::PgRepository;

#[async_trait::async_trait]
impl CashShopRepository for PgRepository {
    async fn cash_shop_real_price(&self, product_id: i32) -> anyhow::Result<Option<i32>> {
        let pool = self.pool().clone();
        let row: Option<(i32,)> = sqlx::query_as(
            "SELECT real_price FROM cash_shop_products WHERE product_id = $1 AND activated = 1",
        )
        .bind(product_id)
        .fetch_optional(&pool)
        .await?;

        Ok(row.map(|(real_price,)| real_price))
    }

    async fn cash_shop_product_items(
        &self,
        product_id: i32,
    ) -> anyhow::Result<Vec<odmo_types::CashShopProductItem>> {
        let pool = self.pool().clone();
        let rows: Vec<(i32, i32, i32)> = sqlx::query_as(
            "SELECT product_id, item_id, amount FROM cash_shop_product_items \
             WHERE product_id = $1 ORDER BY item_id ASC",
        )
        .bind(product_id)
        .fetch_all(&pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|(product_id, item_id, amount)| odmo_types::CashShopProductItem {
                product_id,
                item_id,
                amount,
            })
            .collect())
    }

    async fn try_consume_cash_shop_order(
        &self,
        character_id: u64,
        order_id: u64,
        purchased_at_unix: u64,
    ) -> anyhow::Result<bool> {
        let character_id = i64::try_from(character_id)
            .context("cash shop character_id does not fit the order ledger")?;
        let order_id = i64::try_from(order_id)
            .context("cash shop order_id does not fit the order ledger")?;
        let purchased_at_unix = i64::try_from(purchased_at_unix)
            .context("cash shop purchase timestamp does not fit the order ledger")?;
        let pool = self.pool().clone();
        let result = sqlx::query(
            "INSERT INTO cash_shop_orders (character_id, order_id, purchased_at_unix) \
             VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
        )
        .bind(character_id)
        .bind(order_id)
        .bind(purchased_at_unix)
        .execute(&pool)
        .await?;

        Ok(result.rows_affected() > 0)
    }
}