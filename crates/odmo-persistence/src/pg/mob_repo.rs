use anyhow::Context;
use odmo_application::game::MapMobRepository;
use odmo_types::{ActiveBuffSnapshot, MobSummary};

use super::PgRepository;
use super::convert::{decode_jsonb, i16_to_u8, i32_to_u32, i64_to_u64, u32_to_i32};

#[derive(Debug, sqlx::FromRow)]
struct MobRow {
    id: i64,
    map_id: i16,
    channel: i16,
    handler: i32,
    type_id: i32,
    model: i32,
    name: String,
    level: i16,
    x: i32,
    y: i32,
    previous_x: i32,
    previous_y: i32,
    current_hp: i32,
    max_hp: i32,
    respawn: bool,
    active_debuffs: serde_json::Value,
}

fn row_to_mob(r: MobRow) -> anyhow::Result<MobSummary> {
    let debuffs: Vec<ActiveBuffSnapshot> =
        decode_jsonb(r.active_debuffs, "map_mobs", "active_debuffs", r.id)?;

    Ok(MobSummary {
        id: i64_to_u64(r.id, "map_mobs.id")?,
        map_id: r.map_id,
        channel: i16_to_u8(r.channel, "map_mobs.channel")?,
        handler: i32_to_u32(r.handler, "map_mobs.handler")?,
        type_id: r.type_id,
        model: r.model,
        name: r.name,
        level: i16_to_u8(r.level, "map_mobs.level")?,
        x: r.x,
        y: r.y,
        previous_x: r.previous_x,
        previous_y: r.previous_y,
        current_hp: r.current_hp,
        max_hp: r.max_hp,
        grow_stack: 0,
        disposed_objects: 0,
        respawn: r.respawn,
        active_debuffs: debuffs,
    })
}

impl MapMobRepository for PgRepository {
    fn mobs_by_map(&self, map_id: i16, channel: u8) -> anyhow::Result<Vec<MobSummary>> {
        let pool = self.pool().clone();
        let ch = i16::from(channel);
        self.block_on(async move {
            let rows: Vec<MobRow> = sqlx::query_as(
                "SELECT id, map_id, channel, handler, type_id, model, name, level, \
                 x, y, previous_x, previous_y, current_hp, max_hp, respawn, active_debuffs \
                 FROM map_mobs WHERE map_id = $1 AND channel = $2 ORDER BY handler",
            )
            .bind(map_id)
            .bind(ch)
            .fetch_all(&pool)
            .await
            .context("failed to query mobs by map")?;

            rows.into_iter().map(row_to_mob).collect()
        })
    }

    fn update_mob_hp(
        &self,
        map_id: i16,
        channel: u8,
        handler: u32,
        current_hp: i32,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let ch = i16::from(channel);
        let handler_i32 = u32_to_i32(handler, "map_mobs.handler")?;
        let hp = current_hp.max(0);
        self.block_on(async move {
            sqlx::query(
                "UPDATE map_mobs SET current_hp = $1, alive = ($1 > 0) \
                 WHERE map_id = $2 AND channel = $3 AND handler = $4",
            )
            .bind(hp)
            .bind(map_id)
            .bind(ch)
            .bind(handler_i32)
            .execute(&pool)
            .await
            .context("failed to update mob hp")?;

            Ok(())
        })
    }
}
