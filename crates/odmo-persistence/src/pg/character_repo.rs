use anyhow::bail;
use odmo_application::character::{CharacterAccountRepository, CharacterRepository};
use odmo_application::game::GameFlowError;
use odmo_application::map_departure::MapDeparture;
use odmo_types::{
    Account, AccountId, ActiveBuffSnapshot, AttendanceStatus, CashShopHistoryEntry,
    ChannelAvailability, CharacterSummary, ConsignedShopListing, DEFAULT_START_MAP_ID,
    DEFAULT_START_X, DEFAULT_START_Y, DailyRewardStatus, DigimonArchiveEntry,
    DigiviceItemSnapshot, DigiviceSnapshot, EncyclopediaSnapshot, FriendListEntry, GuildSnapshot,
    HatchState, InventorySnapshot, ItemRecord, PartnerSlotSnapshot, QuestProgressSnapshot,
    RelationEntry, SealListSnapshot, SeasonPassState, UnionHackSlotRow, UserSettingEntry,
    XaiSnapshot,
};

use super::PgRepository;
use super::convert::{
    decode_jsonb, decode_jsonb_opt, escape_ilike_pattern, i16_to_u8, i32_to_u16, i32_to_u32,
    i64_to_u32, i64_to_u64, u64_to_i64,
};

#[derive(Debug, sqlx::FromRow)]
pub(crate) struct CharacterDb {
    pub id: i64,
    pub account_id: i64,
    pub slot: i16,
    pub name: String,
    pub model: i32,
    pub level: i16,
    pub current_experience: i64,
    pub general_handler: i32,
    pub partner_handler: i32,
    pub current_map_id: i16,
    pub current_x: i32,
    pub current_y: i32,
    pub current_z: f32,
    pub partner_current_x: i32,
    pub partner_current_y: i32,
    pub partner_current_z: f32,
    pub hp: i32,
    pub ds: i32,
    pub current_hp: i32,
    pub current_ds: i32,
    #[allow(dead_code)]
    pub state: i16,
    pub channel: i16,
    pub current_condition: i32,
    pub xgauge: i32,
    pub xcrystals: i16,
    pub bits: i64,
    pub server_experience: i32,
    pub premium: i32,
    pub silk: i32,
    pub membership_seconds: i64,
    pub digimon_slots: i16,
    pub archive_slots: i32,
    pub current_title: i32,
    pub damage_skin_id: i32,
    pub deck_buff_id: i32,
    pub jump_booster_count: i32,
    pub partner_current_slot: i16,
    pub partner_name: String,
    pub partner_level: i16,
    pub partner_model: i32,
    pub partner_current_type: i32,
    pub partner_hp: i32,
    pub partner_ds: i32,
    pub partner_current_hp: i32,
    pub partner_current_ds: i32,
    pub partner_exp: i64,
    pub partner_transcendence_exp: i64,
    pub partner_memory_skills: serde_json::Value,
    pub inventory: serde_json::Value,
    pub warehouse: serde_json::Value,
    pub extra_inventory: serde_json::Value,
    pub account_warehouse: Option<serde_json::Value>,
    pub seal_list: serde_json::Value,
    pub guild_snapshot: Option<serde_json::Value>,
    pub xai_snapshot: Option<serde_json::Value>,
    pub active_buffs: serde_json::Value,
    pub friends: serde_json::Value,
    pub foes: serde_json::Value,
    pub friended_character_ids: serde_json::Value,
    pub friend_list: serde_json::Value,
    pub map_regions: serde_json::Value,
    pub equipment: serde_json::Value,
    pub digivice: serde_json::Value,
    pub daily_reward: serde_json::Value,
    pub attendance: serde_json::Value,
    pub available_channels: serde_json::Value,
    pub partner_slots: serde_json::Value,
    pub encyclopedia: serde_json::Value,
    pub union_hack_slots: serde_json::Value,
    pub quest_progress: serde_json::Value,
    pub npc_repurchase_log: serde_json::Value,
    pub hatch_state: serde_json::Value,
    pub digimon_archive: serde_json::Value,
    pub user_settings: serde_json::Value,
    pub owned_titles: serde_json::Value,
    pub cash_shop_history: serde_json::Value,
    pub reward_storage: serde_json::Value,
    pub gift_storage: serde_json::Value,
    pub tamer_shop_listings: serde_json::Value,
    pub season_pass: serde_json::Value,
    pub map_regions_bytes: Option<Vec<u8>>,
    pub completed_quests_bitmap: Option<Vec<u8>>,
}

pub(crate) async fn fetch_character_by_id_conn(
    conn: &mut sqlx::PgConnection,
    character_id: i64,
) -> anyhow::Result<CharacterSummary> {
    let row = sqlx::query_as!(
        CharacterDb,
        "SELECT id, account_id, slot, name, model, level, current_experience, \
         general_handler, partner_handler, current_map_id, current_x, current_y, current_z, \
         partner_current_x, partner_current_y, partner_current_z, \
         hp, ds, current_hp, current_ds, state, channel, current_condition, \
         xgauge, xcrystals, bits, server_experience, premium, silk, membership_seconds, \
         digimon_slots, archive_slots, current_title, damage_skin_id, deck_buff_id, jump_booster_count, \
         partner_current_slot, partner_name, partner_level, partner_model, partner_current_type, \
         partner_hp, partner_ds, partner_current_hp, partner_current_ds, \
         partner_exp, partner_transcendence_exp, partner_memory_skills, \
         inventory, warehouse, extra_inventory, account_warehouse, seal_list, \
         guild_snapshot, xai_snapshot, active_buffs, friends, foes, friended_character_ids, \
         friend_list, map_regions, equipment, digivice, daily_reward, attendance, \
         available_channels, partner_slots, encyclopedia, union_hack_slots, quest_progress, \
         npc_repurchase_log, hatch_state, digimon_archive, user_settings, owned_titles, \
         cash_shop_history, reward_storage, gift_storage, tamer_shop_listings, season_pass, map_regions_bytes, completed_quests_bitmap \
         FROM characters WHERE id = $1",
        character_id,
    )
    .fetch_one(&mut *conn)
    .await?;

    let mut summary = row_to_character(row)?;
    hydrate_character_normalized(conn, &mut summary).await?;
    Ok(summary)
}

pub(crate) async fn lock_character_conn(
    conn: &mut sqlx::PgConnection,
    character_id: i64,
) -> anyhow::Result<CharacterSummary> {
    let row = sqlx::query_as!(
        CharacterDb,
        "SELECT id, account_id, slot, name, model, level, current_experience, \
         general_handler, partner_handler, current_map_id, current_x, current_y, current_z, \
         partner_current_x, partner_current_y, partner_current_z, \
         hp, ds, current_hp, current_ds, state, channel, current_condition, \
         xgauge, xcrystals, bits, server_experience, premium, silk, membership_seconds, \
         digimon_slots, archive_slots, current_title, damage_skin_id, deck_buff_id, jump_booster_count, \
         partner_current_slot, partner_name, partner_level, partner_model, partner_current_type, \
         partner_hp, partner_ds, partner_current_hp, partner_current_ds, \
         partner_exp, partner_transcendence_exp, partner_memory_skills, \
         inventory, warehouse, extra_inventory, account_warehouse, seal_list, \
         guild_snapshot, xai_snapshot, active_buffs, friends, foes, friended_character_ids, \
         friend_list, map_regions, equipment, digivice, daily_reward, attendance, \
         available_channels, partner_slots, encyclopedia, union_hack_slots, quest_progress, \
         npc_repurchase_log, hatch_state, digimon_archive, user_settings, owned_titles, \
         cash_shop_history, reward_storage, gift_storage, tamer_shop_listings, season_pass, map_regions_bytes, completed_quests_bitmap \
         FROM characters WHERE id = $1 FOR UPDATE",
        character_id,
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else {
        bail!("character {character_id} not found");
    };
    let mut summary = row_to_character(row)?;
    hydrate_character_normalized(conn, &mut summary).await?;
    Ok(summary)
}

async fn transition_map_conn(
    conn: &mut sqlx::PgConnection,
    character_id: u64,
    map_id: i16,
    x: i32,
    y: i32,
) -> anyhow::Result<CharacterSummary> {
    let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
    let row = sqlx::query_as!(
        CharacterDb,
        "UPDATE characters SET current_map_id = $1, current_x = $2, current_y = $3, \
         partner_current_x = $2, partner_current_y = $3, partner_current_z = 0.0 \
         WHERE id = $4 RETURNING \
         id, account_id, slot, name, model, level, current_experience, \
         general_handler, partner_handler, current_map_id, current_x, current_y, current_z, \
         partner_current_x, partner_current_y, partner_current_z, \
         hp, ds, current_hp, current_ds, state, channel, current_condition, \
         xgauge, xcrystals, bits, server_experience, premium, silk, membership_seconds, \
         digimon_slots, archive_slots, current_title, damage_skin_id, deck_buff_id, jump_booster_count, \
         partner_current_slot, partner_name, partner_level, partner_model, partner_current_type, \
         partner_hp, partner_ds, partner_current_hp, partner_current_ds, \
         partner_exp, partner_transcendence_exp, partner_memory_skills, \
         inventory, warehouse, extra_inventory, account_warehouse, seal_list, \
         guild_snapshot, xai_snapshot, active_buffs, friends, foes, friended_character_ids, \
         friend_list, map_regions, equipment, digivice, daily_reward, attendance, \
         available_channels, partner_slots, encyclopedia, union_hack_slots, quest_progress, \
         npc_repurchase_log, hatch_state, digimon_archive, user_settings, owned_titles, \
         cash_shop_history, reward_storage, gift_storage, tamer_shop_listings, season_pass, \
         map_regions_bytes, completed_quests_bitmap",
        map_id,
        x,
        y,
        character_id_i64,
    )
    .fetch_optional(conn)
    .await?;
    let Some(row) = row else {
        bail!("character {character_id} not found");
    };
    row_to_character(row)
}

async fn transition_channel_conn(
    conn: &mut sqlx::PgConnection,
    character: &CharacterSummary,
    channel: u8,
) -> anyhow::Result<CharacterSummary> {
    odmo_application::map_departure::validate_channel(character, channel)?;
    let character_id_i64 = u64_to_i64(character.id, "characters.id")?;
    let row = sqlx::query_as!(
        CharacterDb,
        "UPDATE characters SET channel = $1, partner_current_x = current_x, \
         partner_current_y = current_y, partner_current_z = 0.0 WHERE id = $2 RETURNING \
         id, account_id, slot, name, model, level, current_experience, \
         general_handler, partner_handler, current_map_id, current_x, current_y, current_z, \
         partner_current_x, partner_current_y, partner_current_z, \
         hp, ds, current_hp, current_ds, state, channel, current_condition, \
         xgauge, xcrystals, bits, server_experience, premium, silk, membership_seconds, \
         digimon_slots, archive_slots, current_title, damage_skin_id, deck_buff_id, jump_booster_count, \
         partner_current_slot, partner_name, partner_level, partner_model, partner_current_type, \
         partner_hp, partner_ds, partner_current_hp, partner_current_ds, \
         partner_exp, partner_transcendence_exp, partner_memory_skills, \
         inventory, warehouse, extra_inventory, account_warehouse, seal_list, \
         guild_snapshot, xai_snapshot, active_buffs, friends, foes, friended_character_ids, \
         friend_list, map_regions, equipment, digivice, daily_reward, attendance, \
         available_channels, partner_slots, encyclopedia, union_hack_slots, quest_progress, \
         npc_repurchase_log, hatch_state, digimon_archive, user_settings, owned_titles, \
         cash_shop_history, reward_storage, gift_storage, tamer_shop_listings, season_pass, \
         map_regions_bytes, completed_quests_bitmap",
        i16::from(channel),
        character_id_i64,
    )
    .fetch_one(conn)
    .await?;
    row_to_character(row)
}

async fn transition_jump_booster_conn(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    old: &CharacterSummary,
    request: odmo_application::map_departure::JumpBoosterRequest,
) -> anyhow::Result<odmo_application::map_departure::JumpBoosterCommit> {
    let mut candidate = old.clone();
    let same_map = request.dest_map_id == old.map_id;
    let consumed_inventory =
        odmo_application::map_departure::apply_jump_booster(&mut candidate, request)?;
    let character_id_i64 = u64_to_i64(old.id, "characters.id")?;
    let inventory_json = serde_json::to_value(&candidate.inventory)?;
    let map_regions_json = serde_json::to_value(&candidate.map_region)?;
    let map_regions_bytes = &candidate.map_region[..319];
    let row = sqlx::query_as::<_, CharacterDb>(
        "UPDATE characters SET current_map_id = $1, current_x = $2, current_y = $3, \
         partner_current_x = $2, partner_current_y = $3, partner_current_z = 0.0, \
         inventory = $4, map_regions = $5, map_regions_bytes = $6 \
         WHERE id = $7 RETURNING \
         id, account_id, slot, name, model, level, current_experience, \
         general_handler, partner_handler, current_map_id, current_x, current_y, current_z, \
         partner_current_x, partner_current_y, partner_current_z, \
         hp, ds, current_hp, current_ds, state, channel, current_condition, \
         xgauge, xcrystals, bits, server_experience, premium, silk, membership_seconds, \
         digimon_slots, archive_slots, current_title, damage_skin_id, deck_buff_id, jump_booster_count, \
         partner_current_slot, partner_name, partner_level, partner_model, partner_current_type, \
         partner_hp, partner_ds, partner_current_hp, partner_current_ds, \
         partner_exp, partner_transcendence_exp, partner_memory_skills, \
         inventory, warehouse, extra_inventory, account_warehouse, seal_list, \
         guild_snapshot, xai_snapshot, active_buffs, friends, foes, friended_character_ids, \
         friend_list, map_regions, equipment, digivice, daily_reward, attendance, \
         available_channels, partner_slots, encyclopedia, union_hack_slots, quest_progress, \
         npc_repurchase_log, hatch_state, digimon_archive, user_settings, owned_titles, \
         cash_shop_history, reward_storage, gift_storage, tamer_shop_listings, season_pass, \
         map_regions_bytes, completed_quests_bitmap",
    )
    .bind(candidate.map_id)
    .bind(candidate.x)
    .bind(candidate.y)
    .bind(&inventory_json)
    .bind(&map_regions_json)
    .bind(map_regions_bytes)
    .bind(character_id_i64)
    .fetch_one(&mut **tx)
    .await?;
    if consumed_inventory {
        sync_character_container(tx, character_id_i64, 0, &candidate.inventory).await?;
    }
    let committed = row_to_character(row)?;
    Ok(odmo_application::map_departure::JumpBoosterCommit {
        character: committed,
        consumed_inventory,
        same_map,
    })
}

#[async_trait::async_trait]
impl MapDeparture for PgRepository {
    async fn change_channel(
        &self,
        character_id: u64,
        channel: u8,
    ) -> Result<CharacterSummary, GameFlowError> {
        let result: anyhow::Result<CharacterSummary> = async {
            let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
            let mut tx = self.pool().begin().await?;
            let old = lock_character_conn(&mut tx, character_id_i64).await?;
            let committed = transition_channel_conn(&mut tx, &old, channel).await?;
            sqlx::query!(
                "DELETE FROM map_presence WHERE character_id = $1 AND map_id = $2 AND channel = $3",
                character_id_i64,
                old.map_id,
                i16::from(old.channel),
            )
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok(committed)
        }
        .await;
        result.map_err(odmo_application::map_departure::channel_change_error)
    }

    async fn depart(
        &self,
        character_id: u64,
        map_id: i16,
        x: i32,
        y: i32,
    ) -> Result<CharacterSummary, GameFlowError> {
        let result: anyhow::Result<CharacterSummary> = async {
            let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
            let mut tx = self.pool().begin().await?;
            // Lock character state before presence so registration and departure serialize.
            let old = lock_character_conn(&mut tx, character_id_i64).await?;
            let committed = transition_map_conn(&mut tx, character_id, map_id, x, y).await?;
            sqlx::query!(
                "DELETE FROM map_presence WHERE character_id = $1 AND map_id = $2 AND channel = $3",
                character_id_i64,
                old.map_id,
                i16::from(old.channel),
            )
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok(committed)
        }
        .await;
        result.map_err(|error| GameFlowError::Storage(error.to_string()))
    }

    async fn jump_booster(
        &self,
        character_id: u64,
        request: odmo_application::map_departure::JumpBoosterRequest,
    ) -> Result<odmo_application::map_departure::JumpBoosterCommit, GameFlowError> {
        let result: anyhow::Result<odmo_application::map_departure::JumpBoosterCommit> = async {
            let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
            let mut tx = self.pool().begin().await?;
            let old = lock_character_conn(&mut tx, character_id_i64).await?;
            let committed = transition_jump_booster_conn(&mut tx, &old, request).await?;
            sqlx::query!(
                "DELETE FROM map_presence WHERE character_id = $1 AND map_id = $2 AND channel = $3",
                character_id_i64,
                old.map_id,
                i16::from(old.channel),
            )
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok(committed)
        }
        .await;
        result.map_err(odmo_application::map_departure::jump_booster_error)
    }
}

fn decode_digivice_snapshot(
    value: serde_json::Value,
    row_id: i64,
) -> anyhow::Result<DigiviceSnapshot> {
    if let serde_json::Value::Object(ref map) = value
        && map.is_empty()
    {
        return Ok(DigiviceSnapshot::default());
    }
    if let serde_json::Value::Array(_) = value {
        let bytes: Vec<u8> = decode_jsonb(value, "characters", "digivice", row_id)?;
        let mut snapshot = DigiviceSnapshot::default();
        if bytes.len() >= 60 {
            snapshot.equipped_item = DigiviceItemSnapshot::from_record(bytes[0..60].to_vec());
        }
        snapshot.normalize();
        return Ok(snapshot);
    }
    let mut snapshot: DigiviceSnapshot = decode_jsonb(value, "characters", "digivice", row_id)?;
    snapshot.normalize();
    Ok(snapshot)
}

pub(crate) fn row_to_character(row: CharacterDb) -> anyhow::Result<CharacterSummary> {
    let id = row.id;
    let inventory: InventorySnapshot = decode_jsonb(row.inventory, "characters", "inventory", id)?;
    let warehouse: InventorySnapshot = decode_jsonb(row.warehouse, "characters", "warehouse", id)?;
    let extra_inventory: InventorySnapshot =
        decode_jsonb(row.extra_inventory, "characters", "extra_inventory", id)?;
    let account_warehouse: Option<InventorySnapshot> =
        decode_jsonb_opt(row.account_warehouse, "characters", "account_warehouse", id)?;
    let seal_list: SealListSnapshot = decode_jsonb(row.seal_list, "characters", "seal_list", id)?;
    let guild: Option<GuildSnapshot> =
        decode_jsonb_opt(row.guild_snapshot, "characters", "guild_snapshot", id)?;
    let xai: Option<XaiSnapshot> =
        decode_jsonb_opt(row.xai_snapshot, "characters", "xai_snapshot", id)?;
    let active_buffs: Vec<ActiveBuffSnapshot> =
        decode_jsonb(row.active_buffs, "characters", "active_buffs", id)?;
    let friends: Vec<RelationEntry> = decode_jsonb(row.friends, "characters", "friends", id)?;
    let foes: Vec<RelationEntry> = decode_jsonb(row.foes, "characters", "foes", id)?;
    let friended_character_ids: Vec<u64> = decode_jsonb(
        row.friended_character_ids,
        "characters",
        "friended_character_ids",
        id,
    )?;
    let friend_list: Vec<FriendListEntry> =
        decode_jsonb(row.friend_list, "characters", "friend_list", id)?;
    let mut map_region: Vec<u8> = match row.map_regions_bytes {
        Some(bytes) if bytes.len() == 319 => bytes,
        _ => decode_jsonb(row.map_regions, "characters", "map_regions", id)?,
    };
    if map_region.len() < 319 {
        map_region.resize(319, 0);
    }
    let mut equipment: Vec<u8> = decode_jsonb(row.equipment, "characters", "equipment", id)?;
    if equipment.len() < 16 * 69 {
        equipment.resize(16 * 69, 0);
    }
    let digivice = decode_digivice_snapshot(row.digivice, id)?;
    let daily_reward: DailyRewardStatus =
        decode_jsonb(row.daily_reward, "characters", "daily_reward", id)?;
    let attendance: AttendanceStatus =
        decode_jsonb(row.attendance, "characters", "attendance", id)?;
    let encyclopedia: EncyclopediaSnapshot =
        decode_jsonb(row.encyclopedia, "characters", "encyclopedia", id)?;
    let union_hack_slots: Vec<UnionHackSlotRow> =
        decode_jsonb(row.union_hack_slots, "characters", "union_hack_slots", id)?;
    let mut quest_progress: QuestProgressSnapshot =
        decode_jsonb(row.quest_progress, "characters", "quest_progress", id)?;
    if let Some(bitmap) = row.completed_quests_bitmap
        && bitmap.len() == 1152
    {
        quest_progress.completed_data = bitmap
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| i32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
    }
    let npc_repurchase_log: Vec<ItemRecord> =
        decode_jsonb(row.npc_repurchase_log, "characters", "npc_repurchase_log", id)?;
    let hatch_state: HatchState = decode_jsonb(row.hatch_state, "characters", "hatch_state", id)?;
    let digimon_archive: Vec<DigimonArchiveEntry> =
        decode_jsonb(row.digimon_archive, "characters", "digimon_archive", id)?;
    let user_settings: Vec<UserSettingEntry> =
        decode_jsonb(row.user_settings, "characters", "user_settings", id)?;
    let owned_titles: Vec<i16> =
        decode_jsonb(row.owned_titles, "characters", "owned_titles", id)?;
    let cash_shop_history: Vec<CashShopHistoryEntry> =
        decode_jsonb(row.cash_shop_history, "characters", "cash_shop_history", id)?;
    let reward_storage: Vec<ItemRecord> =
        decode_jsonb(row.reward_storage, "characters", "reward_storage", id)?;
    let gift_storage: Vec<ItemRecord> =
        decode_jsonb(row.gift_storage, "characters", "gift_storage", id)?;
    let tamer_shop_listings: Vec<ConsignedShopListing> = decode_jsonb(
        row.tamer_shop_listings,
        "characters",
        "tamer_shop_listings",
        id,
    )?;
    let season_pass: SeasonPassState =
        decode_jsonb(row.season_pass, "characters", "season_pass", id)?;
    let partner_memory_skills: [i32; 4] = decode_jsonb(
        row.partner_memory_skills,
        "characters",
        "partner_memory_skills",
        id,
    )?;
    let mut partner_slots: Vec<PartnerSlotSnapshot> =
        decode_jsonb(row.partner_slots, "characters", "partner_slots", id)?;
    let mut available_channels: Vec<ChannelAvailability> = decode_jsonb(
        row.available_channels,
        "characters",
        "available_channels",
        id,
    )?;

    let char_id_u64 = i64_to_u64(row.id, "characters.id")?;
    if char_id_u64 <= 300 && available_channels.len() < 3 {
        available_channels = vec![
            ChannelAvailability {
                channel: 0,
                load: 1,
            },
            ChannelAvailability {
                channel: 1,
                load: 1,
            },
            ChannelAvailability {
                channel: 2,
                load: 1,
            },
        ];
    }

    let partner_current_slot = i16_to_u8(row.partner_current_slot, "characters.partner_current_slot")?;
    let partner_level = i16_to_u8(row.partner_level, "characters.partner_level")?;

    let mut summary = CharacterSummary {
        id: char_id_u64,
        account_id: i64_to_u64(row.account_id, "characters.account_id")?,
        slot: i16_to_u8(row.slot, "characters.slot")?,
        map_id: row.current_map_id,
        x: row.current_x,
        y: row.current_y,
        z: row.current_z,
        channel: i16_to_u8(row.channel, "characters.channel")?,
        general_handler: i32_to_u32(row.general_handler, "characters.general_handler")?,
        model: row.model,
        level: i16_to_u8(row.level, "characters.level")?,
        name: row.name,
        current_experience: row.current_experience,
        hp: row.hp,
        ds: row.ds,
        current_hp: row.current_hp,
        current_ds: row.current_ds,
        current_condition: row.current_condition,
        inventory_bits: row.bits,
        inventory_size: inventory.size,
        warehouse_size: warehouse.size,
        account_warehouse_size: account_warehouse.as_ref().map_or(14, |w| w.size),
        extra_inventory_size: extra_inventory.size,
        inventory,
        warehouse,
        account_warehouse,
        extra_inventory,
        digimon_slots: i16_to_u8(row.digimon_slots, "characters.digimon_slots")?,
        current_title: i32_to_u16(row.current_title, "characters.current_title")?,
        map_region,
        archive_slots: row.archive_slots,
        deck_buff_id: row.deck_buff_id,
        equipment,
        digivice,
        active_buffs,
        seal_list,
        daily_reward,
        attendance,
        server_experience: row.server_experience,
        premium: row.premium,
        silk: row.silk,
        membership_seconds: i64_to_u32(row.membership_seconds, "characters.membership_seconds")?,
        available_channels,
        user_settings,
        friends,
        foes,
        friended_character_ids,
        guild,
        xai,
        current_xgauge: row.xgauge,
        current_xcrystals: row.xcrystals,
        partner_x: row.partner_current_x,
        partner_y: row.partner_current_y,
        partner_z: row.partner_current_z,
        partner_current_slot,
        partner_current_type: row.partner_current_type,
        partner_slots: Vec::new(),
        partner_model: row.partner_model,
        partner_level,
        partner_name: row.partner_name,
        partner_handler: i32_to_u32(row.partner_handler, "characters.partner_handler")?,
        partner_current_experience: row.partner_exp,
        partner_transcendence_experience: row.partner_transcendence_exp,
        partner_hp: row.partner_hp,
        partner_ds: row.partner_ds,
        partner_current_hp: row.partner_current_hp,
        partner_current_ds: row.partner_current_ds,
        quest_progress,
        encyclopedia,
        friend_list,
        cash_shop_history,
        digimon_archive,
        hatch_state,
        damage_skin_id: row.damage_skin_id,
        partner_memory_skills,
        active_deck_buff: row.deck_buff_id,
        owned_titles,
        jump_booster_count: row.jump_booster_count,
        season_pass,
        tamer_shop_listings,
        npc_repurchase_log,
        reward_storage,
        gift_storage,
        union_hack_slots,
        ..CharacterSummary::default()
    };

    if partner_slots.is_empty() {
        partner_slots.push(PartnerSlotSnapshot {
            slot: summary.partner_current_slot.max(1),
            digimon_type: summary.partner_current_type,
            model: summary.partner_model,
            level: summary.partner_level.max(1),
            name: summary.partner_name.clone(),
            hp: summary.partner_hp,
            ds: summary.partner_ds,
            current_hp: summary.partner_current_hp,
            current_ds: summary.partner_current_ds,
            ..PartnerSlotSnapshot::default()
        });
    } else if char_id_u64 <= 300 {
        for partner in &mut partner_slots {
            if partner.clone_level == 0 {
                partner.clone_level = 1;
            }
        }
    }

    if let Some(active_partner) = partner_slots
        .iter()
        .find(|p| p.slot == summary.partner_current_slot)
        .or_else(|| partner_slots.first())
        .cloned()
    {
        summary.partner_current_slot = active_partner.slot;
        summary.partner_current_type = active_partner.digimon_type;
        summary.partner_model = active_partner.model;
        summary.partner_level = active_partner.level.max(1);
        summary.partner_name = active_partner.name;
        summary.partner_size = active_partner.size;
        summary.partner_hatch_grade = active_partner.hatch_grade;
        summary.partner_hp = active_partner.hp;
        summary.partner_ds = active_partner.ds;
        summary.partner_current_hp = active_partner.current_hp;
        summary.partner_current_ds = active_partner.current_ds;
        summary.partner_de = active_partner.de;
        summary.partner_at = active_partner.at;
        summary.partner_fs = active_partner.fs;
        summary.partner_ev = active_partner.ev;
        summary.partner_cc = active_partner.cc;
        summary.partner_ms = active_partner.ms;
        summary.partner_as = active_partner.as_value;
        summary.partner_ht = active_partner.ht;
        summary.partner_ar = active_partner.ar;
        summary.partner_bl = active_partner.bl;
        summary.partner_clone_level = active_partner.clone_level;
        summary.partner_clone_at_value = active_partner.clone_at_value;
        summary.partner_clone_bl_value = active_partner.clone_bl_value;
        summary.partner_clone_ct_value = active_partner.clone_ct_value;
        summary.partner_clone_ev_value = active_partner.clone_ev_value;
        summary.partner_clone_hp_value = active_partner.clone_hp_value;
        summary.partner_clone_at_level = active_partner.clone_at_level;
        summary.partner_clone_bl_level = active_partner.clone_bl_level;
        summary.partner_clone_ct_level = active_partner.clone_ct_level;
        summary.partner_clone_ev_level = active_partner.clone_ev_level;
        summary.partner_clone_hp_level = active_partner.clone_hp_level;
        summary.partner_active_buffs = active_partner.active_buffs;
    }
    summary.partner_slots = partner_slots;
    Ok(summary)
}

#[async_trait::async_trait]
impl CharacterRepository for PgRepository {
    async fn list_characters_by_account(
        &self,
        account_id: AccountId,
    ) -> anyhow::Result<Vec<CharacterSummary>> {
        let pool = self.pool().clone();
        let account_id_i64 = u64_to_i64(account_id, "characters.account_id")?;
        async move {
            let rows = sqlx::query_as!(
                CharacterDb,
                "SELECT id, account_id, slot, name, model, level, current_experience, \
                 general_handler, partner_handler, current_map_id, current_x, current_y, current_z, \
                 partner_current_x, partner_current_y, partner_current_z, \
                 hp, ds, current_hp, current_ds, state, channel, current_condition, \
                 xgauge, xcrystals, bits, server_experience, premium, silk, membership_seconds, \
                 digimon_slots, archive_slots, current_title, damage_skin_id, deck_buff_id, jump_booster_count, \
                 partner_current_slot, partner_name, partner_level, partner_model, partner_current_type, \
                 partner_hp, partner_ds, partner_current_hp, partner_current_ds, \
                 partner_exp, partner_transcendence_exp, partner_memory_skills, \
                 inventory, warehouse, extra_inventory, account_warehouse, seal_list, \
                 guild_snapshot, xai_snapshot, active_buffs, friends, foes, friended_character_ids, \
                 friend_list, map_regions, equipment, digivice, daily_reward, attendance, \
                 available_channels, partner_slots, encyclopedia, union_hack_slots, quest_progress, \
                 npc_repurchase_log, hatch_state, digimon_archive, user_settings, owned_titles, \
                 cash_shop_history, reward_storage, gift_storage, tamer_shop_listings, season_pass, map_regions_bytes, completed_quests_bitmap \
                 FROM characters WHERE account_id = $1 ORDER BY slot",
                account_id_i64,
            )
            .fetch_all(&pool)
            .await
            .map_err(|e| anyhow::anyhow!("list_characters_by_account: {e}"))?;

            rows.into_iter().map(row_to_character).collect()
        }.await
    }

    async fn character_by_slot(
        &self,
        account_id: AccountId,
        slot: u8,
    ) -> anyhow::Result<Option<CharacterSummary>> {
        let pool = self.pool().clone();
        let account_id_i64 = u64_to_i64(account_id, "characters.account_id")?;
        let slot_i16 = i16::from(slot);
        async move {
            let row = sqlx::query_as!(
                CharacterDb,
                "SELECT id, account_id, slot, name, model, level, current_experience, \
                 general_handler, partner_handler, current_map_id, current_x, current_y, current_z, \
                 partner_current_x, partner_current_y, partner_current_z, \
                 hp, ds, current_hp, current_ds, state, channel, current_condition, \
                 xgauge, xcrystals, bits, server_experience, premium, silk, membership_seconds, \
                 digimon_slots, archive_slots, current_title, damage_skin_id, deck_buff_id, jump_booster_count, \
                 partner_current_slot, partner_name, partner_level, partner_model, partner_current_type, \
                 partner_hp, partner_ds, partner_current_hp, partner_current_ds, \
                 partner_exp, partner_transcendence_exp, partner_memory_skills, \
                 inventory, warehouse, extra_inventory, account_warehouse, seal_list, \
                 guild_snapshot, xai_snapshot, active_buffs, friends, foes, friended_character_ids, \
                 friend_list, map_regions, equipment, digivice, daily_reward, attendance, \
                 available_channels, partner_slots, encyclopedia, union_hack_slots, quest_progress, \
                 npc_repurchase_log, hatch_state, digimon_archive, user_settings, owned_titles, \
                 cash_shop_history, reward_storage, gift_storage, tamer_shop_listings, season_pass, map_regions_bytes, completed_quests_bitmap \
                 FROM characters WHERE account_id = $1 AND slot = $2",
                account_id_i64,
                slot_i16,
            )
            .fetch_optional(&pool)
            .await
            .map_err(|e| anyhow::anyhow!("character_by_slot: {e}"))?;

            let mut summary = match row.map(row_to_character).transpose()? {
                Some(s) => s,
                None => return Ok(None),
            };
            let mut conn = pool.acquire().await?;
            hydrate_character_normalized(&mut conn, &mut summary).await?;
            Ok(Some(summary))
        }.await
    }

    async fn character_by_id(&self, character_id: u64) -> anyhow::Result<Option<CharacterSummary>> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        async move {
            let row = sqlx::query_as!(
                CharacterDb,
                "SELECT id, account_id, slot, name, model, level, current_experience, \
                 general_handler, partner_handler, current_map_id, current_x, current_y, current_z, \
                 partner_current_x, partner_current_y, partner_current_z, \
                 hp, ds, current_hp, current_ds, state, channel, current_condition, \
                 xgauge, xcrystals, bits, server_experience, premium, silk, membership_seconds, \
                 digimon_slots, archive_slots, current_title, damage_skin_id, deck_buff_id, jump_booster_count, \
                 partner_current_slot, partner_name, partner_level, partner_model, partner_current_type, \
                 partner_hp, partner_ds, partner_current_hp, partner_current_ds, \
                 partner_exp, partner_transcendence_exp, partner_memory_skills, \
                 inventory, warehouse, extra_inventory, account_warehouse, seal_list, \
                 guild_snapshot, xai_snapshot, active_buffs, friends, foes, friended_character_ids, \
                 friend_list, map_regions, equipment, digivice, daily_reward, attendance, \
                 available_channels, partner_slots, encyclopedia, union_hack_slots, quest_progress, \
                 npc_repurchase_log, hatch_state, digimon_archive, user_settings, owned_titles, \
                 cash_shop_history, reward_storage, gift_storage, tamer_shop_listings, season_pass, map_regions_bytes, completed_quests_bitmap \
                 FROM characters WHERE id = $1",
                character_id_i64,
            )
            .fetch_optional(&pool)
            .await
            .map_err(|e| anyhow::anyhow!("character_by_id: {e}"))?;

            let mut summary = match row.map(row_to_character).transpose()? {
                Some(s) => s,
                None => return Ok(None),
            };
            let mut conn = pool.acquire().await?;
            let t0 = std::time::Instant::now();
            hydrate_character_normalized(&mut conn, &mut summary).await?;
            self.telemetry
                .hydrate_calls
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.telemetry.hydrate_total_us.fetch_add(
                t0.elapsed().as_micros() as u64,
                std::sync::atomic::Ordering::Relaxed,
            );
            Ok(Some(summary))
        }.await
    }

    async fn character_by_name(&self, name: &str) -> anyhow::Result<Option<CharacterSummary>> {
        let pool = self.pool().clone();
        let name = name.to_string();
        async move {
            let row = sqlx::query_as!(
                CharacterDb,
                "SELECT id, account_id, slot, name, model, level, current_experience, \
                 general_handler, partner_handler, current_map_id, current_x, current_y, current_z, \
                 partner_current_x, partner_current_y, partner_current_z, \
                 hp, ds, current_hp, current_ds, state, channel, current_condition, \
                 xgauge, xcrystals, bits, server_experience, premium, silk, membership_seconds, \
                 digimon_slots, archive_slots, current_title, damage_skin_id, deck_buff_id, jump_booster_count, \
                 partner_current_slot, partner_name, partner_level, partner_model, partner_current_type, \
                 partner_hp, partner_ds, partner_current_hp, partner_current_ds, \
                 partner_exp, partner_transcendence_exp, partner_memory_skills, \
                 inventory, warehouse, extra_inventory, account_warehouse, seal_list, \
                 guild_snapshot, xai_snapshot, active_buffs, friends, foes, friended_character_ids, \
                 friend_list, map_regions, equipment, digivice, daily_reward, attendance, \
                 available_channels, partner_slots, encyclopedia, union_hack_slots, quest_progress, \
                 npc_repurchase_log, hatch_state, digimon_archive, user_settings, owned_titles, \
                 cash_shop_history, reward_storage, gift_storage, tamer_shop_listings, season_pass, map_regions_bytes, completed_quests_bitmap \
                 FROM characters WHERE LOWER(name) = LOWER($1)",
                &name,
            )
            .fetch_optional(&pool)
            .await
            .map_err(|e| anyhow::anyhow!("character_by_name: {e}"))?;

            let mut summary = match row.map(row_to_character).transpose()? {
                Some(s) => s,
                None => return Ok(None),
            };
            let mut conn = pool.acquire().await?;
            hydrate_character_normalized(&mut conn, &mut summary).await?;
            Ok(Some(summary))
        }.await
    }

    async fn is_name_available(&self, name: &str) -> anyhow::Result<bool> {
        let pool = self.pool().clone();
        let name = name.to_string();
        async move {
            let exists = sqlx::query_scalar!(
                "SELECT id FROM characters WHERE LOWER(name) = LOWER($1) LIMIT 1",
                &name,
            )
            .fetch_optional(&pool)
            .await
            .map_err(|e| anyhow::anyhow!("is_name_available: {e}"))?;
            Ok(exists.is_none())
        }.await
    }

    async fn create_character(
        &self,
        account_id: AccountId,
        slot: u8,
        tamer_name: String,
        tamer_model: i32,
        partner_name: String,
        partner_model: i32,
    ) -> anyhow::Result<CharacterSummary> {
        let pool = self.pool().clone();
        let account_id_i64 = u64_to_i64(account_id, "characters.account_id")?;
        let slot_i16 = i16::from(slot);

        let default_char = CharacterSummary::default();
        let default_inv = serde_json::to_value(&default_char.inventory)?;
        let default_warehouse = serde_json::to_value(&default_char.warehouse)?;
        let default_extra_inv = serde_json::to_value(&default_char.extra_inventory)?;
        let default_account_warehouse = serde_json::to_value(&default_char.account_warehouse)?;
        let default_seals = serde_json::to_value(&default_char.seal_list)?;
        let default_channels = serde_json::to_value(&default_char.available_channels)?;
        let default_map_regions = serde_json::to_value(&default_char.map_region)?;
        let default_equipment = serde_json::to_value(&default_char.equipment)?;
        let mut default_digivice = DigiviceSnapshot::default();
        default_digivice.normalize();
        let default_digivice_json = serde_json::to_value(&default_digivice)?;
        let default_quest_progress = serde_json::to_value(&default_char.quest_progress)?;
        let default_partner_slots = serde_json::to_value(vec![PartnerSlotSnapshot {
            slot: 1,
            digimon_type: partner_model,
            model: partner_model,
            name: partner_name.clone(),
            ..PartnerSlotSnapshot::default()
        }])?;

        async move {
            let row = sqlx::query_as!(
                CharacterDb,
                "WITH alloc AS ( \
                     SELECT nextval('character_general_handler_seq')::int AS gh \
                 ) \
                 INSERT INTO characters ( \
                     account_id, slot, name, model, level, \
                     current_x, current_y, current_z, current_map_id, \
                     partner_current_x, partner_current_y, partner_current_z, \
                     partner_current_slot, channel, current_condition, \
                     general_handler, partner_handler, \
                     partner_name, partner_level, partner_model, partner_current_type, \
                     bits, xgauge, xcrystals, \
                     inventory, warehouse, extra_inventory, account_warehouse, \
                     seal_list, available_channels, partner_slots, \
                     map_regions, equipment, digivice, quest_progress \
                 ) \
                 SELECT \
                     $1, $2, $3, $4, 1, \
                     $5, $6, 0.0, $7, \
                     $5, $6, 0.0, \
                     1, 0, 0, \
                     alloc.gh, alloc.gh + 10000, \
                     $8, 1, $9, $9, \
                     0, 0, 0, \
                     $10, $11, $12, $13, \
                     $14, $15, $16, \
                     $17, $18, $19, $20 \
                 FROM alloc \
                 RETURNING \
                 id, account_id, slot, name, model, level, current_experience, \
                 general_handler, partner_handler, current_map_id, current_x, current_y, current_z, \
                 partner_current_x, partner_current_y, partner_current_z, \
                 hp, ds, current_hp, current_ds, state, channel, current_condition, \
                 xgauge, xcrystals, bits, server_experience, premium, silk, membership_seconds, \
                 digimon_slots, archive_slots, current_title, damage_skin_id, deck_buff_id, jump_booster_count, \
                 partner_current_slot, partner_name, partner_level, partner_model, partner_current_type, \
                 partner_hp, partner_ds, partner_current_hp, partner_current_ds, \
                 partner_exp, partner_transcendence_exp, partner_memory_skills, \
                 inventory, warehouse, extra_inventory, account_warehouse, seal_list, \
                 guild_snapshot, xai_snapshot, active_buffs, friends, foes, friended_character_ids, \
                 friend_list, map_regions, equipment, digivice, daily_reward, attendance, \
                 available_channels, partner_slots, encyclopedia, union_hack_slots, quest_progress, \
                 npc_repurchase_log, hatch_state, digimon_archive, user_settings, owned_titles, \
                 cash_shop_history, reward_storage, gift_storage, tamer_shop_listings, season_pass, \
                 map_regions_bytes, completed_quests_bitmap",
                account_id_i64,
                slot_i16,
                &tamer_name,
                tamer_model,
                DEFAULT_START_X,
                DEFAULT_START_Y,
                DEFAULT_START_MAP_ID,
                &partner_name,
                partner_model,
                &default_inv,
                &default_warehouse,
                &default_extra_inv,
                &default_account_warehouse,
                &default_seals,
                &default_channels,
                &default_partner_slots,
                &default_map_regions,
                &default_equipment,
                &default_digivice_json,
                &default_quest_progress,
            )
            .fetch_one(&pool)
            .await
            .map_err(|e| anyhow::anyhow!("create_character: {e}"))?;

            row_to_character(row)
        }.await
    }

    async fn delete_character(&self, account_id: AccountId, slot: u8) -> anyhow::Result<bool> {
        let pool = self.pool().clone();
        let account_id_i64 = u64_to_i64(account_id, "characters.account_id")?;
        let slot_i16 = i16::from(slot);
        async move {
            let result = sqlx::query!(
                "DELETE FROM characters WHERE account_id = $1 AND slot = $2",
                account_id_i64,
                slot_i16,
            )
            .execute(&pool)
            .await
            .map_err(|e| anyhow::anyhow!("delete_character: {e}"))?;
            Ok(result.rows_affected() > 0)
        }.await
    }

    async fn update_character_position(
        &self,
        character_id: u64,
        x: i32,
        y: i32,
        z: f32,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        async move {
            sqlx::query!(
                "UPDATE characters SET current_x = $1, current_y = $2, current_z = $3 WHERE id = $4",
                x,
                y,
                z,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_partner_position(
        &self,
        character_id: u64,
        x: i32,
        y: i32,
        z: f32,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        async move {
            sqlx::query!(
                "UPDATE characters \
                 SET partner_current_x = $1, partner_current_y = $2, partner_current_z = $3 \
                 WHERE id = $4",
                x,
                y,
                z,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn switch_partner(
        &self,
        character_id: u64,
        slot: u8,
    ) -> anyhow::Result<Option<CharacterSummary>> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        async move {
            let mut tx = pool.begin().await?;
            let row = sqlx::query_as!(
                CharacterDb,
                "SELECT id, account_id, slot, name, model, level, current_experience, \
                 general_handler, partner_handler, current_map_id, current_x, current_y, current_z, \
                 partner_current_x, partner_current_y, partner_current_z, \
                 hp, ds, current_hp, current_ds, state, channel, current_condition, \
                 xgauge, xcrystals, bits, server_experience, premium, silk, membership_seconds, \
                 digimon_slots, archive_slots, current_title, damage_skin_id, deck_buff_id, jump_booster_count, \
                 partner_current_slot, partner_name, partner_level, partner_model, partner_current_type, \
                 partner_hp, partner_ds, partner_current_hp, partner_current_ds, \
                 partner_exp, partner_transcendence_exp, partner_memory_skills, \
                 inventory, warehouse, extra_inventory, account_warehouse, seal_list, \
                 guild_snapshot, xai_snapshot, active_buffs, friends, foes, friended_character_ids, \
                 friend_list, map_regions, equipment, digivice, daily_reward, attendance, \
                 available_channels, partner_slots, encyclopedia, union_hack_slots, quest_progress, \
                 npc_repurchase_log, hatch_state, digimon_archive, user_settings, owned_titles, \
                 cash_shop_history, reward_storage, gift_storage, tamer_shop_listings, season_pass, map_regions_bytes, completed_quests_bitmap \
                 FROM characters WHERE id = $1 FOR UPDATE",
                character_id_i64,
            )
            .fetch_optional(&mut *tx)
            .await?;

            let Some(row) = row else {
                return Ok(None);
            };
            let mut character = row_to_character(row)?;
            let current_slot = character.partner_current_slot;
            if current_slot == slot {
                return Ok(None);
            }

            let Some(current_index) = character
                .partner_slots
                .iter()
                .position(|partner| partner.slot == current_slot)
            else {
                return Ok(None);
            };
            let Some(target_index) = character
                .partner_slots
                .iter()
                .position(|partner| partner.slot == slot)
            else {
                return Ok(None);
            };

            let mut previous_active = character.partner_slots[current_index].clone();
            previous_active.slot = slot;

            let mut next_active = character.partner_slots[target_index].clone();
            next_active.slot = current_slot;

            character.partner_slots[current_index] = next_active.clone();
            character.partner_slots[target_index] = previous_active;

            let slots_json = serde_json::to_value(&character.partner_slots)?;
            let updated = sqlx::query_as!(
                CharacterDb,
                "UPDATE characters SET \
                     partner_current_slot = $1, partner_name = $2, partner_level = $3, \
                     partner_model = $4, partner_current_type = $5, \
                     partner_hp = $6, partner_ds = $7, partner_current_hp = $8, partner_current_ds = $9, \
                     partner_slots = $10 \
                 WHERE id = $11 \
                 RETURNING \
                 id, account_id, slot, name, model, level, current_experience, \
                 general_handler, partner_handler, current_map_id, current_x, current_y, current_z, \
                 partner_current_x, partner_current_y, partner_current_z, \
                 hp, ds, current_hp, current_ds, state, channel, current_condition, \
                 xgauge, xcrystals, bits, server_experience, premium, silk, membership_seconds, \
                 digimon_slots, archive_slots, current_title, damage_skin_id, deck_buff_id, jump_booster_count, \
                 partner_current_slot, partner_name, partner_level, partner_model, partner_current_type, \
                 partner_hp, partner_ds, partner_current_hp, partner_current_ds, \
                 partner_exp, partner_transcendence_exp, partner_memory_skills, \
                 inventory, warehouse, extra_inventory, account_warehouse, seal_list, \
                 guild_snapshot, xai_snapshot, active_buffs, friends, foes, friended_character_ids, \
                 friend_list, map_regions, equipment, digivice, daily_reward, attendance, \
                 available_channels, partner_slots, encyclopedia, union_hack_slots, quest_progress, \
                 npc_repurchase_log, hatch_state, digimon_archive, user_settings, owned_titles, \
                 cash_shop_history, reward_storage, gift_storage, tamer_shop_listings, season_pass, \
                 map_regions_bytes, completed_quests_bitmap",
                i16::from(current_slot),
                &next_active.name,
                i16::from(next_active.level.max(1)),
                next_active.model,
                next_active.digimon_type,
                next_active.hp.max(1),
                next_active.ds.max(1),
                next_active.current_hp.max(0),
                next_active.current_ds.max(0),
                &slots_json,
                character_id_i64,
            )
            .fetch_one(&mut *tx)
            .await?;

            sync_character_partners(
                &mut tx,
                character_id_i64,
                current_slot,
                &character.partner_slots,
            )
            .await?;
            tx.commit().await?;
            Ok(Some(row_to_character(updated)?))
        }.await
    }

    async fn update_character_map(
        &self,
        character_id: u64,
        map_id: i16,
        x: i32,
        y: i32,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        async move {
            sqlx::query!(
                "UPDATE characters \
                 SET current_map_id = $1, current_x = $2, current_y = $3, \
                     partner_current_x = $2, partner_current_y = $3 \
                 WHERE id = $4",
                map_id,
                x,
                y,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn transition_character_map(
        &self,
        character_id: u64,
        map_id: i16,
        x: i32,
        y: i32,
    ) -> anyhow::Result<CharacterSummary> {
        let pool = self.pool().clone();
        async move {
            let mut tx = pool.begin().await?;
            let committed = transition_map_conn(&mut tx, character_id, map_id, x, y).await?;
            tx.commit().await?;
            Ok(committed)
        }.await
    }

    async fn transition_character_channel(
        &self,
        character_id: u64,
        channel: u8,
    ) -> anyhow::Result<CharacterSummary> {
        let pool = self.pool().clone();
        async move {
            let mut tx = pool.begin().await?;
            let old = lock_character_conn(&mut tx, u64_to_i64(character_id, "characters.id")?).await?;
            let committed = transition_channel_conn(&mut tx, &old, channel).await?;
            tx.commit().await?;
            Ok(committed)
        }.await
    }

    async fn transition_character_jump_booster(
        &self,
        character_id: u64,
        request: odmo_application::map_departure::JumpBoosterRequest,
    ) -> anyhow::Result<odmo_application::map_departure::JumpBoosterCommit> {
        let pool = self.pool().clone();
        async move {
            let mut tx = pool.begin().await?;
            let old = lock_character_conn(&mut tx, u64_to_i64(character_id, "characters.id")?).await?;
            let committed = transition_jump_booster_conn(&mut tx, &old, request).await?;
            tx.commit().await?;
            Ok(committed)
        }.await
    }

    async fn update_character_channel(&self, character_id: u64, channel: u8) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        async move {
            sqlx::query!(
                "UPDATE characters SET channel = $1 WHERE id = $2",
                i16::from(channel),
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn world_boss_respawns(
        &self,
        map_id: i16,
        channel: u8,
    ) -> anyhow::Result<Vec<odmo_types::WorldBossRespawnEntry>> {
        #[derive(sqlx::FromRow)]
        struct WorldBossRespawnRow {
            map_id: i16,
            channel: i16,
            source_mob_type: i32,
            target_mob_type: i32,
            state: i16,
            respawn_at_unix: i64,
        }
        let rows = sqlx::query_as::<_, WorldBossRespawnRow>(
            "SELECT map_id, channel, source_mob_type, target_mob_type, state, \
             EXTRACT(EPOCH FROM respawn_at)::BIGINT AS respawn_at_unix \
             FROM world_boss_respawn_state \
             WHERE map_id = $1 AND channel = $2 \
             ORDER BY source_mob_type ASC",
        )
        .bind(map_id)
        .bind(i16::from(channel))
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| odmo_types::WorldBossRespawnEntry {
                map_id: row.map_id,
                channel: row.channel.clamp(0, i16::from(u8::MAX)) as u8,
                source_mob_type: row.source_mob_type,
                target_mob_type: row.target_mob_type,
                state: row.state.clamp(0, i16::from(u8::MAX)) as u8,
                respawn_at_unix: row.respawn_at_unix,
            })
            .collect())
    }

    async fn upsert_world_boss_respawn(
        &self,
        entry: odmo_types::WorldBossRespawnEntry,
    ) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO world_boss_respawn_state \
             (map_id, channel, source_mob_type, target_mob_type, state, respawn_at) \
             VALUES ($1, $2, $3, $4, $5, TO_TIMESTAMP($6::DOUBLE PRECISION)) \
             ON CONFLICT (map_id, channel, source_mob_type) DO UPDATE SET \
             target_mob_type = EXCLUDED.target_mob_type, \
             state = EXCLUDED.state, \
             respawn_at = EXCLUDED.respawn_at",
        )
        .bind(entry.map_id)
        .bind(i16::from(entry.channel))
        .bind(entry.source_mob_type)
        .bind(entry.target_mob_type)
        .bind(i16::from(entry.state))
        .bind(entry.respawn_at_unix as f64)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    async fn update_user_settings(
        &self,
        character_id: u64,
        settings: Vec<UserSettingEntry>,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let settings_json = serde_json::to_value(&settings)?;
        async move {
            sqlx::query!(
                "UPDATE characters SET user_settings = $1 WHERE id = $2",
                &settings_json,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_inventory(
        &self,
        character_id: u64,
        inventory: InventorySnapshot,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let bits = inventory.bits.max(0);
        let inv_json = serde_json::to_value(&inventory)?;
        async move {
            let mut tx = pool.begin().await?;
            sqlx::query!(
                "UPDATE characters SET inventory = $1, bits = $2 WHERE id = $3",
                &inv_json,
                bits,
                character_id_i64,
            )
            .execute(&mut *tx)
            .await?;
            sync_character_container(&mut tx, character_id_i64, 0, &inventory).await?;
            tx.commit().await?;
            Ok(())
        }.await
    }

    async fn update_equipment(&self, character_id: u64, equipment: Vec<u8>) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let equip_json = serde_json::to_value(&equipment)?;
        async move {
            sqlx::query!(
                "UPDATE characters SET equipment = $1 WHERE id = $2",
                &equip_json,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_digivice(
        &self,
        character_id: u64,
        mut digivice: DigiviceSnapshot,
    ) -> anyhow::Result<()> {
        digivice.normalize();
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let digivice_json = serde_json::to_value(&digivice)?;
        async move {
            sqlx::query!(
                "UPDATE characters SET digivice = $1 WHERE id = $2",
                &digivice_json,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_extra_inventory(
        &self,
        character_id: u64,
        extra_inventory: InventorySnapshot,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let inv_json = serde_json::to_value(&extra_inventory)?;
        async move {
            let mut tx = pool.begin().await?;
            sqlx::query!(
                "UPDATE characters SET extra_inventory = $1 WHERE id = $2",
                &inv_json,
                character_id_i64,
            )
            .execute(&mut *tx)
            .await?;
            sync_character_container(&mut tx, character_id_i64, 2, &extra_inventory).await?;
            tx.commit().await?;
            Ok(())
        }.await
    }

    async fn update_warehouse(
        &self,
        character_id: u64,
        warehouse: InventorySnapshot,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let wh_json = serde_json::to_value(&warehouse)?;
        async move {
            let mut tx = pool.begin().await?;
            sqlx::query!(
                "UPDATE characters SET warehouse = $1 WHERE id = $2",
                &wh_json,
                character_id_i64,
            )
            .execute(&mut *tx)
            .await?;
            sync_character_container(&mut tx, character_id_i64, 1, &warehouse).await?;
            tx.commit().await?;
            Ok(())
        }.await
    }

    async fn update_account_warehouse(
        &self,
        character_id: u64,
        account_warehouse: InventorySnapshot,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let awh_json = serde_json::to_value(&account_warehouse)?;
        async move {
            let mut tx = pool.begin().await?;
            sqlx::query!(
                "UPDATE characters SET account_warehouse = $1 \
                 WHERE account_id = (SELECT account_id FROM characters WHERE id = $2)",
                &awh_json,
                character_id_i64,
            )
            .execute(&mut *tx)
            .await?;
            sync_account_warehouse(&mut tx, character_id_i64, &account_warehouse).await?;
            tx.commit().await?;
            Ok(())
        }.await
    }

    async fn update_character_map_region(
        &self,
        character_id: u64,
        map_id: i16,
        unlocked: bool,
    ) -> anyhow::Result<()> {
        self.update_character_map_region_bit(character_id, map_id, 0, unlocked).await
    }

    async fn update_character_map_region_bit(
        &self,
        character_id: u64,
        map_id: i16,
        region_idx: u8,
        unlocked: bool,
    ) -> anyhow::Result<()> {
        if !(0..319).contains(&map_id) || region_idx >= 8 {
            return Ok(());
        }
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        async move {
            let mut tx = pool.begin().await?;
            let raw = sqlx::query_scalar!(
                "SELECT map_regions FROM characters WHERE id = $1 FOR UPDATE",
                character_id_i64,
            )
            .fetch_optional(&mut *tx)
            .await?;
            let Some(raw) = raw else {
                return Ok(());
            };
            let mut regions: Vec<u8> =
                decode_jsonb(raw, "characters", "map_regions", character_id_i64)?;
            if regions.len() < 319 {
                regions.resize(319, 0);
            }
            let idx = map_id as usize;
            if unlocked {
                regions[idx] |= 1 << region_idx;
            } else {
                regions[idx] &= !(1 << region_idx);
            }
            let updated_json = serde_json::to_value(&regions)?;
            let map_regions_bytes = &regions[..319];
            sqlx::query!(
                "UPDATE characters SET map_regions = $1, map_regions_bytes = $2 WHERE id = $3",
                &updated_json,
                map_regions_bytes,
                character_id_i64,
            )
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            Ok(())
        }.await
    }

    async fn update_character_state(&self, character_id: u64, state: u8) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        async move {
            sqlx::query!(
                "UPDATE characters SET state = $1 WHERE id = $2",
                i16::from(state),
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_welcome_flag(&self, account_id: AccountId, welcome: bool) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let account_id_i64 = u64_to_i64(account_id, "accounts.id")?;
        async move {
            sqlx::query!(
                "UPDATE accounts SET welcome_sent = $1 WHERE id = $2",
                welcome,
                account_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_partner_type(&self, character_id: u64, new_type: i32) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        async move {
            let mut tx = pool.begin().await?;
            let row = sqlx::query!(
                "SELECT partner_current_slot, partner_slots FROM characters WHERE id = $1 FOR UPDATE",
                character_id_i64,
            )
            .fetch_optional(&mut *tx)
            .await?;

            let Some(row) = row else {
                return Ok(());
            };
            let current_slot = i16_to_u8(row.partner_current_slot, "characters.partner_current_slot")?;
            let mut slots: Vec<PartnerSlotSnapshot> =
                decode_jsonb(row.partner_slots, "characters", "partner_slots", character_id_i64)?;
            if let Some(active) = slots.iter_mut().find(|p| p.slot == current_slot) {
                active.digimon_type = new_type;
                active.model = new_type;
            }
            let slots_json = serde_json::to_value(&slots)?;

            sqlx::query!(
                "UPDATE characters \
                 SET partner_current_type = $1, partner_model = $1, partner_slots = $2 \
                 WHERE id = $3",
                new_type,
                &slots_json,
                character_id_i64,
            )
            .execute(&mut *tx)
            .await?;

            sync_character_partners(&mut tx, character_id_i64, current_slot, &slots).await?;
            tx.commit().await?;
            Ok(())
        }.await
    }

    async fn update_partner_roster(
        &self,
        character_id: u64,
        partner_current_slot: u8,
        partner_slots: Vec<PartnerSlotSnapshot>,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let active = partner_slots
            .iter()
            .find(|p| p.slot == partner_current_slot)
            .or_else(|| partner_slots.first())
            .cloned();
        let slots_json = serde_json::to_value(&partner_slots)?;

        async move {
            let mut tx = pool.begin().await?;
            if let Some(active) = active {
                sqlx::query!(
                    "UPDATE characters SET \
                         partner_current_slot = $1, partner_name = $2, partner_level = $3, \
                         partner_model = $4, partner_current_type = $5, \
                         partner_hp = $6, partner_ds = $7, partner_current_hp = $8, partner_current_ds = $9, \
                         partner_slots = $10 \
                     WHERE id = $11",
                    i16::from(partner_current_slot.max(1)),
                    &active.name,
                    i16::from(active.level.max(1)),
                    active.model,
                    active.digimon_type,
                    active.hp.max(1),
                    active.ds.max(1),
                    active.current_hp.max(0),
                    active.current_ds.max(0),
                    &slots_json,
                    character_id_i64,
                )
                .execute(&mut *tx)
                .await?;
            } else {
                sqlx::query!(
                    "UPDATE characters SET partner_current_slot = $1, partner_slots = $2 WHERE id = $3",
                    i16::from(partner_current_slot.max(1)),
                    &slots_json,
                    character_id_i64,
                )
                .execute(&mut *tx)
                .await?;
            }

            sync_character_partners(&mut tx, character_id_i64, partner_current_slot, &partner_slots)
                .await?;
            tx.commit().await?;
            Ok(())
        }.await
    }

    async fn update_quest_progress(
        &self,
        character_id: u64,
        progress: QuestProgressSnapshot,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let progress_json = serde_json::to_value(&progress)?;
        let mut completed_bitmap = vec![0u8; 1152];
        for (idx, word) in progress.completed_data.iter().take(1152 / 4).enumerate() {
            let bytes = word.to_le_bytes();
            let offset = idx * 4;
            completed_bitmap[offset..offset + 4].copy_from_slice(&bytes);
        }
        async move {
            let mut tx = pool.begin().await?;
            sqlx::query!(
                "UPDATE characters SET quest_progress = $1, completed_quests_bitmap = $2 WHERE id = $3",
                &progress_json,
                &completed_bitmap,
                character_id_i64,
            )
            .execute(&mut *tx)
            .await?;

            sqlx::query!(
                "DELETE FROM character_active_quests WHERE character_id = $1",
                character_id_i64,
            )
            .execute(&mut *tx)
            .await?;

            for quest in &progress.in_progress {
                if quest.quest_id <= 0 {
                    continue;
                }
                sqlx::query!(
                    "INSERT INTO character_active_quests \
                         (character_id, quest_id, goal_0, goal_1, goal_2, goal_3, goal_4) \
                     VALUES ($1, $2, $3, $4, $5, $6, $7) \
                     ON CONFLICT (character_id, quest_id) DO UPDATE \
                     SET goal_0 = EXCLUDED.goal_0, goal_1 = EXCLUDED.goal_1, \
                         goal_2 = EXCLUDED.goal_2, goal_3 = EXCLUDED.goal_3, \
                         goal_4 = EXCLUDED.goal_4, updated_at = NOW()",
                    character_id_i64,
                    quest.quest_id,
                    quest.goals[0].max(0),
                    quest.goals[1].max(0),
                    quest.goals[2].max(0),
                    quest.goals[3].max(0),
                    quest.goals[4].max(0),
                )
                .execute(&mut *tx)
                .await?;
            }

            tx.commit().await?;
            Ok(())
        }.await
    }

    async fn update_encyclopedia(
        &self,
        character_id: u64,
        encyclopedia: EncyclopediaSnapshot,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let enc_json = serde_json::to_value(&encyclopedia)?;
        async move {
            sqlx::query!(
                "UPDATE characters SET encyclopedia = $1 WHERE id = $2",
                &enc_json,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_friend_list(
        &self,
        character_id: u64,
        friends: Vec<FriendListEntry>,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let friends_json = serde_json::to_value(&friends)?;
        async move {
            sqlx::query!(
                "UPDATE characters SET friend_list = $1 WHERE id = $2",
                &friends_json,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_cash_shop_history(
        &self,
        character_id: u64,
        history: Vec<CashShopHistoryEntry>,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let hist_json = serde_json::to_value(&history)?;
        async move {
            sqlx::query!(
                "UPDATE characters SET cash_shop_history = $1 WHERE id = $2",
                &hist_json,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_digimon_archive(
        &self,
        character_id: u64,
        archive: Vec<DigimonArchiveEntry>,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let archive_json = serde_json::to_value(&archive)?;
        async move {
            sqlx::query!(
                "UPDATE characters SET digimon_archive = $1 WHERE id = $2",
                &archive_json,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_hatch_state(&self, character_id: u64, state: HatchState) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let state_json = serde_json::to_value(&state)?;
        async move {
            sqlx::query!(
                "UPDATE characters SET hatch_state = $1 WHERE id = $2",
                &state_json,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_damage_skin(&self, character_id: u64, skin_id: i32) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        async move {
            sqlx::query!(
                "UPDATE characters SET damage_skin_id = $1 WHERE id = $2",
                skin_id,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_current_title(&self, character_id: u64, title_id: u16) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        async move {
            sqlx::query!(
                "UPDATE characters SET current_title = $1 WHERE id = $2",
                i32::from(title_id),
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_owned_titles(&self, character_id: u64, owned: Vec<i16>) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let owned_json = serde_json::to_value(&owned)?;
        async move {
            sqlx::query!(
                "UPDATE characters SET owned_titles = $1 WHERE id = $2",
                &owned_json,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_tamer_model(&self, character_id: u64, model_id: i32) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        async move {
            sqlx::query!(
                "UPDATE characters SET model = $1 WHERE id = $2",
                model_id,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_tamer_name(&self, character_id: u64, new_name: &str) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let new_name = new_name.to_string();
        async move {
            sqlx::query!(
                "UPDATE characters SET name = $1 WHERE id = $2",
                &new_name,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_tamer_resources(
        &self,
        character_id: u64,
        current_hp: i32,
        current_ds: i32,
        current_xgauge: i32,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        async move {
            sqlx::query!(
                "UPDATE characters \
                 SET current_hp = LEAST(GREATEST($1, 0), hp), \
                     current_ds = LEAST(GREATEST($2, 0), ds), \
                     xgauge = GREATEST($3, 0) \
                 WHERE id = $4",
                current_hp,
                current_ds,
                current_xgauge,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_tamer_xai_resources(
        &self,
        character_id: u64,
        current_xgauge: i32,
        current_xcrystals: i16,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        sqlx::query(
            "UPDATE characters SET xgauge = GREATEST($1, 0), xcrystals = GREATEST($2, 0) WHERE id = $3",
        )
        .bind(current_xgauge)
        .bind(current_xcrystals)
        .bind(character_id_i64)
        .execute(&pool)
        .await?;
        Ok(())
    }

    async fn update_inventory_bits(&self, character_id: u64, bits: i64) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let safe_bits = bits.max(0);
        async move {
            sqlx::query!(
                "UPDATE characters \
                 SET bits = $1, \
                     inventory = jsonb_set(inventory, '{bits}', to_jsonb($1::bigint), true) \
                 WHERE id = $2",
                safe_bits,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_currencies(&self, character_id: u64, premium: i32, silk: i32) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        async move {
            sqlx::query!(
                "UPDATE characters SET premium = $1, silk = $2 WHERE id = $3",
                premium.max(0),
                silk.max(0),
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_seal_list(
        &self,
        character_id: u64,
        seal_list: SealListSnapshot,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let seal_json = serde_json::to_value(&seal_list)?;
        let leader_seq = seal_list.seal_leader_id;
        async move {
            let mut tx = pool.begin().await?;
            sqlx::query!(
                "UPDATE characters SET seal_list = $1 WHERE id = $2",
                &seal_json,
                character_id_i64,
            )
            .execute(&mut *tx)
            .await?;

            sqlx::query!(
                "DELETE FROM character_seals WHERE character_id = $1",
                character_id_i64,
            )
            .execute(&mut *tx)
            .await?;

            let mut leader_assigned = false;
            for seal in &seal_list.seals {
                if seal.seal_id <= 0 {
                    continue;
                }
                let is_leader = !leader_assigned
                    && leader_seq > 0
                    && seal.sequential_id == leader_seq;
                if is_leader {
                    leader_assigned = true;
                }
                sqlx::query!(
                    "INSERT INTO character_seals \
                         (character_id, seal_id, sequential_id, amount, favorite, is_leader) \
                     VALUES ($1, $2, $3, $4, $5, $6) \
                     ON CONFLICT (character_id, seal_id) DO UPDATE \
                     SET sequential_id = EXCLUDED.sequential_id, amount = EXCLUDED.amount, \
                         favorite = EXCLUDED.favorite, is_leader = EXCLUDED.is_leader",
                    character_id_i64,
                    seal.seal_id,
                    seal.sequential_id.max(0),
                    seal.amount.max(0),
                    seal.favorite,
                    is_leader,
                )
                .execute(&mut *tx)
                .await?;
            }

            tx.commit().await?;
            Ok(())
        }.await
    }

    async fn update_active_buffs(
        &self,
        character_id: u64,
        buffs: Vec<ActiveBuffSnapshot>,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let buffs_json = serde_json::to_value(&buffs)?;
        async move {
            sqlx::query!(
                "UPDATE characters SET active_buffs = $1 WHERE id = $2",
                &buffs_json,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_deck_buff(&self, character_id: u64, deck_buff_id: i32) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        async move {
            sqlx::query!(
                "UPDATE characters SET deck_buff_id = $1 WHERE id = $2",
                deck_buff_id,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_reward_storage(
        &self,
        character_id: u64,
        items: Vec<ItemRecord>,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let items_json = serde_json::to_value(&items)?;
        async move {
            sqlx::query!(
                "UPDATE characters SET reward_storage = $1 WHERE id = $2",
                &items_json,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_gift_storage(
        &self,
        character_id: u64,
        items: Vec<ItemRecord>,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let items_json = serde_json::to_value(&items)?;
        async move {
            sqlx::query!(
                "UPDATE characters SET gift_storage = $1 WHERE id = $2",
                &items_json,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn claim_account_warehouse_item(
        &self,
        character_id: u64,
        warehouse_slot: usize,
    ) -> anyhow::Result<odmo_application::character::AccountWarehouseClaimOutcome> {
        use odmo_application::character::AccountWarehouseClaimOutcome;
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let mut tx = pool.begin().await?;
        let row: Option<(i64, serde_json::Value, serde_json::Value)> = sqlx::query_as(
            "SELECT account_id, inventory, account_warehouse FROM characters WHERE id = $1 FOR UPDATE",
        )
        .bind(character_id_i64)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((account_id_i64, inv_raw, awh_raw)) = row else {
            return Ok(AccountWarehouseClaimOutcome::EmptyOrInvalid);
        };
        let mut inventory: InventorySnapshot =
            decode_jsonb(inv_raw, "characters", "inventory", character_id_i64)?;
        let mut warehouse: InventorySnapshot = if awh_raw.is_null() {
            InventorySnapshot {
                bits: 0,
                size: 49,
                items: Vec::new(),
            }
        } else {
            decode_jsonb(awh_raw, "characters", "account_warehouse", character_id_i64)?
        };
        if warehouse_slot >= warehouse.items.len() || warehouse.items[warehouse_slot].item_id <= 0 {
            return Ok(AccountWarehouseClaimOutcome::EmptyOrInvalid);
        }
        let Some(target_slot) = inventory.items.iter().position(|i| i.item_id == 0) else {
            return Ok(AccountWarehouseClaimOutcome::InventoryFull);
        };
        let claimed = std::mem::replace(
            &mut warehouse.items[warehouse_slot],
            ItemRecord::new(0, 0),
        );
        inventory.items[target_slot] = claimed.clone();
        let inv_json = serde_json::to_value(&inventory)?;
        let awh_json = serde_json::to_value(&warehouse)?;
        sqlx::query("UPDATE characters SET inventory = $1 WHERE id = $2")
            .bind(&inv_json)
            .bind(character_id_i64)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE characters SET account_warehouse = $1 WHERE account_id = $2")
            .bind(&awh_json)
            .bind(account_id_i64)
            .execute(&mut *tx)
            .await?;
        sync_character_container(&mut tx, character_id_i64, 0, &inventory).await?;
        sync_account_warehouse(&mut tx, character_id_i64, &warehouse).await?;
        tx.commit().await?;
        Ok(AccountWarehouseClaimOutcome::Claimed {
            inventory_slot: target_slot,
            item: claimed,
        })
    }

    async fn claim_gift_storage_item(
        &self,
        character_id: u64,
        gift_slot: usize,
    ) -> anyhow::Result<bool> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let mut tx = pool.begin().await?;
        let row: Option<(serde_json::Value, serde_json::Value)> = sqlx::query_as(
            "SELECT inventory, gift_storage FROM characters WHERE id = $1 FOR UPDATE",
        )
        .bind(character_id_i64)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((inv_raw, gift_raw)) = row else {
            return Ok(false);
        };
        let mut inventory: InventorySnapshot =
            decode_jsonb(inv_raw, "characters", "inventory", character_id_i64)?;
        let mut gifts: Vec<ItemRecord> =
            decode_jsonb(gift_raw, "characters", "gift_storage", character_id_i64)?;
        if gift_slot >= gifts.len() || gifts[gift_slot].item_id <= 0 {
            return Ok(false);
        }
        let Some(target_slot) = inventory.items.iter().position(|i| i.item_id == 0) else {
            return Ok(false);
        };
        let claimed = std::mem::replace(&mut gifts[gift_slot], ItemRecord::new(0, 0));
        inventory.items[target_slot] = claimed;
        let inv_json = serde_json::to_value(&inventory)?;
        let gifts_json = serde_json::to_value(&gifts)?;
        sqlx::query("UPDATE characters SET inventory = $1, gift_storage = $2 WHERE id = $3")
            .bind(&inv_json)
            .bind(&gifts_json)
            .bind(character_id_i64)
            .execute(&mut *tx)
            .await?;
        sync_character_container(&mut tx, character_id_i64, 0, &inventory).await?;
        tx.commit().await?;
        Ok(true)
    }

    async fn update_npc_repurchase_log(
        &self,
        character_id: u64,
        items: Vec<ItemRecord>,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let items_json = serde_json::to_value(&items)?;
        async move {
            sqlx::query!(
                "UPDATE characters SET npc_repurchase_log = $1 WHERE id = $2",
                &items_json,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_tamer_shop(
        &self,
        character_id: u64,
        listings: Vec<ConsignedShopListing>,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let listings_json = serde_json::to_value(&listings)?;
        async move {
            sqlx::query!(
                "UPDATE characters SET tamer_shop_listings = $1 WHERE id = $2",
                &listings_json,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn consign_buy_from_seller(
        &self,
        seller_id: u64,
        item_id: i32,
        amount: i32,
        total_cost: i64,
    ) -> anyhow::Result<bool> {
        use sqlx::Row;
        let seller_id_i64 = u64_to_i64(seller_id, "characters.id")?;
        let mut tx = self.pool().begin().await?;
        // Lock the seller row and read the listings and bits together so the
        // stock check, listing deduction, and seller bit credit form one
        // atomic step; a concurrent buyer on the same seller blocks on the row
        // lock and then re-reads the post-deduction stock.
        let row = sqlx::query(
            "SELECT tamer_shop_listings, bits FROM characters WHERE id = $1 FOR UPDATE",
        )
        .bind(seller_id_i64)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(row) = row else {
            return Ok(false);
        };
        let listings_value: serde_json::Value = row
            .try_get("tamer_shop_listings")
            .map_err(|error| anyhow::anyhow!("decode tamer_shop_listings: {error}"))?;
        let bits: i64 = row
            .try_get("bits")
            .map_err(|error| anyhow::anyhow!("decode bits: {error}"))?;
        let mut listings: Vec<ConsignedShopListing> = serde_json::from_value(listings_value)?;
        let Some(listing) = listings
            .iter_mut()
            .find(|l| l.item_id == item_id && i32::from(l.amount) >= amount)
        else {
            return Ok(false);
        };
        listing.amount = (i32::from(listing.amount) - amount).max(0) as i16;
        listings.retain(|l| l.amount > 0);
        let new_listings = serde_json::to_value(&listings)?;
        let new_bits = bits.saturating_add(total_cost);
        sqlx::query("UPDATE characters SET tamer_shop_listings = $1, bits = $2 WHERE id = $3")
            .bind(new_listings)
            .bind(new_bits)
            .bind(seller_id_i64)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(true)
    }

    async fn update_season_pass(
        &self,
        character_id: u64,
        state: SeasonPassState,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let state_json = serde_json::to_value(&state)?;
        async move {
            sqlx::query!(
                "UPDATE characters SET season_pass = $1 WHERE id = $2",
                &state_json,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_partner_resources(
        &self,
        character_id: u64,
        current_hp: i32,
        current_ds: i32,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        async move {
            let mut tx = pool.begin().await?;
            let row = sqlx::query!(
                "SELECT partner_current_slot, partner_hp, partner_ds, partner_slots \
                 FROM characters WHERE id = $1 FOR UPDATE",
                character_id_i64,
            )
            .fetch_optional(&mut *tx)
            .await?;

            let Some(row) = row else {
                return Ok(());
            };
            let current_slot = i16_to_u8(row.partner_current_slot, "characters.partner_current_slot")?;
            let mut slots: Vec<PartnerSlotSnapshot> =
                decode_jsonb(row.partner_slots, "characters", "partner_slots", character_id_i64)?;

            let mut clamped_hp = current_hp.clamp(0, row.partner_hp.max(1));
            let mut clamped_ds = current_ds.clamp(0, row.partner_ds.max(1));
            if let Some(active) = slots.iter_mut().find(|p| p.slot == current_slot) {
                clamped_hp = current_hp.clamp(0, active.hp.max(1));
                clamped_ds = current_ds.clamp(0, active.ds.max(1));
                active.current_hp = clamped_hp;
                active.current_ds = clamped_ds;
            }
            let slots_json = serde_json::to_value(&slots)?;

            sqlx::query!(
                "UPDATE characters \
                 SET partner_current_hp = $1, partner_current_ds = $2, partner_slots = $3 \
                 WHERE id = $4",
                clamped_hp,
                clamped_ds,
                &slots_json,
                character_id_i64,
            )
            .execute(&mut *tx)
            .await?;

            sync_character_partners(&mut tx, character_id_i64, current_slot, &slots).await?;
            tx.commit().await?;
            Ok(())
        }.await
    }

    async fn update_partner_name(&self, character_id: u64, new_name: &str) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let new_name = new_name.to_string();
        async move {
            let mut tx = pool.begin().await?;
            let row = sqlx::query!(
                "SELECT partner_current_slot, partner_slots FROM characters WHERE id = $1 FOR UPDATE",
                character_id_i64,
            )
            .fetch_optional(&mut *tx)
            .await?;

            let Some(row) = row else {
                return Ok(());
            };
            let current_slot = i16_to_u8(row.partner_current_slot, "characters.partner_current_slot")?;
            let mut slots: Vec<PartnerSlotSnapshot> =
                decode_jsonb(row.partner_slots, "characters", "partner_slots", character_id_i64)?;
            if let Some(active) = slots.iter_mut().find(|p| p.slot == current_slot) {
                active.name = new_name.clone();
            }
            let slots_json = serde_json::to_value(&slots)?;

            sqlx::query!(
                "UPDATE characters SET partner_name = $1, partner_slots = $2 WHERE id = $3",
                &new_name,
                &slots_json,
                character_id_i64,
            )
            .execute(&mut *tx)
            .await?;

            sync_character_partners(&mut tx, character_id_i64, current_slot, &slots).await?;
            tx.commit().await?;
            Ok(())
        }.await
    }

    async fn update_partner_memory_skills(
        &self,
        character_id: u64,
        skills: [i32; 4],
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let skills_json = serde_json::to_value(skills)?;
        async move {
            sqlx::query!(
                "UPDATE characters SET partner_memory_skills = $1 WHERE id = $2",
                &skills_json,
                character_id_i64,
            )
            .execute(&pool)
            .await?;
            Ok(())
        }.await
    }

    async fn update_character_experience(
        &self,
        character_id: u64,
        tamer_level: u8,
        tamer_exp: i64,
        partner_level: u8,
        partner_exp: i64,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let t_lvl = tamer_level.max(1);
        let t_exp = tamer_exp.max(0);
        let p_lvl = partner_level.max(1);
        let p_exp = partner_exp.max(0);

        async move {
            let mut tx = pool.begin().await?;
            let row = sqlx::query!(
                "SELECT partner_current_slot, partner_slots FROM characters WHERE id = $1 FOR UPDATE",
                character_id_i64,
            )
            .fetch_optional(&mut *tx)
            .await?;

            let Some(row) = row else {
                return Ok(());
            };
            let current_slot = i16_to_u8(row.partner_current_slot, "characters.partner_current_slot")?;
            let mut slots: Vec<PartnerSlotSnapshot> =
                decode_jsonb(row.partner_slots, "characters", "partner_slots", character_id_i64)?;
            if let Some(active) = slots.iter_mut().find(|p| p.slot == current_slot) {
                active.level = p_lvl;
            }
            let slots_json = serde_json::to_value(&slots)?;

            sqlx::query!(
                "UPDATE characters \
                 SET level = $1, current_experience = $2, \
                     partner_level = $3, partner_exp = $4, partner_slots = $5 \
                 WHERE id = $6",
                i16::from(t_lvl),
                t_exp,
                i16::from(p_lvl),
                p_exp,
                &slots_json,
                character_id_i64,
            )
            .execute(&mut *tx)
            .await?;

            sync_character_partners(&mut tx, character_id_i64, current_slot, &slots).await?;
            tx.commit().await?;
            Ok(())
        }.await
    }

    async fn union_hack_slots(&self, character_id: u64) -> anyhow::Result<Vec<UnionHackSlotRow>> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        async move {
            let row = sqlx::query_scalar!(
                "SELECT union_hack_slots FROM characters WHERE id = $1",
                character_id_i64,
            )
            .fetch_optional(&pool)
            .await?;
            match row {
                Some(value) => {
                    decode_jsonb(value, "characters", "union_hack_slots", character_id_i64)
                }
                None => Ok(Vec::new()),
            }
        }.await
    }

    async fn update_union_hack_slot(
        &self,
        character_id: u64,
        slot: u8,
        part_id: i32,
        grade: i16,
    ) -> anyhow::Result<bool> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "characters.id")?;
        let idx = usize::from(slot);
        async move {
            let mut tx = pool.begin().await?;
            let row = sqlx::query_scalar!(
                "SELECT union_hack_slots FROM characters WHERE id = $1 FOR UPDATE",
                character_id_i64,
            )
            .fetch_optional(&mut *tx)
            .await?;

            let Some(value) = row else {
                return Ok(false);
            };
            let mut slots: Vec<UnionHackSlotRow> =
                decode_jsonb(value, "characters", "union_hack_slots", character_id_i64)?;
            if idx >= slots.len() {
                if idx >= 16 {
                    return Ok(false);
                }
                slots.resize_with(idx + 1, UnionHackSlotRow::default);
            }
            if slots[idx].locked {
                bail!("union hack slot {slot} is locked on character_id={character_id}");
            }
            slots[idx].part_id = part_id;
            slots[idx].grade = grade;

            let updated = serde_json::to_value(&slots)?;
            sqlx::query!(
                "UPDATE characters SET union_hack_slots = $1 WHERE id = $2",
                &updated,
                character_id_i64,
            )
            .execute(&mut *tx)
            .await?;

            tx.commit().await?;
            Ok(true)
        }.await
    }

    async fn search_characters_by_name(
        &self,
        name_fragment: &str,
        limit: u32,
    ) -> anyhow::Result<Vec<CharacterSummary>> {
        let pool = self.pool().clone();
        let pattern = escape_ilike_pattern(name_fragment);
        let limit_i64 = i64::from(limit.max(1));
        async move {
            let rows = sqlx::query_as!(
                CharacterDb,
                "SELECT id, account_id, slot, name, model, level, current_experience, \
                 general_handler, partner_handler, current_map_id, current_x, current_y, current_z, \
                 partner_current_x, partner_current_y, partner_current_z, \
                 hp, ds, current_hp, current_ds, state, channel, current_condition, \
                 xgauge, xcrystals, bits, server_experience, premium, silk, membership_seconds, \
                 digimon_slots, archive_slots, current_title, damage_skin_id, deck_buff_id, jump_booster_count, \
                 partner_current_slot, partner_name, partner_level, partner_model, partner_current_type, \
                 partner_hp, partner_ds, partner_current_hp, partner_current_ds, \
                 partner_exp, partner_transcendence_exp, partner_memory_skills, \
                 inventory, warehouse, extra_inventory, account_warehouse, seal_list, \
                 guild_snapshot, xai_snapshot, active_buffs, friends, foes, friended_character_ids, \
                 friend_list, map_regions, equipment, digivice, daily_reward, attendance, \
                 available_channels, partner_slots, encyclopedia, union_hack_slots, quest_progress, \
                 npc_repurchase_log, hatch_state, digimon_archive, user_settings, owned_titles, \
                 cash_shop_history, reward_storage, gift_storage, tamer_shop_listings, season_pass, map_regions_bytes, completed_quests_bitmap \
                 FROM characters \
                 WHERE name ILIKE $1 ESCAPE '\\' \
                 ORDER BY LOWER(name), id \
                 LIMIT $2",
                &pattern,
                limit_i64,
            )
            .fetch_all(&pool)
            .await
            .map_err(|e| anyhow::anyhow!("search_characters_by_name: {e}"))?;

            rows.into_iter().map(row_to_character).collect()
        }.await
    }
}

#[async_trait::async_trait]
impl CharacterAccountRepository for PgRepository {
    async fn account_by_id(&self, account_id: AccountId) -> anyhow::Result<Option<Account>> {
        odmo_application::account::AccountRepository::account_by_id(self, account_id).await
    }
}

fn normalize_item_record_69(raw: &[u8]) -> Vec<u8> {
    let mut out = raw.to_vec();
    if out.len() > 69 {
        out.truncate(69);
    } else if out.len() < 69 {
        out.resize(69, 0);
    }
    out
}

/// Replaces the normalized partner rows. Loading prefers them over the JSONB slots, so
/// every write to `characters.partner_slots` must end up here too.
async fn sync_character_partners(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character_id: i64,
    current_slot: u8,
    partners: &[PartnerSlotSnapshot],
) -> anyhow::Result<()> {
    sqlx::query!(
        "DELETE FROM character_partners WHERE character_id = $1",
        character_id,
    )
    .execute(&mut **tx)
    .await?;

    for partner in partners {
        let slot_i16 = i16::from(partner.slot.max(1));
        let is_active = partner.slot == current_slot;
        let evolutions_json = serde_json::to_value(&partner.evolutions)?;
        let buffs_json = serde_json::to_value(&partner.active_buffs)?;
        sqlx::query!(
            "INSERT INTO character_partners ( \
                 character_id, slot, is_active, digimon_type, model, name, level, size, \
                 hatch_grade, hp, ds, current_hp, current_ds, at, de, fs, ev, cc, ms, \
                 as_value, ht, ar, bl, clone_level, ride_unlocked, ride_speed, \
                 evolutions, active_buffs \
             ) VALUES ( \
                 $1, $2, $3, $4, $5, $6, $7, $8, \
                 $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, \
                 $20, $21, $22, $23, $24, $25, $26, \
                 $27, $28 \
             )",
            character_id,
            slot_i16,
            is_active,
            partner.digimon_type.max(1),
            partner.model.max(1),
            &partner.name,
            i16::from(partner.level.max(1)),
            partner.size.max(0),
            i16::from(partner.hatch_grade.clamp(1, 6)),
            partner.hp.max(1),
            partner.ds.max(1),
            partner.current_hp.max(0),
            partner.current_ds.max(0),
            partner.at.max(0),
            partner.de.max(0),
            partner.fs.max(0),
            partner.ev.max(0),
            partner.cc.max(0),
            partner.ms.max(0),
            partner.as_value.max(0),
            partner.ht.max(0),
            partner.ar.max(0),
            partner.bl.max(0),
            i32::from(partner.clone_level.max(1)),
            false,
            0i32,
            &evolutions_json,
            &buffs_json,
        )
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

pub(super) async fn sync_character_container(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character_id: i64,
    container_kind: i16,
    snapshot: &InventorySnapshot,
) -> anyhow::Result<()> {
    let size_slots = i32::from(snapshot.size);
    sqlx::query!(
        "INSERT INTO character_containers (character_id, container_kind, size_slots) \
         VALUES ($1, $2, $3) \
         ON CONFLICT (character_id, container_kind) DO UPDATE \
         SET size_slots = EXCLUDED.size_slots",
        character_id,
        container_kind,
        size_slots,
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query!(
        "DELETE FROM character_items WHERE character_id = $1 AND container_kind = $2",
        character_id,
        container_kind,
    )
    .execute(&mut **tx)
    .await?;

    for (idx, item) in snapshot.items.iter().enumerate() {
        if item.item_id <= 0 || item.amount <= 0 {
            continue;
        }
        let slot_idx = i16::try_from(idx).unwrap_or(0).max(0);
        let record_bytes = normalize_item_record_69(&item.record);
        sqlx::query!(
            "INSERT INTO character_items (character_id, container_kind, slot_idx, item_id, amount, record_bytes) \
             VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (character_id, container_kind, slot_idx) DO UPDATE \
             SET item_id = EXCLUDED.item_id, amount = EXCLUDED.amount, record_bytes = EXCLUDED.record_bytes",
            character_id,
            container_kind,
            slot_idx,
            item.item_id,
            item.amount,
            &record_bytes,
        )
        .execute(&mut **tx)
        .await?;
    }

    Ok(())
}

async fn sync_account_warehouse(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character_id: i64,
    snapshot: &InventorySnapshot,
) -> anyhow::Result<()> {
    let row = sqlx::query!(
        "SELECT account_id FROM characters WHERE id = $1",
        character_id,
    )
    .fetch_optional(&mut **tx)
    .await?;
    let Some(row) = row else {
        return Ok(());
    };
    let account_id = row.account_id;
    let size_slots = i32::from(snapshot.size);
    let bits = snapshot.bits.max(0);

    sqlx::query!(
        "INSERT INTO account_warehouses (account_id, size_slots, bits) \
         VALUES ($1, $2, $3) \
         ON CONFLICT (account_id) DO UPDATE \
         SET size_slots = EXCLUDED.size_slots, bits = EXCLUDED.bits",
        account_id,
        size_slots,
        bits,
    )
    .execute(&mut **tx)
    .await?;

    sqlx::query!(
        "DELETE FROM account_warehouse_items WHERE account_id = $1",
        account_id,
    )
    .execute(&mut **tx)
    .await?;

    for (idx, item) in snapshot.items.iter().enumerate() {
        if item.item_id <= 0 || item.amount <= 0 {
            continue;
        }
        let slot_idx = i16::try_from(idx).unwrap_or(0).max(0);
        let record_bytes = normalize_item_record_69(&item.record);
        sqlx::query!(
            "INSERT INTO account_warehouse_items (account_id, slot_idx, item_id, amount, record_bytes) \
             VALUES ($1, $2, $3, $4, $5) \
             ON CONFLICT (account_id, slot_idx) DO UPDATE \
             SET item_id = EXCLUDED.item_id, amount = EXCLUDED.amount, record_bytes = EXCLUDED.record_bytes",
            account_id,
            slot_idx,
            item.item_id,
            item.amount,
            &record_bytes,
        )
        .execute(&mut **tx)
        .await?;
    }

    Ok(())
}

async fn hydrate_character_normalized(
    conn: &mut sqlx::PgConnection,
    summary: &mut CharacterSummary,
) -> anyhow::Result<()> {
    let character_id = u64_to_i64(summary.id, "characters.id")?;
    let account_id = u64_to_i64(summary.account_id, "characters.account_id")?;

    // 1. Normalized partner roster (falls back to JSONB when empty).
    let partner_rows = sqlx::query!(
        "SELECT slot, is_active, digimon_type, model, name, level, size, hatch_grade, \
                hp, ds, current_hp, current_ds, at, de, fs, ev, cc, ms, as_value, ht, ar, bl, \
                clone_level, evolutions, active_buffs \
         FROM character_partners \
         WHERE character_id = $1 \
         ORDER BY slot ASC",
        character_id,
    )
    .fetch_all(&mut *conn)
    .await?;

    if !partner_rows.is_empty() {
        let mut active_slot = summary.partner_current_slot;
        let mut slots = Vec::with_capacity(partner_rows.len());
        for row in partner_rows {
            let slot = u8::try_from(row.slot.max(1)).unwrap_or(1);
            if row.is_active {
                active_slot = slot;
            }
            let evolutions = decode_jsonb(row.evolutions, "character_partners", "evolutions", character_id)?;
            let active_buffs = decode_jsonb(row.active_buffs, "character_partners", "active_buffs", character_id)?;
            slots.push(PartnerSlotSnapshot {
                slot,
                digimon_type: row.digimon_type,
                model: row.model,
                name: row.name,
                level: u8::try_from(row.level.max(1)).unwrap_or(1),
                size: row.size,
                hatch_grade: u8::try_from(row.hatch_grade.clamp(1, 6)).unwrap_or(3),
                hp: row.hp,
                ds: row.ds,
                current_hp: row.current_hp,
                current_ds: row.current_ds,
                at: row.at,
                de: row.de,
                fs: row.fs,
                ev: row.ev,
                cc: row.cc,
                ms: row.ms,
                as_value: row.as_value,
                ht: row.ht,
                ar: row.ar,
                bl: row.bl,
                clone_level: u16::try_from(row.clone_level.max(1)).unwrap_or(1),
                evolutions,
                active_buffs,
                ..PartnerSlotSnapshot::default()
            });
        }
        if let Some(active) = slots.iter().find(|p| p.slot == active_slot).or_else(|| slots.first()).cloned() {
            summary.partner_current_slot = active.slot;
            summary.partner_current_type = active.digimon_type;
            summary.partner_model = active.model;
            summary.partner_level = active.level.max(1);
            summary.partner_name = active.name;
            summary.partner_size = active.size;
            summary.partner_hatch_grade = active.hatch_grade;
            summary.partner_hp = active.hp;
            summary.partner_ds = active.ds;
            summary.partner_current_hp = active.current_hp;
            summary.partner_current_ds = active.current_ds;
            summary.partner_at = active.at;
            summary.partner_de = active.de;
            summary.partner_fs = active.fs;
            summary.partner_ev = active.ev;
            summary.partner_cc = active.cc;
            summary.partner_ms = active.ms;
            summary.partner_as = active.as_value;
            summary.partner_ht = active.ht;
            summary.partner_ar = active.ar;
            summary.partner_bl = active.bl;
            summary.partner_clone_level = active.clone_level;
            summary.partner_active_buffs = active.active_buffs;
        }
        summary.partner_slots = slots;
    }

    // 2. Normalized character containers (0=inventory, 1=warehouse, 2=extra_inventory).
    let container_rows = sqlx::query!(
        "SELECT container_kind, size_slots \
         FROM character_containers \
         WHERE character_id = $1 AND container_kind IN (0, 1, 2)",
        character_id,
    )
    .fetch_all(&mut *conn)
    .await?;

    if !container_rows.is_empty() {
        let item_rows = sqlx::query!(
            "SELECT container_kind, slot_idx, item_id, amount, record_bytes \
             FROM character_items \
             WHERE character_id = $1 AND container_kind IN (0, 1, 2) \
             ORDER BY container_kind ASC, slot_idx ASC",
            character_id,
        )
        .fetch_all(&mut *conn)
        .await?;

        for crow in container_rows {
            let size = u16::try_from(crow.size_slots.clamp(0, i32::from(u16::MAX))).unwrap_or(0);
            let mut items = vec![ItemRecord::default(); usize::from(size)];
            for irow in item_rows.iter().filter(|r| r.container_kind == crow.container_kind) {
                let idx = usize::try_from(irow.slot_idx.max(0)).unwrap_or(0);
                if idx >= items.len() {
                    items.resize(idx + 1, ItemRecord::default());
                }
                items[idx] = ItemRecord {
                    item_id: irow.item_id,
                    amount: irow.amount,
                    record: normalize_item_record_69(&irow.record_bytes),
                };
            }
            match crow.container_kind {
                0 => {
                    summary.inventory.size = size;
                    summary.inventory.items = items;
                }
                1 => {
                    summary.warehouse.size = size;
                    summary.warehouse.items = items;
                }
                2 => {
                    summary.extra_inventory.size = size;
                    summary.extra_inventory.items = items;
                }
                _ => {}
            }
        }
    }

    // 3. Normalized account-wide shared warehouse.
    if let Some(awh) = sqlx::query!(
        "SELECT size_slots, bits FROM account_warehouses WHERE account_id = $1",
        account_id,
    )
    .fetch_optional(&mut *conn)
    .await?
    {
        let size = u16::try_from(awh.size_slots.clamp(0, i32::from(u16::MAX))).unwrap_or(14);
        let awh_items = sqlx::query!(
            "SELECT slot_idx, item_id, amount, record_bytes \
             FROM account_warehouse_items \
             WHERE account_id = $1 \
             ORDER BY slot_idx ASC",
            account_id,
        )
        .fetch_all(&mut *conn)
        .await?;

        let mut items = vec![ItemRecord::default(); usize::from(size)];
        for irow in awh_items {
            let idx = usize::try_from(irow.slot_idx.max(0)).unwrap_or(0);
            if idx >= items.len() {
                items.resize(idx + 1, ItemRecord::default());
            }
            items[idx] = ItemRecord {
                item_id: irow.item_id,
                amount: irow.amount,
                record: normalize_item_record_69(&irow.record_bytes),
            };
        }
        summary.account_warehouse = Some(InventorySnapshot {
            size,
            bits: awh.bits.max(0),
            items,
        });
    }

    // 4. Normalized seals.
    let seal_rows = sqlx::query!(
        "SELECT seal_id, sequential_id, amount, favorite, is_leader \
         FROM character_seals \
         WHERE character_id = $1 \
         ORDER BY sequential_id ASC, seal_id ASC",
        character_id,
    )
    .fetch_all(&mut *conn)
    .await?;

    if !seal_rows.is_empty() {
        let mut leader_id = 0i16;
        let mut seals = Vec::with_capacity(seal_rows.len());
        for row in seal_rows {
            if row.is_leader {
                leader_id = row.sequential_id;
            }
            seals.push(odmo_types::SealRecord {
                seal_id: row.seal_id,
                sequential_id: row.sequential_id,
                amount: row.amount,
                favorite: row.favorite,
            });
        }
        summary.seal_list.seal_leader_id = leader_id;
        summary.seal_list.seals = seals;
    }

    // 5. Normalized active quests.
    let quest_rows = sqlx::query!(
        "SELECT quest_id, goal_0, goal_1, goal_2, goal_3, goal_4 \
         FROM character_active_quests \
         WHERE character_id = $1 \
         ORDER BY quest_id ASC",
        character_id,
    )
    .fetch_all(&mut *conn)
    .await?;

    if !quest_rows.is_empty() {
        summary.quest_progress.in_progress = quest_rows
            .into_iter()
            .map(|row| odmo_types::InProgressQuest {
                quest_id: row.quest_id,
                goals: [row.goal_0, row.goal_1, row.goal_2, row.goal_3, row.goal_4],
            })
            .collect();
    }

    Ok(())
}
