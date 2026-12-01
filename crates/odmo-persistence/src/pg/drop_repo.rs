use odmo_application::game::{DropCollectionResult, MapDropRepository};
use odmo_types::{DropSummary, InventorySnapshot, ItemRecord};

use super::PgRepository;
use super::character_repo::fetch_character_by_id_conn;
use super::convert::{
    current_unix_secs, decode_jsonb, i16_to_u8, i32_to_u32, i64_to_u64, u32_to_i32, u64_to_i64,
};

impl MapDropRepository for PgRepository {
    fn drops_by_map(&self, map_id: i16, channel: u8) -> anyhow::Result<Vec<DropSummary>> {
        let pool = self.pool().clone();
        let ch = i16::from(channel);
        self.block_on(async move {
            let rows: Vec<DropDb> = sqlx::query_as(
                "SELECT id, map_id, channel, handler, owner_character_id, owner_handler, \
                 item_id, amount, x, y, owner_expires_at_unix, expires_at_unix, \
                 bits_drop, no_owner, collected \
                 FROM map_drops \
                 WHERE map_id = $1 AND channel = $2 AND NOT collected \
                 ORDER BY handler",
            )
            .bind(map_id)
            .bind(ch)
            .fetch_all(&pool)
            .await?;

            let now = current_unix_secs()?;
            let mut active = Vec::with_capacity(rows.len());
            for row in rows {
                let mut drop = map_drop(row)?;
                if drop.expires_at_unix > 0 && now >= drop.expires_at_unix {
                    drop.collected = true;
                }
                if !drop.collected
                    && drop.owner_expires_at_unix > 0
                    && now >= drop.owner_expires_at_unix
                {
                    drop.no_owner = true;
                }
                if !drop.collected {
                    active.push(drop);
                }
            }
            Ok(active)
        })
    }

    fn collect_drop(
        &self,
        character_id: u64,
        map_id: i16,
        channel: u8,
        drop_handler: u32,
    ) -> anyhow::Result<DropCollectionResult> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let kind = drop_handler >> 16;
        let raw_handler = u32_to_i32(drop_handler, "map_drops.handler")?;
        let low_handler = if kind == 3 || kind == 0 {
            u32_to_i32(drop_handler & 0xFFFF, "map_drops.handler_low")?
        } else {
            raw_handler
        };
        let ch = i16::from(channel);

        self.block_on(async move {
            let mut tx = pool.begin().await?;
            let drop_row: Option<DropDb> = sqlx::query_as(
                "SELECT id, map_id, channel, handler, owner_character_id, owner_handler, \
                 item_id, amount, x, y, owner_expires_at_unix, expires_at_unix, \
                 bits_drop, no_owner, collected \
                 FROM map_drops \
                 WHERE map_id = $1 AND channel = $2 AND (handler = $3 OR handler = $4) \
                 ORDER BY (handler = $3) DESC \
                 LIMIT 1 \
                 FOR UPDATE",
            )
            .bind(map_id)
            .bind(ch)
            .bind(raw_handler)
            .bind(low_handler)
            .fetch_optional(&mut *tx)
            .await?;

            let Some(drop_raw) = drop_row else {
                return Ok(DropCollectionResult::Missing);
            };

            let drop_id = drop_raw.id;
            let mut drop = map_drop(drop_raw)?;

            let now = current_unix_secs()?;
            if drop.expires_at_unix > 0 && now >= drop.expires_at_unix {
                drop.collected = true;
            }
            if !drop.collected && drop.owner_expires_at_unix > 0 && now >= drop.owner_expires_at_unix
            {
                drop.no_owner = true;
            }

            if drop.collected {
                sqlx::query("DELETE FROM map_drops WHERE id = $1")
                    .bind(drop_id)
                    .execute(&mut *tx)
                    .await?;
                tx.commit().await?;
                return Ok(DropCollectionResult::Missing);
            }

            let char_row: Option<(i32, i32, serde_json::Value)> = sqlx::query_as(
                "SELECT current_x, current_y, inventory FROM characters WHERE id = $1 FOR UPDATE",
            )
            .bind(character_id_i64)
            .fetch_optional(&mut *tx)
            .await?;

            let Some((char_x, char_y, inv_json)) = char_row else {
                return Ok(DropCollectionResult::Missing);
            };

            let dx = (i64::from(drop.x) - i64::from(char_x)).pow(2);
            let dy = (i64::from(drop.y) - i64::from(char_y)).pow(2);
            let distance = ((dx + dy) as f64).sqrt() as i64;
            if distance >= 18_001 {
                return Ok(DropCollectionResult::TooFarAway);
            }

            if drop.owner_id != 0 && drop.owner_id != character_id && !drop.no_owner {
                return Ok(DropCollectionResult::NotTheOwner);
            }

            if drop.bits_drop {
                let amount = drop.amount;
                let mut inventory: InventorySnapshot =
                    decode_jsonb(inv_json, "characters", "inventory", character_id_i64)?;
                let delta = i64::from(amount.max(0));
                inventory.bits = inventory.bits.saturating_add(delta);
                let inv_ser = serde_json::to_value(&inventory)?;

                sqlx::query(
                    "UPDATE characters SET bits = bits + $1, inventory = $2 WHERE id = $3",
                )
                .bind(delta)
                .bind(&inv_ser)
                .bind(character_id_i64)
                .execute(&mut *tx)
                .await?;

                sqlx::query("DELETE FROM map_drops WHERE id = $1")
                    .bind(drop_id)
                    .execute(&mut *tx)
                    .await?;

                let character = fetch_character_by_id_conn(&mut *tx, character_id_i64).await?;
                tx.commit().await?;
                return Ok(DropCollectionResult::BitsCollected {
                    drop,
                    amount,
                    character,
                });
            }

            let mut inventory: InventorySnapshot =
                decode_jsonb(inv_json, "characters", "inventory", character_id_i64)?;

            if !add_inventory_item(&mut inventory.items, inventory.size, drop.item_id, drop.amount)
            {
                return Ok(DropCollectionResult::InventoryFull);
            }

            let item_id = drop.item_id;
            let amount = i16::try_from(drop.amount.clamp(i32::from(i16::MIN), i32::from(i16::MAX)))
                .unwrap_or(i16::MAX);

            let inv_ser = serde_json::to_value(&inventory)?;
            sqlx::query("UPDATE characters SET inventory = $1 WHERE id = $2")
                .bind(&inv_ser)
                .bind(character_id_i64)
                .execute(&mut *tx)
                .await?;

            sqlx::query("DELETE FROM map_drops WHERE id = $1")
                .bind(drop_id)
                .execute(&mut *tx)
                .await?;

            let character = fetch_character_by_id_conn(&mut *tx, character_id_i64).await?;
            tx.commit().await?;
            Ok(DropCollectionResult::ItemCollected {
                drop,
                item_id,
                amount,
                character,
            })
        })
    }

    fn spawn_drop(&self, mut drop: DropSummary) -> anyhow::Result<DropSummary> {
        let pool = self.pool().clone();
        let owner_character_id = if drop.owner_id == 0 {
            None
        } else {
            Some(u64_to_i64(drop.owner_id, "map_drops.owner_character_id")?)
        };
        let owner_handler_i32 = u32_to_i32(drop.owner_handler, "map_drops.owner_handler")?;
        let owner_exp_i64 = u64_to_i64(drop.owner_expires_at_unix, "map_drops.owner_expires_at_unix")?;
        let exp_i64 = u64_to_i64(drop.expires_at_unix, "map_drops.expires_at_unix")?;
        let ch = i16::from(drop.channel);
        let lock_key: i64 =
            ((i64::from(drop.map_id) & 0xFFFF) << 16) | (i64::from(drop.channel) & 0xFFFF);

        self.block_on(async move {
            let mut tx = pool.begin().await?;
            sqlx::query("SELECT pg_advisory_xact_lock($1)")
                .bind(lock_key)
                .execute(&mut *tx)
                .await?;

            let max_handler: (Option<i32>,) = sqlx::query_as(
                "SELECT MAX(handler) FROM map_drops WHERE map_id = $1 AND channel = $2",
            )
            .bind(drop.map_id)
            .bind(ch)
            .fetch_one(&mut *tx)
            .await?;

            let mut next_handler = max_handler
                .0
                .map_or(49_200, |h| h.saturating_add(1).max(49_200));
            if next_handler > 65_000 {
                next_handler = 49_200;
            }
            drop.handler = i32_to_u32(next_handler, "map_drops.handler")?;

            let row: (i64,) = sqlx::query_as(
                "INSERT INTO map_drops \
                 (map_id, channel, handler, owner_character_id, owner_handler, item_id, amount, \
                  x, y, owner_expires_at_unix, expires_at_unix, bits_drop, no_owner, collected) \
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14) RETURNING id",
            )
            .bind(drop.map_id)
            .bind(ch)
            .bind(next_handler)
            .bind(owner_character_id)
            .bind(owner_handler_i32)
            .bind(drop.item_id)
            .bind(drop.amount)
            .bind(drop.x)
            .bind(drop.y)
            .bind(owner_exp_i64)
            .bind(exp_i64)
            .bind(drop.bits_drop)
            .bind(drop.no_owner)
            .bind(drop.collected)
            .fetch_one(&mut *tx)
            .await?;

            tx.commit().await?;
            drop.id = i64_to_u64(row.0, "map_drops.id")?;
            Ok(drop)
        })
    }
}

#[derive(Debug, sqlx::FromRow)]
struct DropDb {
    id: i64,
    map_id: i16,
    channel: i16,
    handler: i32,
    owner_character_id: Option<i64>,
    owner_handler: i32,
    item_id: i32,
    amount: i32,
    x: i32,
    y: i32,
    owner_expires_at_unix: i64,
    expires_at_unix: i64,
    bits_drop: bool,
    no_owner: bool,
    collected: bool,
}

fn map_drop(row: DropDb) -> anyhow::Result<DropSummary> {
    let owner_id = match row.owner_character_id {
        Some(id) => i64_to_u64(id, "map_drops.owner_character_id")?,
        None => 0,
    };
    Ok(DropSummary {
        id: i64_to_u64(row.id, "map_drops.id")?,
        map_id: row.map_id,
        channel: i16_to_u8(row.channel, "map_drops.channel")?,
        handler: i32_to_u32(row.handler, "map_drops.handler")?,
        owner_id,
        owner_handler: i32_to_u32(row.owner_handler, "map_drops.owner_handler")?,
        item_id: row.item_id,
        amount: row.amount,
        x: row.x,
        y: row.y,
        owner_expires_at_unix: i64_to_u64(
            row.owner_expires_at_unix,
            "map_drops.owner_expires_at_unix",
        )?,
        expires_at_unix: i64_to_u64(row.expires_at_unix, "map_drops.expires_at_unix")?,
        bits_drop: row.bits_drop,
        no_owner: row.no_owner,
        collected: row.collected,
    })
}

fn add_inventory_item(items: &mut Vec<ItemRecord>, size: u16, item_id: i32, amount: i32) -> bool {
    let limit = usize::from(size);
    let safe_amount = amount.max(1);
    if let Some(existing) = items
        .iter_mut()
        .take(limit)
        .find(|item| item.item_id == item_id && item.amount > 0)
    {
        existing.amount = existing.amount.saturating_add(safe_amount);
        existing.sync_record();
        return true;
    }

    if let Some(empty) = items
        .iter_mut()
        .take(limit)
        .find(|item| item.item_id <= 0 || item.amount <= 0)
    {
        *empty = ItemRecord::new(item_id, safe_amount);
        return true;
    }

    if items.len() >= limit {
        return false;
    }

    items.push(ItemRecord::new(item_id, safe_amount));
    true
}
