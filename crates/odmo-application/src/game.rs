use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, RwLock,
        atomic::{AtomicI16, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use thiserror::Error;

use odmo_protocol::game::{EvolutionUnlockItem, TamerSummonRequest};
use odmo_protocol::opcode::game as game_opcode;
use odmo_protocol::{
    ArenaFameInfoPacket, ArenaFameSeasonListPacket, ArenaOldRankingInfoPacket,
    ArenaRankingDailyLoadPacket, ArenaRankingDailyUpdatePointsPacket, ArenaRankingInfoPacket,
    AvailableChannelsPacket, BuddyAddPacket, BuddyNotFoundPacket, CashShopBuyResponsePacket,
    CashShopCoinsPacket, CashShopCropResponsePacket, CashShopWarehousePacket,
    CashTradeTimeoutPacket, ChangeLimitedAttributePacket, ChangeTamerModelPacket,
    ChannelSwitchConfirmPacket,
    CountedWordNoticePacket, DailyCheckEventInfoPacket, DailyCheckEventInfoRow,
    DailyCheckEventItemResultPacket, DetailStatPair, DigiSummonPurchaseResponsePacket,
    DigiSummonSyncResponsePacket, DigimonArchiveListPacket, DigimonEvolutionFailPacket,
    DigimonEvolutionSuccessPacket, DigimonSkillLevelUpPacket, DigimonToSpiritResultPacket,
    DigimonWalkPacket, DungeonArenaNextStagePacket, EncyclopediaDeckBuffUsePacket,
    EncyclopediaLoadPacket, EncyclopediaReceiveRewardItemPacket, ExtraInventorySortPacket,
    GameBattleOffPacket, GameBattleOnPacket, GameConnectionPacket, GameHpRatePacket,
    GameInitialInfoPacket, GameRequest, GameTargetInfoPacket, GiftStorageRetrievePacket,
    GuildAuthorityUpdatePacket, GuildCreateFailPacket, GuildCreateSuccessPacket, GuildDeletePacket,
    GuildHistoricPacket, GuildInformationPacket, GuildInviteAcceptPacket, GuildInviteDenyPacket,
    GuildInviteFailPacket, GuildInviteSuccessPacket, GuildMemberKickPacket, GuildMemberQuitPacket,
    GuildMessagePacket, GuildNoticeUpdatePacket, GuildPromotionDemotionPacket, HitPacket, HitType,
    InitUnionDataPacket, InventorySortLockResponsePacket, InventoryType, ItemConsumeFailPacket,
    ItemConsumeSuccessPacket, ItemCraftResponsePacket, ItemIdentifyPacket, ItemMoveFailPacket,
    ItemMoveSuccessPacket, ItemRerollPacket, ItemReturnPacket, ItemSocketIdentifyPacket,
    ItemSocketInPacket, ItemSocketOutPacket, ItemStoragePacket, JumpBoosterResultPacket,
    KillOnHitPacket, KillOnSkillPacket,
    LevelUpPacket, LoadBuffsPacket, LoadDropsPacket, LoadInventoryPacket, LoadMobBuffsPacket,
    LoadMobsPacket, LoadTamerPacket, LocalMapSwapPacket, MailInfoRow, MailListPacket,
    MailRecvPacket, MapSwapPacket, MembershipPacket, MissHitPacket, MonsterRespawnTimerPacket,
    MultiSellEntry, MultiSellResultPacket, NpcPurchaseResultPacket, NpcPurchaseRow,
    NpcRepurchaseBuyPacket, NpcRepurchaseListPacket, NpcSellResultPacket, NpcSellRow,
    OtherTamerDetailInfoPacket, PartnerSkillErrorPacket, PartnerSwitchFailurePacket,
    PartnerSwitchPacket, PartyChangeLootTypePacket, PartyCreatedPacket, PartyInvitePacket,
    PartyInviteResultPacket, PartyJoinPacket, PartyKickPacket, PartyLeaderChangedPacket,
    PartyLeavePacket, PartyMemberBuffChangePacket, PartyMemberBuffEntry,
    PartyMemberDisconnectedPacket, PartyMemberInfoPacket, PartyMemberListEntry,
    PartyMemberListPacket, PartyMemberMapChangePacket, PartyMemberPositionPacket, PickBitsPacket,
    PickItemFailPacket, PickItemFailReason, PickItemPacket, QuestCompletePacket,
    QuestCompleteRewardRow, QuestGoalUpdatePacket, RandomBoxListEntry,
    RandomBoxListResponsePacket, RandomBoxPurchaseResponsePacket, RawNoticeBody, RawNoticePacket,
    ReceiveExpPacket, RecompenseGainPacket, RepurchaseBuyRow, SealUnsealPacket,
    SealsPacket, SerializedItemRow, ServerExperiencePacket, SkillApplyAroundBody,
    SkillApplyAroundPacket, SkillStatRow, SpiritToDigimonResultPacket, SplitItemPacket,
    SvrSelectPortalFailurePacket, SyncChatLine, SyncChatRecord, SyncMegaphoneLine, SyncNamedLine,
    SyncWhisperLine, TamerAttendancePacket, TamerChangeNamePacket, TamerEquipItemPacket,
    TamerRelationsPacket, TamerSkillSuccessPacket, TamerWalkPacket, TamerXaiResourcesPacket,
    TimeRewardPacket, TradeAcceptPacket, TradeAddItemPacket, TradeAddMoneyPacket,
    TradeCancelPacket, TradeConfirmationPacket, TradeFinalConfirmationPacket,
    TradeInventoryLockPacket, TradeInventoryUnlockPacket, TradeRemoveItemPacket,
    TradeRequestErrorPacket, TradeRequestSuccessPacket, UnionHackModifyResponsePacket,
    UnionHackOpenResponsePacket, UnionHackSlot, UnloadDropsPacket, UnloadMobsPacket,
    UnloadTamerPacket, UpdateCurrentTitlePacket, UpdateMovementSpeedPacket, UpdateStatusPacket,
    XaiInfoPacket,
    game::{
        CombineResultResponsePacket, CombineSyncResponsePacket, FriendConnectPacket, GuildRankPacket,
        ItemInfoRow, MailDeleteResultPacket, MailDeleteRun, MailDetailPacket, MailSendPacket,
        MailWithdrawPacket, SkillUpdateCooldownPacket, UserSettingDataPacket,
    },
};
use odmo_types::{
    AccountId, CombineCeilingEntry, CombineItemRef, DigiCombineCatalog, DigiCombineReward,
    ItemRecord, MailRecord, RandomBoxReward, UnionCombineCatalog, UserSettingEntry, MAIL_TYPE_PLAYER,
};

use crate::{
    character::{CharacterAccountRepository, CharacterRepository},
    portal::{PortalBridge, SocialNotification, SocialNotificationKind},
};

const HANDSHAKE_DEGREE: i16 = 32321;
const START_TO_SEE_DISTANCE: i64 = 18_000;
const STOP_SEEING_DISTANCE: i64 = 18_001;
#[allow(dead_code)]
const PARTY_INVITE_IMPOSSIBLE: i32 = -3;
const PARTY_INVITE_OFFLINE: i32 = -2;
#[allow(dead_code)]
const PARTY_INVITE_REJECTED: i32 = -1;
const PARTY_INVITE_ALREADY_IN_PARTY: i32 = 0;
const PARTY_INVITE_ACCEPTED: i32 = 1;
const DIGI_SUMMON_SUCCESS: u8 = 0;
const DIGI_SUMMON_NO_PRODUCTS: u8 = 1;
const DIGI_SUMMON_INVALID_PRODUCT: u8 = 2;
const DIGI_SUMMON_NOT_ENOUGH_TICKET: u8 = 3;
const DIGI_SUMMON_INVENTORY_FULL: u8 = 4;

// Combine result byte: the wire carries a single `result` flag where zero is a
// successful roll/claim and any non-zero value rejects. There is no separate
// error enum, so distinct non-zero codes name the rejection causes.
const COMBINE_RESULT_SUCCESS: u8 = 0;
const COMBINE_RESULT_INVALID_GRID: u8 = 1;
const COMBINE_RESULT_MISSING_MATERIAL: u8 = 2;
const COMBINE_RESULT_INVENTORY_FULL: u8 = 3;
// Sync result mirrors the summon convention: zero for a populated catalog, one
// when there is nothing to roll.
const COMBINE_SYNC_NO_CATALOG: u8 = 1;

// Live rank status: 1 running, 2 waiting for the next period, 3 no next period.
const RANK_STATUS_END: u8 = 3;

// The Material_Grid is 11 row-groups of 4 cells; each group must be empty or
// full, so a valid submission carries a multiple of 4 filled nodes, capped at
// the full 11x4 grid.
const COMBINE_GRID_ROW_CELLS: usize = 4;
const COMBINE_GRID_MAX_NODES: usize = 44;
const EXTRA_EVOLUTION_ITEM_TO_DIGIMON: u16 = 1;
const EXTRA_EVOLUTION_DIGIMON_TO_ITEM: u16 = 2;
const EXTRA_EVOLUTION_NEED_ALL: u16 = 1;
const EXTRA_EVOLUTION_NEED_ONE: u16 = 2;
const CLIENT_TAMER_CLASS_BITS: u32 = 2;

#[derive(Debug, Clone)]
struct PendingPartyInvite {
    inviter_id: u64,
    target_id: u64,
}

#[derive(Debug, Clone)]
struct PendingGuildInvite {
    inviter_id: u64,
    #[allow(dead_code)]
    target_id: u64,
    guild_id: u32,
}

#[derive(Debug, Clone, Default)]
struct GuildRuntimeState {
    next_guild_id: u32,
    pending_invites: HashMap<u64, PendingGuildInvite>,
    guilds: HashMap<u32, GuildRoom>,
    guild_by_member: HashMap<u64, u32>,
}

// ---- Trade runtime state -----------------------------------------------------

#[derive(Debug, Clone, Default)]
struct TradeRuntimeState {
    /// Pending request: inviter_id -> target_id.
    pending_requests: HashMap<u64, u64>,
    /// Active trade sessions keyed by session id.
    sessions: HashMap<u64, TradeSession>,
    /// Reverse lookup: character_id -> session id.
    session_by_character: HashMap<u64, u64>,
    /// Counter for session ids.
    next_session_id: u64,
}

#[derive(Debug, Clone)]
struct TradeSession {
    #[allow(dead_code)]
    id: u64,
    side_a: TradeSideRuntime,
    side_b: TradeSideRuntime,
    confirmed_a: bool,
    confirmed_b: bool,
    #[allow(dead_code)]
    final_a: bool,
    #[allow(dead_code)]
    final_b: bool,
}

#[derive(Debug, Clone, Default)]
struct TradeSideRuntime {
    character_id: u64,
    handler: u32,
    items: Vec<(u8, i32, i16, i32)>, // (trade_slot, item_id, amount, source_inventory_slot)
    money: i64,
    locked: bool,
}

fn client_projected_tamer_uid(raw_handler: u32) -> u32 {
    (CLIENT_TAMER_CLASS_BITS << 14) | (raw_handler & 0x0FFF)
}

fn matches_tamer_target_handler(
    character: &odmo_types::CharacterSummary,
    target_handler: u32,
) -> bool {
    character.general_handler == target_handler
        || client_projected_tamer_uid(character.general_handler) == target_handler
}

fn matches_target_handler(entity_handler: u32, target_handler: u32) -> bool {
    entity_handler != 0
        && (entity_handler == target_handler
            || (entity_handler & 0xFFFF) == (target_handler & 0xFFFF)
                && ((target_handler >> 16) == 0 || (target_handler >> 16) == 1))
}

fn matches_mob_handler(mob_handler: u32, target_handler: u32) -> bool {
    let kind = target_handler >> 16;
    mob_handler == target_handler
        || ((kind == 0 || kind == 4) && (mob_handler & 0xFFFF) == (target_handler & 0xFFFF))
}

fn combat_hp_rate(current: i32, max: i32) -> u8 {
    if max <= 0 {
        return 255;
    }
    if current <= 0 {
        return 0;
    }
    ((i64::from(current) * 255) / i64::from(max)).clamp(1, 255) as u8
}

fn apply_level_gain(mut level: u8, mut exp: i64, gain: i64) -> (u8, i64, bool) {
    exp = exp.saturating_add(gain.max(0));
    let mut leveled_up = false;
    while level < 120 {
        let needed = i64::from(level.max(1)) * 200;
        if exp < needed {
            break;
        }
        exp -= needed;
        level = level.saturating_add(1);
        leveled_up = true;
    }
    (level.max(1), exp.max(0), leveled_up)
}

/// Enchant rows for the partner-detail grid in the fixed render order
/// `AT, CT, BL, HP, EV`, each as a `{kind, value}` pair.
fn other_tamer_detail_enchants(character: &odmo_types::CharacterSummary) -> Vec<DetailStatPair> {
    [
        character.partner_clone_at_value,
        character.partner_clone_ct_value,
        character.partner_clone_bl_value,
        character.partner_clone_hp_value,
        character.partner_clone_ev_value,
    ]
    .into_iter()
    .enumerate()
    .map(|(kind, value)| DetailStatPair {
        key: kind as u32,
        value: u32::from(value),
    })
    .collect()
}

/// Skill rows for the active evolution, as `{skill_id, level}` pairs. The slot
/// index is the skill id until a skill-asset table is wired in.
fn other_tamer_detail_skills(character: &odmo_types::CharacterSummary) -> Vec<DetailStatPair> {
    character
        .partner_slots
        .iter()
        .find(|slot| slot.slot == character.partner_current_slot)
        .and_then(|slot| {
            slot.evolutions
                .iter()
                .find(|evo| evo.evolution_type == character.partner_current_type)
                .or_else(|| slot.evolutions.first())
        })
        .map(|evo| {
            evo.skill_levels
                .iter()
                .enumerate()
                .map(|(idx, &level)| DetailStatPair {
                    key: idx as u32,
                    value: u32::from(level),
                })
                .collect()
        })
        .unwrap_or_default()
}

impl GuildRuntimeState {
    fn alloc_id(&mut self) -> u32 {
        if self.next_guild_id == 0 {
            self.next_guild_id = 1;
        }
        let id = self.next_guild_id;
        self.next_guild_id = self.next_guild_id.saturating_add(1);
        id
    }

    fn insert_snapshot(&mut self, guild: odmo_types::GuildSnapshot) {
        if guild.id == 0 {
            return;
        }
        self.next_guild_id = self.next_guild_id.max(guild.id.saturating_add(1));
        if let Some(existing) = self.guilds.get(&guild.id) {
            for member in &existing.members {
                self.guild_by_member.remove(&member.character_id);
            }
        }
        let leader_id = guild
            .members
            .iter()
            .find(|m| m.authority == 1)
            .or_else(|| guild.members.first())
            .map(|m| m.character_id)
            .unwrap_or(0);
        let members: Vec<GuildRoomMember> = guild
            .members
            .iter()
            .map(|m| GuildRoomMember {
                character_id: m.character_id,
                authority: m.authority,
                contribution: m.contribution,
                name: m.character_name.clone(),
            })
            .collect();
        for member in &members {
            self.guild_by_member.insert(member.character_id, guild.id);
        }
        self.guilds.insert(
            guild.id,
            GuildRoom {
                id: guild.id,
                name: guild.name,
                level: guild.level,
                current_experience: guild.current_experience,
                notice: guild.notice,
                extra_slots: guild.extra_slots,
                rank_position: guild.rank_position,
                leader_id,
                authorities: guild.authorities,
                members,
                historic: guild.historic,
            },
        );
    }
}

#[derive(Debug, Clone)]
struct GuildRoom {
    id: u32,
    name: String,
    level: u8,
    current_experience: i32,
    notice: String,
    extra_slots: i32,
    rank_position: i16,
    leader_id: u64,
    authorities: Vec<odmo_types::GuildAuthoritySnapshot>,
    members: Vec<GuildRoomMember>,
    historic: Vec<odmo_types::GuildHistoricEntry>,
}

#[derive(Debug, Clone)]
struct GuildRoomMember {
    character_id: u64,
    authority: u8,
    contribution: i32,
    name: String,
}

#[derive(Debug, Clone)]
struct PartyRuntimeState {
    next_party_id: u32,
    pending_invites: HashMap<u64, PendingPartyInvite>,
    parties: HashMap<u32, PartyGroup>,
    party_by_member: HashMap<u64, u32>,
}

impl Default for PartyRuntimeState {
    fn default() -> Self {
        Self {
            next_party_id: 1,
            pending_invites: HashMap::new(),
            parties: HashMap::new(),
            party_by_member: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone)]
struct PartyGroup {
    id: u32,
    leader_id: u64,
    loot_type: u32,
    rare_rate: u8,
    disp_rare_grade: u8,
    members: Vec<u64>,
}

#[derive(Debug, Clone)]
pub struct GameServiceConfig {
    pub portal_state_dir: PathBuf,
}

#[derive(Debug, Clone)]
pub struct GameSession {
    pub handshake_seed: i16,
    pub account_id: Option<AccountId>,
    pub character_id: Option<u64>,
    pub announced_friend_connect: bool,
    pub registered_map_presence: bool,
    pub viewed_characters: HashMap<u64, odmo_types::CharacterSummary>,
    pub viewed_mobs: HashMap<u64, odmo_types::MobSummary>,
    pub viewed_drops: HashMap<u64, odmo_types::DropSummary>,
}

impl GameSession {
    pub fn new(handshake_seed: i16) -> Self {
        Self {
            handshake_seed,
            account_id: None,
            character_id: None,
            announced_friend_connect: false,
            registered_map_presence: false,
            viewed_characters: HashMap::new(),
            viewed_mobs: HashMap::new(),
            viewed_drops: HashMap::new(),
        }
    }
}

#[async_trait::async_trait]
pub trait MapMobRepository: Send + Sync {
    async fn mobs_by_map(&self, map_id: i16, channel: u8) -> anyhow::Result<Vec<odmo_types::MobSummary>>;

    /// Persist the mob's current HP after a damage event. Default implementation is a
    /// no-op so backends that store transient mob state in memory don't need to override.
    async fn update_mob_hp(
        &self,
        _map_id: i16,
        _channel: u8,
        _handler: u32,
        _current_hp: i32,
    ) -> anyhow::Result<()> {
        Ok(())
    }
}

#[async_trait::async_trait]
pub trait MapDropRepository: Send + Sync {
    async fn drops_by_map(
        &self,
        map_id: i16,
        channel: u8,
    ) -> anyhow::Result<Vec<odmo_types::DropSummary>>;
    async fn collect_drop(
        &self,
        character_id: u64,
        map_id: i16,
        channel: u8,
        drop_handler: u32,
    ) -> anyhow::Result<DropCollectionResult>;

    /// Persist a newly spawned ground drop and return it with assigned id and handler.
    async fn spawn_drop(&self, drop: odmo_types::DropSummary) -> anyhow::Result<odmo_types::DropSummary> {
        Ok(drop)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum DropCollectionResult {
    Missing,
    NotTheOwner,
    InventoryFull,
    TooFarAway,
    BitsCollected {
        drop: odmo_types::DropSummary,
        amount: i32,
        character: odmo_types::CharacterSummary,
    },
    ItemCollected {
        drop: odmo_types::DropSummary,
        item_id: i32,
        amount: i16,
        character: odmo_types::CharacterSummary,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PortalDefinition {
    pub id: i32,
    pub is_local: bool,
    pub destination_map_id: i16,
    pub destination_x: i32,
    pub destination_y: i32,
}

impl PortalDefinition {
    /// Returns the source map ID encoded in the standard `map_id * 1000 + index` portal ID.
    pub fn source_map_id(&self) -> Option<i16> {
        if self.id <= 0 {
            return None;
        }
        i16::try_from(self.id / 1000).ok().filter(|&map_id| map_id > 0)
    }
}

#[async_trait::async_trait]
pub trait PortalRepository: Send + Sync {
    async fn portal_by_id(&self, portal_id: i32) -> anyhow::Result<Option<PortalDefinition>>;
}

fn default_npc_shop_type() -> u8 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NpcShopItem {
    pub item_id: i32,
    pub buy_price: i32,
    pub sell_price: i32,
    #[serde(default)]
    pub item_index: u16,
    #[serde(default)]
    pub barter_item_id: i32,
    #[serde(default)]
    pub barter_count: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NpcShopDefinition {
    pub npc_id: i32,
    pub map_id: i16,
    #[serde(default = "default_npc_shop_type")]
    pub shop_type: u8,
    pub items: Vec<NpcShopItem>,
}

#[async_trait::async_trait]
pub trait NpcShopRepository: Send + Sync {
    async fn shop_by_npc(&self, npc_id: i32, map_id: i16) -> anyhow::Result<Option<NpcShopDefinition>>;
}

#[async_trait::async_trait]
pub trait DigiSummonRepository: Send + Sync {
    async fn digi_summon_products(&self) -> anyhow::Result<Vec<odmo_types::DigiSummonProduct>>;
}

#[async_trait::async_trait]
pub trait ExtraEvolutionRepository: Send + Sync {
    async fn extra_evolution_npcs(&self) -> anyhow::Result<Vec<odmo_types::ExtraEvolutionNpc>>;
}

#[async_trait::async_trait]
pub trait ItemAssetRepository: Send + Sync {
    async fn item_assets(&self) -> anyhow::Result<Vec<odmo_types::ItemAsset>>;
}

#[async_trait::async_trait]
pub trait EvolutionAssetRepository: Send + Sync {
    async fn evolution_assets(&self) -> anyhow::Result<Vec<odmo_types::EvolutionAsset>>;
}

#[async_trait::async_trait]
pub trait DigimonAssetRepository: Send + Sync {
    async fn digimon_assets(&self) -> anyhow::Result<Vec<odmo_types::DigimonAsset>>;
}

#[async_trait::async_trait]
pub trait DigiCombineRepository: Send + Sync {
    async fn digi_combine_catalog(&self) -> anyhow::Result<DigiCombineCatalog>;
}

#[async_trait::async_trait]
pub trait UnionCombineRepository: Send + Sync {
    async fn union_combine_catalog(&self) -> anyhow::Result<UnionCombineCatalog>;
}

#[async_trait::async_trait]
pub trait RandomBoxRepository: Send + Sync {
    /// The weighted reward pool a random box rolls a single reward from.
    async fn random_box_rewards(&self) -> anyhow::Result<Vec<RandomBoxReward>>;
}

#[async_trait::async_trait]
pub trait MailRepository: Send + Sync {
    async fn list_mails_by_character(&self, character_id: u64) -> anyhow::Result<Vec<MailRecord>>;

    async fn mail_by_id(&self, character_id: u64, mail_id: u64) -> anyhow::Result<Option<MailRecord>>;

    async fn create_mail(&self, mail: MailRecord) -> anyhow::Result<MailRecord>;

    async fn mark_mail_read(&self, character_id: u64, mail_id: u64)
        -> anyhow::Result<Option<MailRecord>>;

    /// Clears attached bits/items and sets `has_withdrawn = true`, returning
    /// the pre-withdrawal mail record when unclaimed attachments existed.
    async fn withdraw_mail_attachments(
        &self,
        character_id: u64,
        mail_id: u64,
    ) -> anyhow::Result<Option<MailRecord>>;

    /// Deletes requested mails that have no unclaimed attachments; returns `(removed, failed)`.
    async fn delete_mails(&self, character_id: u64, mail_ids: &[u64])
        -> anyhow::Result<(Vec<u64>, Vec<u64>)>;

    /// Removes expired mails (`expires_at_unix > 0 && <= now_unix`) and returns their ids.
    async fn purge_expired_mails(&self, character_id: u64, now_unix: u32) -> anyhow::Result<Vec<u64>>;
}

#[async_trait::async_trait]
pub trait GuildRepository: Send + Sync {
    async fn load_guilds(&self) -> anyhow::Result<Vec<odmo_types::GuildSnapshot>>;
    async fn save_guild(&self, guild: &odmo_types::GuildSnapshot) -> anyhow::Result<()>;
    async fn delete_guild(&self, guild_id: u32, member_ids: &[u64]) -> anyhow::Result<()>;
}

#[allow(clippy::too_many_arguments)]
#[async_trait::async_trait]
pub trait Feature14Repository: Send + Sync {
    async fn upsert_damage_skin(
        &self,
        character_id: u64,
        skin_type: i16,
        skin_id: i32,
        equipped_slot: Option<i16>,
    ) -> anyhow::Result<()>;
    async fn claim_recompense(&self, character_id: u64, reward_id: i32) -> anyhow::Result<bool>;
    async fn list_presets(&self, character_id: u64) -> anyhow::Result<Vec<(i16, bool, String, i32)>>;
    async fn upsert_circuit_module(
        &self,
        character_id: u64,
        module_index: i32,
        flag: i16,
        item_record: &[u8],
        equipped_slot: Option<i16>,
    ) -> anyhow::Result<()>;
    async fn upsert_explore_slot(
        &self,
        character_id: u64,
        slot_key: i32,
        unlocked: bool,
        digimon_type: i32,
        flag: i16,
        started_at_unix: i64,
        duration_secs: i32,
    ) -> anyhow::Result<()>;
    async fn upsert_breakthrough(
        &self,
        character_id: u64,
        partner_slot: i16,
        level: i32,
        exp: i32,
    ) -> anyhow::Result<()>;
    async fn increment_make_limit(
        &self,
        character_id: u64,
        limit_key: i32,
        reset_key: &str,
    ) -> anyhow::Result<i32>;
}

pub trait GameRepository:
    CharacterRepository
    + CharacterAccountRepository
    + MapMobRepository
    + MapDropRepository
    + PortalRepository
    + NpcShopRepository
    + DigiSummonRepository
    + ExtraEvolutionRepository
    + ItemAssetRepository
    + EvolutionAssetRepository
    + DigimonAssetRepository
    + DigiCombineRepository
    + UnionCombineRepository
    + RandomBoxRepository
    + MailRepository
    + GuildRepository
    + Feature14Repository
{
}

impl<T> GameRepository for T where
    T: CharacterRepository
        + CharacterAccountRepository
        + MapMobRepository
        + MapDropRepository
        + PortalRepository
        + NpcShopRepository
        + DigiSummonRepository
        + ExtraEvolutionRepository
        + ItemAssetRepository
        + EvolutionAssetRepository
        + DigimonAssetRepository
        + DigiCombineRepository
        + UnionCombineRepository
        + RandomBoxRepository
        + MailRepository
        + GuildRepository
        + Feature14Repository
{
}

#[derive(Debug, Clone)]
struct PartyRecruitListing {
    id: u32,
    leader_id: u64,
    purpose: u32,
    min_level: u32,
    title: String,
    flag: u8,
    note: String,
    members: Vec<(u64, odmo_protocol::PartyRecruitMember)>,
    applicants: Vec<(u64, odmo_protocol::PartyRecruitMember, String)>,
}

impl PartyRecruitListing {
    fn to_body(&self) -> odmo_protocol::PartyRecruitBody {
        odmo_protocol::PartyRecruitBody {
            wide_value: u64::from(self.id),
            first_value: self.purpose,
            second_value: self.min_level,
            message: self.note.clone(),
            flag: self.flag,
            members: self
                .members
                .iter()
                .map(|(_, member)| member.clone())
                .collect(),
        }
    }

    fn to_view(&self) -> odmo_protocol::PartyRecruitView {
        let leader = self.members.first().map(|(_, m)| m);
        odmo_protocol::PartyRecruitView {
            first_value: self.id,
            second_value: self.purpose,
            tamer: leader.map(|m| m.tamer).unwrap_or(0),
            digimon: leader.map(|m| m.digimon).unwrap_or(0),
            name: self.title.clone(),
            flag: self.flag,
            note: self.note.clone(),
            tail: self.members.len() as u32,
        }
    }
}

#[derive(Debug, Default)]
struct PartyRecruitRegistry {
    next_id: u32,
    listings: std::collections::BTreeMap<u32, PartyRecruitListing>,
}

impl PartyRecruitRegistry {
    fn allocate_id(&mut self) -> u32 {
        self.next_id = self.next_id.saturating_add(1).max(1);
        self.next_id
    }

    fn listing_id_for_member(&self, character_id: u64) -> Option<u32> {
        self.listings
            .iter()
            .find(|(_, listing)| listing.members.iter().any(|(uid, _)| *uid == character_id))
            .map(|(id, _)| *id)
    }

    fn listing_id_for_leader(&self, character_id: u64) -> Option<u32> {
        self.listings
            .iter()
            .find(|(_, listing)| listing.leader_id == character_id)
            .map(|(id, _)| *id)
    }
}

type PendingSummonMap = HashMap<u64, (i16, i32, i32)>;
type DailyCheckClaimMap = HashMap<(u64, i32), Vec<u8>>;
type SkillCooldownMap = HashMap<(u64, i32), i32>;

#[derive(Clone)]
pub struct GameApplication {
    portal_bridge: PortalBridge,
    repository: Arc<dyn GameRepository>,
    map_departure: Arc<dyn crate::map_departure::MapDeparture>,
    broadcast: Option<Arc<dyn crate::BroadcastSink>>,
    party_runtime: Arc<RwLock<PartyRuntimeState>>,
    party_recruit_runtime: Arc<RwLock<PartyRecruitRegistry>>,
    guild_runtime: Arc<RwLock<GuildRuntimeState>>,
    trade_runtime: Arc<RwLock<TradeRuntimeState>>,
    pending_summons: Arc<RwLock<PendingSummonMap>>,
    pending_macro_answers: Arc<RwLock<HashMap<u64, String>>>,
    daily_check_claims: Arc<RwLock<DailyCheckClaimMap>>,
    event_queue_members: Arc<RwLock<HashMap<i32, Vec<u64>>>>,
    skill_cooldowns: Arc<RwLock<SkillCooldownMap>>,
    game_server_address: String,
    game_server_port: i32,
}

impl GameApplication {
    pub async fn new(config: GameServiceConfig, repository: Arc<dyn GameRepository>) -> Self {
        let portal_bridge = PortalBridge::from_json(config.portal_state_dir)
            .expect("portal bridge should initialize");
        let mut guild_runtime = GuildRuntimeState::default();
        match repository.load_guilds().await {
            Ok(guilds) => {
                for guild in guilds {
                    guild_runtime.insert_snapshot(guild);
                }
            }
            Err(error) => {
                tracing::error!("failed to preload guilds from repository: {error:#}");
            }
        }
        Self::from_parts(
            crate::map_departure::GamePersistence::sequential(repository, portal_bridge),
            guild_runtime,
        )
    }

    pub async fn try_new(
        _config: GameServiceConfig,
        repository: Arc<dyn GameRepository>,
        portal_bridge: PortalBridge,
    ) -> anyhow::Result<Self> {
        Self::try_from_persistence(crate::map_departure::GamePersistence::sequential(
            repository,
            portal_bridge,
        ))
        .await
    }

    pub async fn try_from_persistence(
        persistence: crate::map_departure::GamePersistence,
    ) -> anyhow::Result<Self> {
        let mut guild_runtime = GuildRuntimeState::default();
        for guild in persistence.repository().load_guilds().await? {
            guild_runtime.insert_snapshot(guild);
        }
        Ok(Self::from_parts(persistence, guild_runtime))
    }

    fn from_parts(
        persistence: crate::map_departure::GamePersistence,
        guild_runtime: GuildRuntimeState,
    ) -> Self {
        let (repository, portal_bridge, map_departure) = persistence.into_parts();
        Self {
            portal_bridge,
            repository,
            map_departure,
            broadcast: None,
            party_runtime: Arc::new(RwLock::new(PartyRuntimeState::default())),
            party_recruit_runtime: Arc::new(RwLock::new(PartyRecruitRegistry::default())),
            guild_runtime: Arc::new(RwLock::new(guild_runtime)),
            trade_runtime: Arc::new(RwLock::new(TradeRuntimeState::default())),
            pending_summons: Arc::new(RwLock::new(HashMap::new())),
            pending_macro_answers: Arc::new(RwLock::new(HashMap::new())),
            daily_check_claims: Arc::new(RwLock::new(HashMap::new())),
            event_queue_members: Arc::new(RwLock::new(HashMap::new())),
            skill_cooldowns: Arc::new(RwLock::new(HashMap::new())),
            game_server_address: "127.0.0.1".to_string(),
            game_server_port: 7003,
        }
    }

    /// Replaces departure cleanup too, using the supplied store sequentially.
    pub fn with_portal_bridge(mut self, portal_bridge: PortalBridge) -> Self {
        self.map_departure = crate::map_departure::sequential_departure(
            self.repository.clone(),
            portal_bridge.clone(),
        );
        self.portal_bridge = portal_bridge;
        self
    }

    pub fn with_broadcast(mut self, broadcast: Arc<dyn crate::BroadcastSink>) -> Self {
        self.broadcast = Some(broadcast);
        self
    }

    pub fn with_game_server(mut self, address: String, port: i32) -> Self {
        self.game_server_address = address;
        self.game_server_port = port;
        self
    }

    /// Broadcast world-boss defeat (`1061`) and global announcement (`16006`) to connected players.
    pub fn broadcast_world_boss_defeat(
        &self,
        map_id: u32,
        monster_id: u32,
        killer_character_id: u64,
    ) {
        let Some(broadcast) = &self.broadcast else {
            return;
        };
        let die_frame = crate::cycle15_notices::encode_boss_die(map_id, monster_id);
        let global_frame = crate::cycle15_notices::encode_global_announcement(
            odmo_protocol::game::GameTwoAllMsgBody::RandomMonsterEnd {
                monster_id,
                map_id,
            },
        );
        let _ = broadcast.send_to_all_except(killer_character_id, &die_frame);
        let _ = broadcast.send_to_all_except(killer_character_id, &global_frame);
    }

    /// Broadcast a combat heal-up notice (`1023`) to visible sessions on the same map/channel.
    pub fn broadcast_combat_heal_up(
        &self,
        map_id: i16,
        channel: u8,
        exclude_character_id: u64,
        handler_id: u32,
        hp_delta: u32,
        ds_delta: u32,
    ) {
        let Some(broadcast) = &self.broadcast else {
            return;
        };
        let frame = crate::cycle15_notices::encode_heal_up(handler_id, hp_delta, ds_delta, 0);
        let _ = broadcast.send_to_visible(map_id, channel, exclude_character_id, &frame);
    }

    /// Build a target-already-dead combat notice (`1052`).
    pub fn encode_target_already_dead_notice(&self) -> Vec<u8> {
        crate::cycle15_notices::encode_died_already(0)
    }

    /// Build an insufficient-range diagnostic notice (`3002`).
    pub fn encode_insufficient_range_notice(
        &self,
        attacker_handler: u32,
        target_handler: u32,
    ) -> Vec<u8> {
        crate::cycle15_notices::encode_insufficient_range(attacker_handler, target_handler)
    }

    /// Build a world-entry welcome message batch (`1047`).
    pub fn encode_welcome_messages(&self, messages: Vec<String>) -> Vec<u8> {
        crate::cycle15_notices::encode_game_start_messages(messages)
    }

    pub async fn handle_request(
        &self,
        session: &mut GameSession,
        request: GameRequest,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let mut responses = self
            .drain_social_notifications(session)
            .await
            .map_err(|error| GameFlowError::PortalBridge(error.to_string()))?;
        responses.extend(
            self.reconcile_map_visibility(session)
                .await
                .map_err(|error| GameFlowError::PortalBridge(error.to_string()))?,
        );
        responses.extend(
            self.reconcile_mob_visibility(session).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?,
        );
        responses.extend(
            self.reconcile_drop_visibility(session).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?,
        );

        if session.character_id.is_none()
            && !matches!(
                request,
                GameRequest::Connection { .. }
                    | GameRequest::KeepConnection
                    | GameRequest::InitialInformation { .. }
            )
        {
            return Err(GameFlowError::Unauthenticated);
        }

        let request_responses = match request {
            GameRequest::Connection { .. } => Ok(vec![
                GameConnectionPacket {
                    handshake: session.handshake_seed ^ HANDSHAKE_DEGREE,
                }
                .encode(),
            ]),
            GameRequest::KeepConnection => Ok(Vec::new()),
            GameRequest::InitialInformation {
                account_id,
                access_code,
            } => {
                let ticket = self
                    .portal_bridge
                    .consume_game_session_ticket(account_id)
                    .await
                    .map_err(|error| GameFlowError::PortalBridge(error.to_string()))?
                    .ok_or(GameFlowError::MissingSessionTicket(account_id))?;
                // The ticket stays valid for reconnects (map swaps, summons), so it only
                // admits the client holding the access code it was issued for.
                if !crate::portal::access_code_matches(&ticket.token, access_code) {
                    tracing::warn!(
                        "refused game entry for account {account_id}: access code does not match"
                    );
                    return Err(GameFlowError::MissingSessionTicket(account_id));
                }

                let character = self
                    .repository
                    .character_by_id(ticket.character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(ticket.character_id))?;
                if character.account_id != account_id {
                    tracing::warn!(
                        "refused game entry for account {account_id}: character {} belongs to account {}",
                        character.id,
                        character.account_id
                    );
                    return Err(GameFlowError::MissingSessionTicket(account_id));
                }

                session.account_id = Some(account_id);
                session.character_id = Some(character.id);

                tracing::info!(
                    tamer = %character.name,
                    map_id = character.map_id,
                    x = character.x,
                    y = character.y,
                    partner_x = character.partner_x,
                    partner_y = character.partner_y,
                    "Sending GameInitialInfoPacket (1003)"
                );
                let mut responses = vec![GameInitialInfoPacket { character }.encode()];
                responses.push(self.build_union_init_data(session).await?);
                Ok(responses)
            }
            GameRequest::ComplementarInformation => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;
                let mut responses = vec![
                    SealsPacket {
                        seal_list: character.seal_list.clone(),
                    }
                    .encode(),
                    LoadInventoryPacket {
                        inventory: character.inventory.clone(),
                        inventory_type: InventoryType::Inventory,
                    }
                    .encode(),
                    LoadInventoryPacket {
                        inventory: character.warehouse.clone(),
                        inventory_type: InventoryType::Warehouse,
                    }
                    .encode(),
                    LoadInventoryPacket {
                        inventory: character.extra_inventory.clone(),
                        inventory_type: InventoryType::ExtraInventory,
                    }
                    .encode(),
                    ServerExperiencePacket {
                        experience: character.server_experience,
                    }
                    .encode(),
                    UserSettingDataPacket {
                        entries: character.user_settings.clone(),
                    }
                    .encode(),
                    CashShopCoinsPacket {
                        premium: character.premium,
                        silk: character.silk,
                    }
                    .encode(),
                    TimeRewardPacket {
                        reward: character.daily_reward.clone(),
                    }
                    .encode(),
                    TamerRelationsPacket {
                        friends: character.friends.clone(),
                        foes: character.foes.clone(),
                    }
                    .encode(),
                    AvailableChannelsPacket {
                        channels: character.available_channels.clone(),
                    }
                    .encode(),
                    TamerAttendancePacket {
                        attendance: character.attendance.clone(),
                    }
                    .encode(),
                    UpdateStatusPacket {
                        character: character.clone(),
                    }
                    .encode(),
                    UpdateMovementSpeedPacket {
                        character: character.clone(),
                    }
                    .encode(),
                ];

                if let Some(account_warehouse) = &character.account_warehouse {
                    responses.push(
                        LoadInventoryPacket {
                            inventory: account_warehouse.clone(),
                            inventory_type: InventoryType::AccountWarehouse,
                        }
                        .encode(),
                    );
                }

                // Send active skill cooldowns for the character's partner digimon.
                let now_unix = current_unix_timestamp() as i32;
                responses.push(
                    SkillUpdateCooldownPacket {
                        handler: character.partner_handler as i32,
                        current_type: character.partner_model,
                        cooldowns: self.active_skill_cooldowns(character_id, now_unix),
                    }
                    .encode(),
                );

                if character.xai.as_ref().is_some_and(|xai| xai.item_id > 0) {
                    responses.push(
                        XaiInfoPacket {
                            xai: character.xai.clone(),
                        }
                        .encode(),
                    );
                    responses.push(
                        TamerXaiResourcesPacket {
                            current_xgauge: character.current_xgauge,
                            current_xcrystals: character.current_xcrystals,
                        }
                        .encode(),
                    );
                }

                if let Some(guild) = &character.guild {
                    let guild = self.sync_and_snapshot_guild(guild).await;
                    responses.push(
                        GuildInformationPacket {
                            guild: guild.clone(),
                        }
                        .encode(),
                    );
                    responses.push(
                        GuildHistoricPacket {
                            entries: guild.historic.clone(),
                        }
                        .encode(),
                    );

                    if (1..=100).contains(&guild.rank_position) {
                        responses.push(
                            GuildRankPacket {
                                position: guild.rank_position,
                            }
                            .encode(),
                        );
                    }
                }

                let now_unix = current_unix_timestamp() as u32;
                let expired_ids = self
                    .repository
                    .purge_expired_mails(character_id, now_unix).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                for mail_id in expired_ids {
                    responses.push(
                        RawNoticePacket {
                            opcode: game_opcode::NOTICE_16055,
                            body: RawNoticeBody::DoubleWord(mail_id),
                        }
                        .encode(),
                    );
                }
                let mails = self
                    .repository
                    .list_mails_by_character(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                let unread_rows: Vec<MailInfoRow> = mails
                    .iter()
                    .filter(|mail| !mail.is_read)
                    .map(mail_record_to_info_row)
                    .collect();
                if !unread_rows.is_empty() {
                    responses.push(MailRecvPacket { rows: unread_rows }.encode());
                }

                if !session.announced_friend_connect {
                    self.announce_friend_connect(&character)
                        .await
                        .map_err(|error| GameFlowError::PortalBridge(error.to_string()))?;
                    session.announced_friend_connect = true;
                }

                self.repository
                    .update_character_map_region(character_id, character.map_id, true).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?;

                self.repository
                    .update_character_state(character_id, 1).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?;

                if let Some(account_id) = session.account_id {
                    self.repository
                        .update_welcome_flag(account_id, false).await
                        .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                }

                responses.extend(
                    self.register_map_presence(session, &character)
                        .await
                        .map_err(|error| GameFlowError::PortalBridge(error.to_string()))?,
                );
                responses.extend(
                    self.reconcile_mob_visibility(session).await
                        .map_err(|error| GameFlowError::Storage(error.to_string()))?,
                );
                responses.extend(
                    self.reconcile_drop_visibility(session).await
                        .map_err(|error| GameFlowError::Storage(error.to_string()))?,
                );

                Ok(responses)
            }
            GameRequest::ConsumeItem {
                target_handler,
                slot,
            } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let mut character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;

                let inventory_slot = slot as usize;
                if inventory_slot >= character.inventory.items.len() {
                    return Ok(vec![
                        ItemConsumeFailPacket {
                            slot,
                            item_id: 0,
                            result: 1,
                        }
                        .encode(),
                    ]);
                }

                let item = &character.inventory.items[inventory_slot];
                if item.item_id <= 0 || item.amount <= 0 {
                    return Ok(vec![
                        ItemConsumeFailPacket {
                            slot,
                            item_id: 0,
                            result: 1,
                        }
                        .encode(),
                    ]);
                }

                let resolved_handler = if target_handler != 0 {
                    target_handler
                } else {
                    ((2u32 << 16) | ((character.general_handler as u32) & 0xFFFF)) as i32
                };

                let new_amount = item.amount - 1;
                if new_amount <= 0 {
                    // Remove item completely
                    character.inventory.items[inventory_slot] = ItemRecord::default();
                } else {
                    // Reduce amount
                    let mut updated = item.clone();
                    updated.amount = new_amount;
                    updated.sync_record();
                    character.inventory.items[inventory_slot] = updated;
                }

                self.repository
                    .update_inventory(character_id, character.inventory).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?;

                // Re-read character for the response
                let updated_character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;

                let mut responses = Vec::new();
                responses.push(
                    ItemConsumeSuccessPacket {
                        target_handler: resolved_handler,
                        slot,
                    }
                    .encode(),
                );
                responses.push(
                    LoadInventoryPacket {
                        inventory: updated_character.inventory.clone(),
                        inventory_type: InventoryType::Inventory,
                    }
                    .encode(),
                );

                // If item was a consumable that affects HP/DS (type check would need asset data),
                // send UpdateStatusPacket
                self.broadcast_party_member_info(&updated_character).await;
                responses.push(
                    UpdateStatusPacket {
                        character: updated_character,
                    }
                    .encode(),
                );

                Ok(responses)
            }
            GameRequest::MoveItem {
                origin_slot,
                destination_slot,
            } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let mut character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;

                tracing::info!(
                    character_id,
                    character_name = %character.name,
                    origin_slot,
                    destination_slot,
                    "processed item move request (Opcode 3904 / MoveItem)"
                );

                ensure_container_capacity(&mut character.inventory, INVENTORY_MAX_SLOTS);
                ensure_container_capacity(&mut character.warehouse, WAREHOUSE_MAX_SLOTS);
                if let Some(aw) = character.account_warehouse.as_mut() {
                    ensure_container_capacity(aw, ACCOUNT_WAREHOUSE_MAX_SLOTS);
                }
                if character.equipment.len() < TAMER_EQUIPMENT_SLOTS * ITEM_RECORD_LEN {
                    character
                        .equipment
                        .resize(TAMER_EQUIPMENT_SLOTS * ITEM_RECORD_LEN, 0);
                }

                const TAB_INVENTORY: u16 = 0;
                const TAB_EQUIPMENT: u16 = 1000;
                const TAB_TSKILL: u16 = 3000;
                const TAB_CHIPSET: u16 = 4000;
                const TAB_DIGIVICE: u16 = 5000;
                const TAB_WAREHOUSE: u16 = 2000;
                const TAB_SHARESTASH: u16 = 9000;
                fn tab_class(sid: u16) -> u16 {
                    sid / 1000 * 1000
                }
                fn tab_index(sid: u16) -> usize {
                    (sid % 1000) as usize
                }

                if origin_slot == destination_slot {
                    return Ok(Vec::new());
                }

                let src_tab = tab_class(origin_slot);
                let dst_tab = tab_class(destination_slot);
                let src_idx = tab_index(origin_slot);
                let dst_idx = tab_index(destination_slot);
                let item_assets = if matches!(
                    src_tab,
                    TAB_EQUIPMENT | TAB_DIGIVICE | TAB_CHIPSET | TAB_TSKILL
                ) || matches!(
                    dst_tab,
                    TAB_EQUIPMENT | TAB_DIGIVICE | TAB_CHIPSET | TAB_TSKILL
                ) {
                    Some(
                        self.repository
                            .item_assets().await
                            .map_err(|error| GameFlowError::Storage(error.to_string()))?,
                    )
                } else {
                    None
                };

                const CHIPSET_ITEM_TYPE: i32 = 52;
                const DIGIVICE_ITEM_TYPE: i32 = 53;

                // Validate equipment moves
                if dst_tab == TAB_EQUIPMENT {
                    let inv_len = character.inventory.items.len().min(INVENTORY_MAX_SLOTS);
                    let valid = src_tab == TAB_INVENTORY
                        && dst_idx < TAMER_EQUIPMENT_SLOTS
                        && src_idx < inv_len
                        && can_equip_tamer_item(
                            character.level,
                            dst_idx,
                            &character.inventory.items[src_idx],
                            item_assets.as_deref().unwrap_or(&[]),
                        );
                    if !valid {
                        return Ok(vec![
                            ItemMoveFailPacket {
                                origin_slot,
                                destination_slot,
                            }
                            .encode(),
                        ]);
                    }
                }

                // Helper: swap/merge items between two mutable inventory slices
                fn transfer_between(
                    src_items: &mut [ItemRecord],
                    src_idx: usize,
                    dst_items: &mut [ItemRecord],
                    dst_idx: usize,
                    reject_bound: bool,
                ) -> bool {
                    if src_idx >= src_items.len() || dst_idx >= dst_items.len() {
                        return false;
                    }
                    let origin_item = src_items[src_idx].clone();
                    let dest_item = dst_items[dst_idx].clone();
                    if origin_item.item_id <= 0 && dest_item.item_id <= 0 {
                        return false;
                    }
                    if reject_bound && (is_item_bound(&origin_item) || is_item_bound(&dest_item)) {
                        return false;
                    }

                    if dest_item.item_id > 0
                        && origin_item.item_id > 0
                        && dest_item.item_id == origin_item.item_id
                    {
                        let mut merged = dest_item;
                        merged.amount = merged.amount.saturating_add(origin_item.amount);
                        merged.sync_record();
                        dst_items[dst_idx] = merged;
                        src_items[src_idx] = ItemRecord::default();
                    } else {
                        src_items[src_idx] = dest_item;
                        dst_items[dst_idx] = origin_item;
                    }
                    true
                }

                // Same-tab move: swap via indices without double borrow
                fn swap_within(items: &mut [ItemRecord], a: usize, b: usize) {
                    if a >= items.len() || b >= items.len() {
                        return;
                    }
                    let origin = items[a].clone();
                    let dest = items[b].clone();
                    if dest.item_id > 0 && origin.item_id > 0 && dest.item_id == origin.item_id {
                        let mut merged = dest;
                        merged.amount = merged.amount.saturating_add(origin.amount);
                        merged.sync_record();
                        items[b] = merged;
                        items[a] = ItemRecord::default();
                    } else {
                        items[a] = dest;
                        items[b] = origin;
                    }
                }

                fn inventory_item_to_digivice_item(
                    item: &ItemRecord,
                ) -> odmo_types::DigiviceItemSnapshot {
                    let mut record = item.record.clone();
                    record.truncate(60);
                    record.resize(60, 0);
                    let mut snapshot = odmo_types::DigiviceItemSnapshot {
                        item_id: item.item_id,
                        amount: item.amount,
                        record,
                    };
                    snapshot.sync_record();
                    snapshot
                }

                fn digivice_item_to_inventory_item(
                    item: &odmo_types::DigiviceItemSnapshot,
                ) -> ItemRecord {
                    let mut record = item.record.clone();
                    record.resize(69, 0);
                    let mut snapshot = ItemRecord {
                        item_id: item.item_id,
                        amount: item.amount,
                        record,
                    };
                    snapshot.sync_record();
                    snapshot
                }

                fn swap_inventory_with_digivice_slot(
                    inventory: &mut odmo_types::InventorySnapshot,
                    inventory_idx: usize,
                    slot: &mut odmo_types::DigiviceItemSnapshot,
                ) -> bool {
                    if inventory_idx >= inventory.items.len() {
                        return false;
                    }

                    let inventory_item = inventory.items[inventory_idx].clone();
                    if inventory_item.item_id <= 0 && slot.item_id <= 0 {
                        return false;
                    }

                    let previous_slot_item = digivice_item_to_inventory_item(slot);
                    if inventory_item.item_id > 0 {
                        *slot = inventory_item_to_digivice_item(&inventory_item);
                    } else {
                        *slot = odmo_types::DigiviceItemSnapshot::default();
                    }

                    if previous_slot_item.item_id > 0 {
                        inventory.items[inventory_idx] = previous_slot_item;
                    } else {
                        inventory.items[inventory_idx] = ItemRecord::default();
                    }
                    true
                }

                fn count_enabled_digivice_slots(
                    slots: &[odmo_types::DigiviceItemSnapshot],
                    start_idx: usize,
                ) -> usize {
                    slots[start_idx..]
                        .iter()
                        .filter(|slot| slot.item_id > 0 && slot.amount > 0)
                        .count()
                }

                fn digivice_capacity_from_item(
                    assets: &[odmo_types::ItemAsset],
                    item_id: i32,
                ) -> Option<(usize, usize)> {
                    if item_id <= 0 {
                        return Some((0, 0));
                    }
                    let asset = assets.iter().find(|asset| asset.item_id == item_id)?;
                    if asset.item_type != DIGIVICE_ITEM_TYPE {
                        return None;
                    }
                    Some((
                        usize::from(asset.digivice_chipset_slots),
                        usize::from(asset.digivice_skill_slots),
                    ))
                }

                if matches!(src_tab, TAB_DIGIVICE) || matches!(dst_tab, TAB_DIGIVICE) {
                    let assets = item_assets.as_deref().unwrap_or(&[]);
                    let replacement_item_id = match (src_tab, dst_tab) {
                        (TAB_INVENTORY, TAB_DIGIVICE) => character
                            .inventory
                            .items
                            .get(src_idx)
                            .map(|item| item.item_id)
                            .unwrap_or_default(),
                        (TAB_DIGIVICE, TAB_INVENTORY) => character
                            .inventory
                            .items
                            .get(dst_idx)
                            .map(|item| item.item_id)
                            .unwrap_or_default(),
                        _ => 0,
                    };

                    let Some((chipset_capacity, skill_capacity)) =
                        digivice_capacity_from_item(assets, replacement_item_id)
                    else {
                        return Ok(vec![
                            ItemMoveFailPacket {
                                origin_slot,
                                destination_slot,
                            }
                            .encode(),
                        ]);
                    };

                    if count_enabled_digivice_slots(
                        &character.digivice.chipsets,
                        chipset_capacity.min(character.digivice.chipsets.len()),
                    ) > 0
                        || count_enabled_digivice_slots(
                            &character.digivice.tamer_skills,
                            skill_capacity.min(character.digivice.tamer_skills.len()),
                        ) > 0
                    {
                        return Ok(vec![
                            ItemMoveFailPacket {
                                origin_slot,
                                destination_slot,
                            }
                            .encode(),
                        ]);
                    }
                }

                let current_digivice_capacity = if matches!(src_tab, TAB_CHIPSET | TAB_TSKILL)
                    || matches!(dst_tab, TAB_CHIPSET | TAB_TSKILL)
                {
                    digivice_capacity_from_item(
                        item_assets.as_deref().unwrap_or(&[]),
                        character.digivice.equipped_item.item_id,
                    )
                    .unwrap_or((0, 0))
                } else {
                    (0, 0)
                };

                if matches!(src_tab, TAB_CHIPSET) || matches!(dst_tab, TAB_CHIPSET) {
                    if src_idx >= current_digivice_capacity.0
                        || dst_idx >= current_digivice_capacity.0
                    {
                        return Ok(vec![
                            ItemMoveFailPacket {
                                origin_slot,
                                destination_slot,
                            }
                            .encode(),
                        ]);
                    }
                    if src_tab == TAB_INVENTORY {
                        let item_id = character
                            .inventory
                            .items
                            .get(src_idx)
                            .map(|item| item.item_id)
                            .unwrap_or_default();
                        let is_chipset = item_assets
                            .as_deref()
                            .unwrap_or(&[])
                            .iter()
                            .find(|asset| asset.item_id == item_id)
                            .map(|asset| asset.item_type == CHIPSET_ITEM_TYPE)
                            .unwrap_or(false);
                        if !is_chipset {
                            return Ok(vec![
                                ItemMoveFailPacket {
                                    origin_slot,
                                    destination_slot,
                                }
                                .encode(),
                            ]);
                        }
                    }
                }

                if (matches!(src_tab, TAB_TSKILL) || matches!(dst_tab, TAB_TSKILL))
                    && (src_idx >= current_digivice_capacity.1
                        || dst_idx >= current_digivice_capacity.1)
                {
                    return Ok(vec![
                        ItemMoveFailPacket {
                            origin_slot,
                            destination_slot,
                        }
                        .encode(),
                    ]);
                }

                let mut equip_updates: Vec<(usize, Option<ItemRecord>)> = Vec::new();
                let mut limited_updates: Vec<u16> = Vec::new();
                let inv_len = character.inventory.items.len().min(INVENTORY_MAX_SLOTS);
                let wh_len = character.warehouse.items.len().min(WAREHOUSE_MAX_SLOTS);

                let success = match (src_tab, dst_tab) {
                    (TAB_INVENTORY, TAB_INVENTORY) => {
                        if src_idx < inv_len && dst_idx < inv_len {
                            swap_within(&mut character.inventory.items[..inv_len], src_idx, dst_idx);
                            true
                        } else {
                            false
                        }
                    }
                    (TAB_INVENTORY, TAB_EQUIPMENT) => {
                        if src_idx < inv_len && dst_idx < TAMER_EQUIPMENT_SLOTS {
                            let mut equipped = character.inventory.items[src_idx].clone();
                            if equipped.item_id > 0 {
                                let previous = read_equipment_slot(&character.equipment, dst_idx);
                                set_item_bound(&mut equipped);
                                write_equipment_slot(&mut character.equipment, dst_idx, &equipped);
                                character.inventory.items[src_idx] = previous;
                                equip_updates.push((dst_idx, Some(equipped)));
                                true
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    }
                    (TAB_EQUIPMENT, TAB_INVENTORY) => {
                        if src_idx < TAMER_EQUIPMENT_SLOTS && dst_idx < inv_len {
                            let equipped = read_equipment_slot(&character.equipment, src_idx);
                            if equipped.item_id > 0 {
                                let dest_item = character.inventory.items[dst_idx].clone();
                                if dest_item.item_id <= 0 {
                                    character.inventory.items[dst_idx] = equipped;
                                    write_equipment_slot(
                                        &mut character.equipment,
                                        src_idx,
                                        &ItemRecord::default(),
                                    );
                                    equip_updates.push((src_idx, None));
                                    true
                                } else if can_equip_tamer_item(
                                    character.level,
                                    src_idx,
                                    &dest_item,
                                    item_assets.as_deref().unwrap_or(&[]),
                                ) {
                                    let mut replacement = dest_item;
                                    set_item_bound(&mut replacement);
                                    write_equipment_slot(
                                        &mut character.equipment,
                                        src_idx,
                                        &replacement,
                                    );
                                    character.inventory.items[dst_idx] = equipped;
                                    equip_updates.push((src_idx, Some(replacement)));
                                    true
                                } else {
                                    false
                                }
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    }
                    (TAB_INVENTORY, TAB_DIGIVICE) | (TAB_DIGIVICE, TAB_INVENTORY) => {
                        let digivice_idx = if src_tab == TAB_DIGIVICE {
                            src_idx
                        } else {
                            dst_idx
                        };
                        let inventory_idx = if src_tab == TAB_INVENTORY {
                            src_idx
                        } else {
                            dst_idx
                        };
                        if digivice_idx == 0 && inventory_idx < inv_len {
                            let newly_bound = src_tab == TAB_INVENTORY
                                && set_item_bound(&mut character.inventory.items[inventory_idx]);
                            let moved = swap_inventory_with_digivice_slot(
                                &mut character.inventory,
                                inventory_idx,
                                &mut character.digivice.equipped_item,
                            );
                            if moved && newly_bound {
                                limited_updates.push(destination_slot);
                            }
                            moved
                        } else {
                            false
                        }
                    }
                    (TAB_INVENTORY, TAB_CHIPSET) => {
                        if src_idx < inv_len && dst_idx < character.digivice.chipsets.len() {
                            let newly_bound =
                                set_item_bound(&mut character.inventory.items[src_idx]);
                            let moved = swap_inventory_with_digivice_slot(
                                &mut character.inventory,
                                src_idx,
                                &mut character.digivice.chipsets[dst_idx],
                            );
                            if moved && newly_bound {
                                limited_updates.push(destination_slot);
                            }
                            moved
                        } else {
                            false
                        }
                    }
                    (TAB_CHIPSET, TAB_INVENTORY) => {
                        if dst_idx < inv_len && src_idx < character.digivice.chipsets.len() {
                            swap_inventory_with_digivice_slot(
                                &mut character.inventory,
                                dst_idx,
                                &mut character.digivice.chipsets[src_idx],
                            )
                        } else {
                            false
                        }
                    }
                    (TAB_CHIPSET, TAB_CHIPSET) => {
                        let len = character.digivice.chipsets.len();
                        if src_idx < len && dst_idx < len {
                            character.digivice.chipsets.swap(src_idx, dst_idx);
                            true
                        } else {
                            false
                        }
                    }
                    (TAB_INVENTORY, TAB_TSKILL) => {
                        if src_idx < inv_len && dst_idx < character.digivice.tamer_skills.len() {
                            let newly_bound =
                                set_item_bound(&mut character.inventory.items[src_idx]);
                            let moved = swap_inventory_with_digivice_slot(
                                &mut character.inventory,
                                src_idx,
                                &mut character.digivice.tamer_skills[dst_idx],
                            );
                            if moved && newly_bound {
                                limited_updates.push(destination_slot);
                            }
                            moved
                        } else {
                            false
                        }
                    }
                    (TAB_TSKILL, TAB_INVENTORY) => {
                        if dst_idx < inv_len && src_idx < character.digivice.tamer_skills.len() {
                            swap_inventory_with_digivice_slot(
                                &mut character.inventory,
                                dst_idx,
                                &mut character.digivice.tamer_skills[src_idx],
                            )
                        } else {
                            false
                        }
                    }
                    (TAB_TSKILL, TAB_TSKILL) => {
                        let len = character.digivice.tamer_skills.len();
                        if src_idx < len && dst_idx < len {
                            character.digivice.tamer_skills.swap(src_idx, dst_idx);
                            true
                        } else {
                            false
                        }
                    }
                    (TAB_WAREHOUSE, TAB_WAREHOUSE) => {
                        if src_idx < wh_len && dst_idx < wh_len {
                            swap_within(&mut character.warehouse.items[..wh_len], src_idx, dst_idx);
                            true
                        } else {
                            false
                        }
                    }
                    (TAB_INVENTORY, TAB_WAREHOUSE) => transfer_between(
                        &mut character.inventory.items[..inv_len],
                        src_idx,
                        &mut character.warehouse.items[..wh_len],
                        dst_idx,
                        false,
                    ),
                    (TAB_WAREHOUSE, TAB_INVENTORY) => transfer_between(
                        &mut character.warehouse.items[..wh_len],
                        src_idx,
                        &mut character.inventory.items[..inv_len],
                        dst_idx,
                        false,
                    ),
                    (TAB_SHARESTASH, TAB_SHARESTASH) => match character.account_warehouse.as_mut()
                    {
                        Some(aw) => {
                            let aw_len = aw.items.len().min(ACCOUNT_WAREHOUSE_MAX_SLOTS);
                            if src_idx < aw_len && dst_idx < aw_len {
                                swap_within(&mut aw.items[..aw_len], src_idx, dst_idx);
                                true
                            } else {
                                false
                            }
                        }
                        None => false,
                    },
                    (TAB_INVENTORY, TAB_SHARESTASH) => match character.account_warehouse.as_mut() {
                        Some(aw) => {
                            let aw_len = aw.items.len().min(ACCOUNT_WAREHOUSE_MAX_SLOTS);
                            transfer_between(
                                &mut character.inventory.items[..inv_len],
                                src_idx,
                                &mut aw.items[..aw_len],
                                dst_idx,
                                true,
                            )
                        }
                        None => false,
                    },
                    (TAB_SHARESTASH, TAB_INVENTORY) => match character.account_warehouse.as_mut() {
                        Some(aw) => {
                            let aw_len = aw.items.len().min(ACCOUNT_WAREHOUSE_MAX_SLOTS);
                            transfer_between(
                                &mut aw.items[..aw_len],
                                src_idx,
                                &mut character.inventory.items[..inv_len],
                                dst_idx,
                                true,
                            )
                        }
                        None => false,
                    },
                    (TAB_WAREHOUSE, TAB_SHARESTASH) => match character.account_warehouse.as_mut() {
                        Some(aw) => {
                            let aw_len = aw.items.len().min(ACCOUNT_WAREHOUSE_MAX_SLOTS);
                            transfer_between(
                                &mut character.warehouse.items[..wh_len],
                                src_idx,
                                &mut aw.items[..aw_len],
                                dst_idx,
                                true,
                            )
                        }
                        None => false,
                    },
                    (TAB_SHARESTASH, TAB_WAREHOUSE) => match character.account_warehouse.as_mut() {
                        Some(aw) => {
                            let aw_len = aw.items.len().min(ACCOUNT_WAREHOUSE_MAX_SLOTS);
                            transfer_between(
                                &mut aw.items[..aw_len],
                                src_idx,
                                &mut character.warehouse.items[..wh_len],
                                dst_idx,
                                true,
                            )
                        }
                        None => false,
                    },
                    _ => false,
                };

                if success {
                    // Persist all involved inventories unconditionally
                    self.repository
                        .update_inventory(character_id, character.inventory.clone()).await
                        .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                    self.repository
                        .update_equipment(character_id, character.equipment.clone()).await
                        .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                    if matches!(src_tab, TAB_DIGIVICE | TAB_CHIPSET | TAB_TSKILL)
                        || matches!(dst_tab, TAB_DIGIVICE | TAB_CHIPSET | TAB_TSKILL)
                    {
                        self.repository
                            .update_digivice(character_id, character.digivice.clone()).await
                            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                    }
                    self.repository
                        .update_warehouse(character_id, character.warehouse.clone()).await
                        .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                    if let Some(aw) = &character.account_warehouse {
                        self.repository
                            .update_account_warehouse(character_id, aw.clone()).await
                            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                    }

                    let mut responses = Vec::new();
                    responses.push(
                        ItemMoveSuccessPacket {
                            origin_slot,
                            destination_slot,
                        }
                        .encode(),
                    );
                    for (equip_slot, equip_item) in equip_updates {
                        let pkt = build_tamer_equip_packet(
                            &character,
                            equip_slot,
                            equip_item.as_ref(),
                        );
                        if let Some(broadcast) = &self.broadcast {
                            let _ = broadcast.send_to_visible(
                                character.map_id,
                                character.channel,
                                character.id,
                                &pkt,
                            );
                        }
                        responses.push(pkt);
                    }
                    for bound_slot in limited_updates {
                        responses.push(
                            ChangeLimitedAttributePacket {
                                attribute: bound_slot,
                                flag: 1,
                            }
                            .encode(),
                        );
                    }
                    for tab in [Some(src_tab), (dst_tab != src_tab).then_some(dst_tab)]
                        .into_iter()
                        .flatten()
                    {
                        let (inv, ty) = match tab {
                            TAB_INVENTORY => (&character.inventory, InventoryType::Inventory),
                            TAB_WAREHOUSE => (&character.warehouse, InventoryType::Warehouse),
                            TAB_SHARESTASH => (
                                character
                                    .account_warehouse
                                    .as_ref()
                                    .unwrap_or_else(|| unreachable!()),
                                InventoryType::AccountWarehouse,
                            ),
                            _ => continue,
                        };
                        responses.push(
                            LoadInventoryPacket {
                                inventory: inv.clone(),
                                inventory_type: ty,
                            }
                            .encode(),
                        );
                    }
                    Ok(responses)
                } else {
                    Ok(vec![
                        ItemMoveFailPacket {
                            origin_slot,
                            destination_slot,
                        }
                        .encode(),
                    ])
                }
            }
            GameRequest::SplitItem {
                origin_slot,
                destination_slot,
                amount,
            } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let mut character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;

                tracing::info!(
                    character_id,
                    character_name = %character.name,
                    origin_slot,
                    destination_slot,
                    amount,
                    "processed item split request (Opcode 3907 / SplitItem)"
                );

                ensure_container_capacity(&mut character.inventory, INVENTORY_MAX_SLOTS);
                ensure_container_capacity(&mut character.warehouse, WAREHOUSE_MAX_SLOTS);
                if let Some(aw) = character.account_warehouse.as_mut() {
                    ensure_container_capacity(aw, ACCOUNT_WAREHOUSE_MAX_SLOTS);
                }

                fn tab_class(sid: u16) -> u16 {
                    sid / 1000 * 1000
                }
                fn tab_index(sid: u16) -> usize {
                    (sid % 1000) as usize
                }

                if origin_slot == destination_slot || amount == 0 {
                    return Ok(Vec::new());
                }

                let src_tab = tab_class(origin_slot);
                let dst_tab = tab_class(destination_slot);
                let src_idx = tab_index(origin_slot);
                let dst_idx = tab_index(destination_slot);

                fn apply_split(
                    source: ItemRecord,
                    dest: ItemRecord,
                    amt: i32,
                    reject_bound: bool,
                ) -> Option<(ItemRecord, ItemRecord)> {
                    if amt <= 0 || source.item_id <= 0 || source.amount < amt {
                        return None;
                    }
                    if reject_bound && is_item_bound(&source) {
                        return None;
                    }
                    if dest.item_id > 0 && dest.item_id != source.item_id {
                        return None;
                    }
                    let new_dest = if dest.item_id > 0 {
                        let mut updated = dest;
                        updated.amount = updated.amount.checked_add(amt)?;
                        updated.sync_record();
                        updated
                    } else {
                        let mut new_item = source.clone();
                        new_item.amount = amt;
                        new_item.sync_record();
                        new_item
                    };
                    let remaining = source.amount - amt;
                    let new_src = if remaining <= 0 {
                        ItemRecord::default()
                    } else {
                        let mut updated = source;
                        updated.amount = remaining;
                        updated.sync_record();
                        updated
                    };
                    Some((new_src, new_dest))
                }

                fn split_within(items: &mut [ItemRecord], src: usize, dst: usize, amt: i32) -> bool {
                    if src == dst || src >= items.len() || dst >= items.len() {
                        return false;
                    }
                    let Some((new_src, new_dst)) =
                        apply_split(items[src].clone(), items[dst].clone(), amt, false)
                    else {
                        return false;
                    };
                    items[src] = new_src;
                    items[dst] = new_dst;
                    true
                }

                fn split_cross(
                    src_items: &mut [ItemRecord],
                    src_idx: usize,
                    dst_items: &mut [ItemRecord],
                    dst_idx: usize,
                    amt: i32,
                    reject_bound: bool,
                ) -> bool {
                    if src_idx >= src_items.len() || dst_idx >= dst_items.len() {
                        return false;
                    }
                    let Some((new_src, new_dst)) = apply_split(
                        src_items[src_idx].clone(),
                        dst_items[dst_idx].clone(),
                        amt,
                        reject_bound,
                    ) else {
                        return false;
                    };
                    src_items[src_idx] = new_src;
                    dst_items[dst_idx] = new_dst;
                    true
                }

                let inv_len = character.inventory.items.len().min(INVENTORY_MAX_SLOTS);
                let wh_len = character.warehouse.items.len().min(WAREHOUSE_MAX_SLOTS);
                let amt = amount as i32;

                let success = match (src_tab, dst_tab) {
                    (0, 0) => split_within(&mut character.inventory.items[..inv_len], src_idx, dst_idx, amt),
                    (2000, 2000) => {
                        split_within(&mut character.warehouse.items[..wh_len], src_idx, dst_idx, amt)
                    }
                    (9000, 9000) => match character.account_warehouse.as_mut() {
                        Some(aw) => {
                            let aw_len = aw.items.len().min(ACCOUNT_WAREHOUSE_MAX_SLOTS);
                            split_within(&mut aw.items[..aw_len], src_idx, dst_idx, amt)
                        }
                        None => false,
                    },
                    (0, 2000) => split_cross(
                        &mut character.inventory.items[..inv_len],
                        src_idx,
                        &mut character.warehouse.items[..wh_len],
                        dst_idx,
                        amt,
                        false,
                    ),
                    (2000, 0) => split_cross(
                        &mut character.warehouse.items[..wh_len],
                        src_idx,
                        &mut character.inventory.items[..inv_len],
                        dst_idx,
                        amt,
                        false,
                    ),
                    (0, 9000) => match character.account_warehouse.as_mut() {
                        Some(aw) => {
                            let aw_len = aw.items.len().min(ACCOUNT_WAREHOUSE_MAX_SLOTS);
                            split_cross(
                                &mut character.inventory.items[..inv_len],
                                src_idx,
                                &mut aw.items[..aw_len],
                                dst_idx,
                                amt,
                                true,
                            )
                        }
                        None => false,
                    },
                    (9000, 0) => match character.account_warehouse.as_mut() {
                        Some(aw) => {
                            let aw_len = aw.items.len().min(ACCOUNT_WAREHOUSE_MAX_SLOTS);
                            split_cross(
                                &mut aw.items[..aw_len],
                                src_idx,
                                &mut character.inventory.items[..inv_len],
                                dst_idx,
                                amt,
                                true,
                            )
                        }
                        None => false,
                    },
                    (2000, 9000) => match character.account_warehouse.as_mut() {
                        Some(aw) => {
                            let aw_len = aw.items.len().min(ACCOUNT_WAREHOUSE_MAX_SLOTS);
                            split_cross(
                                &mut character.warehouse.items[..wh_len],
                                src_idx,
                                &mut aw.items[..aw_len],
                                dst_idx,
                                amt,
                                true,
                            )
                        }
                        None => false,
                    },
                    (9000, 2000) => match character.account_warehouse.as_mut() {
                        Some(aw) => {
                            let aw_len = aw.items.len().min(ACCOUNT_WAREHOUSE_MAX_SLOTS);
                            split_cross(
                                &mut aw.items[..aw_len],
                                src_idx,
                                &mut character.warehouse.items[..wh_len],
                                dst_idx,
                                amt,
                                true,
                            )
                        }
                        None => false,
                    },
                    _ => false,
                };

                if !success {
                    return Ok(vec![
                        ItemMoveFailPacket {
                            origin_slot,
                            destination_slot,
                        }
                        .encode(),
                    ]);
                }

                // Persist all involved inventories
                self.repository
                    .update_inventory(character_id, character.inventory.clone()).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                self.repository
                    .update_warehouse(character_id, character.warehouse.clone()).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                if let Some(aw) = &character.account_warehouse {
                    self.repository
                        .update_account_warehouse(character_id, aw.clone()).await
                        .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                }

                let mut responses = Vec::new();
                responses.push(
                    SplitItemPacket {
                        origin_slot,
                        destination_slot,
                        amount,
                    }
                    .encode(),
                );
                for tab in [Some(src_tab), (dst_tab != src_tab).then_some(dst_tab)]
                    .into_iter()
                    .flatten()
                {
                    let (inv, ty) = match tab {
                        0 => (&character.inventory, InventoryType::Inventory),
                        2000 => (&character.warehouse, InventoryType::Warehouse),
                        9000 => (
                            character
                                .account_warehouse
                                .as_ref()
                                .unwrap_or_else(|| unreachable!()),
                            InventoryType::AccountWarehouse,
                        ),
                        _ => continue,
                    };
                    responses.push(
                        LoadInventoryPacket {
                            inventory: inv.clone(),
                            inventory_type: ty,
                        }
                        .encode(),
                    );
                }
                Ok(responses)
            }
            GameRequest::RemoveItem {
                slot,
                x: _,
                y: _,
                amount,
            } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let mut character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;

                ensure_container_capacity(&mut character.inventory, INVENTORY_MAX_SLOTS);

                let slot_idx = slot as usize;
                let inv_len = character.inventory.items.len().min(INVENTORY_MAX_SLOTS);
                if slot_idx >= inv_len || amount == 0 {
                    return Ok(vec![
                        LoadInventoryPacket {
                            inventory: character.inventory,
                            inventory_type: InventoryType::Inventory,
                        }
                        .encode(),
                    ]);
                }

                let item = &character.inventory.items[slot_idx];
                if item.item_id <= 0 || item.amount < amount as i32 {
                    return Ok(vec![
                        LoadInventoryPacket {
                            inventory: character.inventory,
                            inventory_type: InventoryType::Inventory,
                        }
                        .encode(),
                    ]);
                }

                let new_amount = item.amount - amount as i32;
                if new_amount <= 0 {
                    character.inventory.items[slot_idx] = ItemRecord::default();
                } else {
                    let mut updated = item.clone();
                    updated.amount = new_amount;
                    updated.sync_record();
                    character.inventory.items[slot_idx] = updated;
                }

                self.repository
                    .update_inventory(character_id, character.inventory.clone()).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?;

                // Item-drop is client-optimistic with no confirmation response; resync occurs only on mismatch.
                Ok(Vec::new())
            }
            GameRequest::NpcPurchase {
                vip: _,
                npc_id,
                marker: _,
                shop_slot,
                purchase_count,
                item_index,
            } => self.handle_npc_purchase(session, npc_id, shop_slot, purchase_count, item_index).await,
            GameRequest::NpcSell {
                vip: _,
                npc_id,
                marker: _,
                item_slot,
                sell_amount,
            } => self.handle_npc_sell(session, npc_id, item_slot, sell_amount).await,
            GameRequest::NpcMultiSell {
                vip: _,
                npc_id,
                items,
            } => self.handle_npc_multi_sell(session, npc_id, items).await,
            GameRequest::LoadNpcRepurchaseList { vip: _, npc_id } => {
                self.handle_load_npc_repurchase_list(session, npc_id).await
            }
            GameRequest::RepurchaseItem {
                vip: _,
                npc_id,
                index,
            } => self.handle_repurchase_item(session, npc_id, index).await,
            GameRequest::LootItem { drop_handler } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;

                let responses = match self
                    .repository
                    .collect_drop(
                        character_id,
                        character.map_id,
                        character.channel,
                        drop_handler,
                    ).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                {
                    DropCollectionResult::Missing => {
                        let low = drop_handler & 0xFFFF;
                        session
                            .viewed_drops
                            .retain(|_, d| (d.handler & 0xFFFF) != low);
                        vec![
                            PickItemFailPacket {
                                reason: PickItemFailReason::TooFarAway,
                            }
                            .encode(),
                            UnloadDropsPacket {
                                drop: odmo_types::DropSummary {
                                    handler: drop_handler,
                                    ..odmo_types::DropSummary::default()
                                },
                            }
                            .encode(),
                        ]
                    }
                    DropCollectionResult::NotTheOwner => vec![
                        PickItemFailPacket {
                            reason: PickItemFailReason::NotTheOwner,
                        }
                        .encode(),
                    ],
                    DropCollectionResult::InventoryFull => vec![
                        PickItemFailPacket {
                            reason: PickItemFailReason::InventoryFull,
                        }
                        .encode(),
                    ],
                    DropCollectionResult::TooFarAway => vec![
                        PickItemFailPacket {
                            reason: PickItemFailReason::TooFarAway,
                        }
                        .encode(),
                    ],
                    DropCollectionResult::BitsCollected {
                        drop,
                        amount,
                        character,
                    } => {
                        session.viewed_drops.remove(&drop.id);
                        vec![
                            PickBitsPacket {
                                picker_uid: character.general_handler,
                                base_bits: amount.max(0) as u32,
                                bonus_bits: 0,
                                extra_bits: 0,
                            }
                            .encode(),
                            UnloadDropsPacket { drop }.encode(),
                            LoadInventoryPacket {
                                inventory: character.inventory.clone(),
                                inventory_type: InventoryType::Inventory,
                            }
                            .encode(),
                        ]
                    }
                    DropCollectionResult::ItemCollected {
                        drop,
                        item_id,
                        amount,
                        character,
                    } => {
                        session.viewed_drops.remove(&drop.id);
                        let tamer_idx = if character.general_handler != 0 {
                            character.general_handler as u16
                        } else {
                            character.id as u16
                        };
                        let drop_uid = if drop.handler != 0 {
                            u32::from(drop.handler as u16)
                        } else {
                            u32::from(drop.id as u16)
                        };
                        vec![
                            PickItemPacket {
                                picker_tamer_idx: tamer_idx,
                                receiver_tamer_idx: tamer_idx,
                                drop_uid,
                                item_id: item_id.max(0) as u32,
                                slot_or_flags: 0,
                                amount: amount.max(1) as u16,
                                rate: 0,
                                limited: 0,
                                level: 0,
                                end_time: 0,
                            }
                            .encode(),
                            UnloadDropsPacket { drop }.encode(),
                            LoadInventoryPacket {
                                inventory: character.inventory.clone(),
                                inventory_type: InventoryType::Inventory,
                            }
                            .encode(),
                        ]
                    }
                };

                Ok(responses)
            }
            GameRequest::TamerMovimentation {
                ticks: _,
                handler,
                x,
                y,
                z,
            } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;

                // Handler >= 0x7FFF (32767) means tamer movement
                // Handler < 0x7FFF means partner (digimon) movement
                let is_tamer = handler >= 0x7FFF;
                // Condition bit 0x01 = Ride (ConditionEnum.Ride = 1)
                let is_riding = (character.current_condition & 0x01) != 0;

                if is_tamer {
                    self.repository
                        .update_character_position(character_id, x, y, z).await
                        .map_err(|error| GameFlowError::Storage(error.to_string()))?;

                    // If riding, also move partner to same position
                    if is_riding {
                        self.repository
                            .update_partner_position(character_id, x, y, z).await
                            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                    }
                } else {
                    self.repository
                        .update_partner_position(character_id, x, y, z).await
                        .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                }

                // Broadcast walk packets to other visible tamers
                if let Some(broadcast) = &self.broadcast {
                    if is_tamer {
                        let walk = TamerWalkPacket {
                            handler: character.general_handler,
                            x,
                            y,
                        };
                        let _ = broadcast.send_to_visible(
                            character.map_id,
                            character.channel,
                            character.id,
                            &walk.encode(),
                        );
                        // Also send back to self for client consistency
                        let _ = broadcast.send_to(character.id, &walk.encode());
                    }

                    if !is_tamer || is_riding {
                        let digimon_walk = DigimonWalkPacket {
                            handler: character.partner_handler,
                            x,
                            y,
                        };
                        let _ = broadcast.send_to_visible(
                            character.map_id,
                            character.channel,
                            character.id,
                            &digimon_walk.encode(),
                        );
                        let _ = broadcast.send_to(character.id, &digimon_walk.encode());
                    }
                }
                let updated_character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;
                self.broadcast_party_member_position(&updated_character).await;

                Ok(Vec::new())
            }
            GameRequest::WarpGate { portal_id } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;

                let portal = self
                    .repository
                    .portal_by_id(portal_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::Storage(format!(
                        "portal {portal_id} not found"
                    )))?;

                if let Some(expected_source_map) = portal.source_map_id()
                    && character.map_id != expected_source_map
                {
                    return Ok(Vec::new());
                }

                let updated_character = self
                    .map_departure
                    .depart(
                        character_id,
                        portal.destination_map_id,
                        portal.destination_x,
                        portal.destination_y,
                    )
                    .await?;
                self.broadcast_party_member_map_change(&updated_character).await;

                session.registered_map_presence = false;
                session.viewed_characters.clear();
                session.viewed_mobs.clear();
                session.viewed_drops.clear();

                if portal.is_local {
                    Ok(vec![
                        LocalMapSwapPacket {
                            tamer_handler: character.general_handler as i32,
                            partner_handler: character.partner_handler as i32,
                            x: portal.destination_x,
                            y: portal.destination_y,
                        }
                        .encode(),
                    ])
                } else {
                    Ok(vec![
                        MapSwapPacket {
                            address: self.game_server_address.clone(),
                            port: self.game_server_port,
                            map_id: i32::from(portal.destination_map_id),
                            x: portal.destination_x,
                            y: portal.destination_y,
                        }
                        .encode(),
                    ])
                }
            }
            GameRequest::DigiSummonSyncRequest => self.handle_digi_summon_sync(session).await,
            // ChannelInfo — reply with the character's current available channel list.
            GameRequest::ChannelInfo => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;
                Ok(vec![
                    AvailableChannelsPacket {
                        channels: character.available_channels,
                    }
                    .encode(),
                ])
            }
            // Membership — client requests active status and Unix expiration timestamp on world entry.
            GameRequest::Membership => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;
                Ok(vec![
                    MembershipPacket::from_remaining_seconds(
                        character.membership_seconds,
                        unix_timestamp(),
                    )
                    .encode(),
                ])
            }
            // Client option flags are one-way notifications; consume without echoing so the stream stays aligned.
            GameRequest::Emoticon {
                emoticon_type: _,
                value: _,
            } => Ok(vec![]),
            // FriendlyInfo — client requests friendship info with a target
            GameRequest::FriendlyInfo { target_handler: _ } => {
                // Respond with empty friendship data — no friendship system implemented yet.
                let mut writer = odmo_protocol::writer::PacketWriter::new(
                    odmo_protocol::opcode::game::FRIENDLY_INFO,
                );
                writer.write_u32(0); // target handler
                writer.write_i32(0); // friendship level
                Ok(vec![writer.finalize()])
            }
            // ExtraInventory — move item from extra inventory to regular inventory
            GameRequest::ExtraInventoryMove {
                category: _,
                extra_slot,
                inventory_slot,
            } => self.handle_extra_inventory_move(session, extra_slot, inventory_slot).await,
            // ExtraInventory — batch move all items from extra to regular
            GameRequest::ExtraInventoryBatchMove { category: _ } => {
                self.handle_extra_inventory_batch_move(session).await
            }
            // ExtraInventory — sort items in extra inventory
            GameRequest::ExtraInventorySort { category } => {
                self.handle_extra_inventory_sort(session, category).await
            }
            // ExtraInventory — use/consume item from extra inventory
            GameRequest::ExtraInventoryUse {
                category: _,
                extra_slot,
            } => self.handle_extra_inventory_use(session, extra_slot).await,
            // ChatMessage — general chat is spoken aloud to everyone nearby
            GameRequest::ChatMessage { message } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;

                let handler = if character.general_handler != 0 {
                    character.general_handler
                } else {
                    (2u32 << 16) | (character.id as u32 & 0xFFFF)
                };

                let packet = SyncChatRecord::Chat(vec![SyncChatLine { handler, message }]).encode();

                // The speaker only echoes locally while offline, so its own copy is the
                // returned packet and nearby tamers get it through the sink.
                if let Some(broadcast) = &self.broadcast {
                    let _ = broadcast.send_to_visible(
                        character.map_id,
                        character.channel,
                        character.id,
                        &packet,
                    );
                }

                Ok(vec![packet])
            }
            // WhisperMessage — deliver by result code: 3 both peers, otherwise the sender
            GameRequest::WhisperMessage {
                target_name,
                message,
            } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;

                let target = self
                    .repository
                    .character_by_name(&target_name).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?;

                // The client turns each code into its own message, so an unknown name and a
                // known-but-absent tamer must not be reported as a delivered whisper.
                let (result, target_id) = match target {
                    Some(found)
                        if self
                            .broadcast
                            .as_ref()
                            .is_some_and(|b| b.is_online(found.id)) =>
                    {
                        (3, Some(found.id))
                    }
                    Some(_) => (0, None),
                    None => (2, None),
                };

                let packet = SyncChatRecord::Whisper(vec![SyncWhisperLine {
                    result,
                    sender: character.name,
                    receiver: target_name,
                    message,
                }])
                .encode();

                if let (Some(broadcast), Some(id)) = (&self.broadcast, target_id) {
                    let _ = broadcast.send_to(id, &packet);
                }

                Ok(vec![packet])
            }
            // ShoutMessage — a shout carries the speaker's name to the whole server
            GameRequest::ShoutMessage { message } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;

                let packet = SyncChatRecord::Shout(vec![SyncNamedLine {
                    sender: character.name,
                    message,
                }])
                .encode();

                // A shout is not map-scoped: every connected tamer hears it, and the
                // speaker's own copy stays in the returned packet.
                if let Some(broadcast) = &self.broadcast {
                    let _ = broadcast.send_to_all_except(character.id, &packet);
                }

                Ok(vec![packet])
            }
            // MegaphoneMessage — branded shout broadcast across the channel
            GameRequest::MegaphoneMessage {
                mode,
                item_code,
                message,
                item_slot,
            } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let mut character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;

                if message.trim().is_empty() {
                    return Ok(Vec::new());
                }

                if mode == 0 {
                    let slot = item_slot as usize;
                    let Some(existing) = character.inventory.items.get(slot) else {
                        return Ok(Vec::new());
                    };
                    if item_code == 0 || existing.item_id != item_code as i32 || existing.amount <= 0
                    {
                        return Ok(Vec::new());
                    }
                    let new_amount = existing.amount - 1;
                    if new_amount <= 0 {
                        character.inventory.items[slot] = ItemRecord::default();
                    } else {
                        let mut updated = existing.clone();
                        updated.amount = new_amount;
                        updated.sync_record();
                        character.inventory.items[slot] = updated;
                    }
                    self.repository
                        .update_inventory(character_id, character.inventory.clone())
                        .await
                        .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                }

                let packet = if item_code != 0 {
                    SyncChatRecord::Megaphone(vec![SyncMegaphoneLine {
                        sender: character.name,
                        message,
                        item_code,
                        tamer_level: character.level,
                    }])
                    .encode()
                } else {
                    SyncChatRecord::Shout(vec![SyncNamedLine {
                        sender: character.name,
                        message,
                    }])
                    .encode()
                };

                if let Some(broadcast) = &self.broadcast {
                    let _ = broadcast.send_to_all_except(character.id, &packet);
                }

                Ok(vec![packet])
            }
            // TamerReaction — echo reaction back to client
            GameRequest::TamerReaction { reaction_type } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;

                let mut writer = odmo_protocol::writer::PacketWriter::new(
                    odmo_protocol::opcode::game::TAMER_REACTION,
                );
                writer.write_u32(character.general_handler); // tamer handler
                writer.write_i32(reaction_type); // reaction type
                Ok(vec![writer.finalize()])
            }
            // PartnerStop — client-only movement stop notification; no server echo packet.
            GameRequest::PartnerStop { uid: _ } => {
                let _ = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                Ok(Vec::new())
            }
            // PartnerSwitch — simplified roster-backed switch without battle-tag restrictions yet
            GameRequest::PartnerSwitch { slot } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;
                let old_partner_type = character.partner_current_type;
                let Some(roster_slot) = odmo_types::wire_tactics_slot_to_roster_slot(
                    character.partner_current_slot,
                    slot,
                ) else {
                    return Ok(vec![PartnerSwitchFailurePacket.encode()]);
                };
                let Some(updated_character) = self
                    .repository
                    .switch_partner(character_id, roster_slot).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                else {
                    return Ok(vec![PartnerSwitchFailurePacket.encode()]);
                };

                let active_partner = updated_character
                    .partner_slots
                    .iter()
                    .find(|partner| partner.slot == updated_character.partner_current_slot)
                    .cloned()
                    .ok_or_else(|| {
                        GameFlowError::Storage(
                            "active partner slot missing after switch".to_string(),
                        )
                    })?;
                let active_partner_buffs = active_partner.active_buffs.clone();

                let switch_packet = PartnerSwitchPacket {
                    handler: updated_character.partner_handler,
                    old_partner_current_type: old_partner_type,
                    slot,
                    partner: active_partner,
                }
                .encode();

                if let Some(broadcast) = &self.broadcast {
                    let _ = broadcast.send_to_visible(
                        updated_character.map_id,
                        updated_character.channel,
                        updated_character.id,
                        &switch_packet,
                    );
                    let _ = broadcast.send_to(updated_character.id, &switch_packet);
                }

                self.broadcast_party_member_digimon_change(&updated_character).await;
                self.broadcast_party_member_buff_change(&updated_character, &active_partner_buffs).await;

                Ok(vec![
                    UpdateStatusPacket {
                        character: updated_character,
                    }
                    .encode(),
                ])
            }
            // PartnerSkill — broadcast skill cast and apply damage to the target mob.
            // Real damage calculation is left for a follow-up slice; this slice closes the
            // protocol contract end-to-end so the client animates the cast and reflects HP loss.
            GameRequest::PartnerSkill {
                skill_slot,
                attacker_handler: _,
                target_handler,
            } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;

                if character.partner_handler == 0 {
                    return Ok(vec![
                        PartnerSkillErrorPacket {
                            attacker_handler: 0,
                            parameter: 0,
                            value: skill_slot,
                            value2: 0,
                            context: 0,
                        }
                        .encode(),
                    ]);
                }
                if skill_slot > 5 {
                    return Ok(vec![
                        PartnerSkillErrorPacket {
                            attacker_handler: character.partner_handler,
                            parameter: 1,
                            value: skill_slot,
                            value2: 0,
                            context: 0,
                        }
                        .encode(),
                    ]);
                }

                self.handle_partner_combat(
                    session,
                    &character,
                    target_handler,
                    Some(skill_slot),
                    None,
                ).await
            }
            // PartnerMemorySkill — execute partner memory-chip skill hit and broadcast state.
            GameRequest::PartnerMemorySkill {
                digimon_uid: _,
                evo_idx: _,
                skill_code,
                target_uid,
            } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;

                if character.partner_handler == 0 {
                    return Ok(vec![
                        PartnerSkillErrorPacket {
                            attacker_handler: 0,
                            parameter: 0,
                            value: 0,
                            value2: 0,
                            context: 0,
                        }
                        .encode(),
                    ]);
                }

                self.handle_partner_combat(
                    session,
                    &character,
                    target_uid,
                    Some((skill_code % 6) as u8),
                    Some(skill_code),
                ).await
            }
            // PartnerAttack — apply damage to the target mob and broadcast the hit.
            GameRequest::PartnerAttack {
                attacker_handler: _,
                target_handler,
            } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;

                if character.partner_handler == 0 {
                    return Ok(vec![
                        MissHitPacket {
                            attacker_handler: 0,
                            target_handler,
                        }
                        .encode(),
                    ]);
                }

                self.handle_partner_combat(session, &character, target_handler, None, None).await
            }
            // PartnerEvolution — apply evolution if valid
            GameRequest::PartnerEvolution {
                digimon_handler,
                evolution_slot,
            } => self.handle_partner_evolution(session, digimon_handler, evolution_slot).await,
            // PartnerDelete — respond with `PartnerDeletePacket(-1)` (wrong validation)
            // until account-side secondary password / email validation is ported. The
            // legacy contract is `[opcode 1042][i32 result]` where positive = success
            // (slot index) and negative = failure code.
            GameRequest::PartnerDelete {
                slot,
                validation: _,
            } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let mut character = self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .ok_or(GameFlowError::CharacterNotFound(character_id))?;

                let result_code = if slot > 0 {
                    let before = character.partner_slots.len();
                    character.partner_slots.retain(|p| p.slot != slot);
                    if character.partner_slots.len() < before {
                        self.repository
                            .update_partner_roster(
                                character_id,
                                character.partner_current_slot,
                                character.partner_slots,
                            ).await
                            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                        i32::from(slot)
                    } else {
                        -1
                    }
                } else {
                    -1
                };

                let mut writer = odmo_protocol::writer::PacketWriter::new(
                    odmo_protocol::opcode::game::PARTNER_DELETE_RESPONSE,
                );
                writer.write_i32(result_code);
                Ok(vec![writer.finalize()])
            }
            GameRequest::EvolutionUnlock {
                evo_slot,
                items,
                selected_inven_idx,
            } => self.handle_evolution_unlock(session, evo_slot, &items, selected_inven_idx).await,
            // RideModeStart — toggle the partner ride mode on. The wire payload is empty
            // (the open-slot transaction is a different opcode), so this is a pure switch.
            GameRequest::RideModeStart => self.handle_ride_mode_start(session).await,
            // RideModeStop — toggle the ride mode off and broadcast.
            GameRequest::RideModeStop => self.handle_ride_mode_stop(session).await,
            // OpenRideMode — request to unlock/configure the ride slot via item.
            GameRequest::OpenRideMode {
                evo_unit_idx,
                item_type,
            } => self.handle_open_ride_mode(session, evo_unit_idx, item_type).await,
            // SetTarget — update the active combat target and emit current target info.
            GameRequest::SetTarget {
                attacker_handler: _,
                target_handler,
            } => self.handle_set_target(session, target_handler).await,
            // StatUp — spend a stat point. The stat allocation table is not yet
            // ported, so the request is accepted without applying changes.
            GameRequest::StatUp { uid: _, stat: _ } => Ok(Vec::new()),
            // RefreshScreen — client asks for a visibility resync. The per-request
            // reconciliation at the top of handle_request already covers this.
            GameRequest::RefreshScreen => Ok(Vec::new()),
            // AwayTime — idle notification. No state change needed.
            GameRequest::AwayTime => Ok(Vec::new()),
            // DigimonChangeName — rename the active partner.
            GameRequest::DigimonChangeName {
                inven_slot: _,
                new_name,
            } => self.handle_digimon_change_name(session, new_name).await,
            // HatchInsertEgg — load an egg into the incubator.
            GameRequest::HatchInsertEgg {
                vip: _,
                inven_slot,
                npc_idx: _,
            } => self.handle_hatch_insert_egg(session, inven_slot).await,
            // HatchIncrease — apply incubator data to bump the hatch progress.
            GameRequest::HatchIncrease {
                vip: _,
                npc_idx: _,
                data_level,
            } => self.handle_hatch_increase(session, data_level).await,
            // HatchFinish — complete the hatch and create a new partner.
            GameRequest::HatchFinish {
                flag: _,
                portable_pos: _,
                name,
                npc_idx: _,
            } => self.handle_hatch_finish(session, name).await,
            // HatchRemoveEgg — remove the current egg without hatching.
            GameRequest::HatchRemoveEgg { vip: _, npc_idx: _ } => {
                self.handle_hatch_remove_egg(session).await
            }
            // HatchBackupInsert — move the egg to the backup slot for safekeeping.
            GameRequest::HatchBackupInsert {
                vip: _,
                inven_slot: _,
                npc_idx: _,
            } => self.handle_hatch_backup_insert(session).await,
            // HatchBackupCancel — abandon the backup egg.
            GameRequest::HatchBackupCancel { vip: _, npc_idx: _ } => {
                self.handle_hatch_backup_cancel(session).await
            }
            // IncubatorClose — close the incubator UI; resets the increase timer.
            GameRequest::IncubatorClose => self.handle_incubator_close(session).await,
            // DigimonArchiveMove — move a partner between digivice and archive slots.
            GameRequest::DigimonArchiveMove {
                vip: _,
                slot1,
                slot2,
                npc_type: _,
            } => self.handle_digimon_archive_move(session, slot1, slot2).await,
            // DigimonArchiveList — return the archive contents.
            GameRequest::DigimonArchiveList {
                vip: _,
                inven_idx: _,
                npc_type: _,
            } => self.handle_digimon_archive_list(session).await,
            // DigimonArchiveSwap — swap two archive slots.
            GameRequest::DigimonArchiveSwap {
                npc_idx: _,
                archive_type: _,
                src_arr,
                dst_arr,
            } => self.handle_digimon_archive_swap(session, src_arr, dst_arr).await,
            // InventorySort — sort the inventory items by item id (in-place) and emit
            // the sorted snapshot back to the client so its local state stays consistent.
            GameRequest::InventorySort { sort_type } => {
                self.handle_inventory_sort(session, sort_type).await
            }
            GameRequest::InventorySortLock {
                lock,
                container,
                slot,
            } => self.handle_inventory_sort_lock(session, lock, container, slot).await,
            GameRequest::ItemCashTradeTimeout { slot } => {
                self.handle_item_cash_trade_timeout(session, slot).await
            }
            // ItemIdentify — flip the identification flag on the target accessory and
            // echo the (already random-rolled) accessory stats back to the client.
            GameRequest::ItemIdentify { item_slot } => {
                self.handle_item_identify(session, item_slot).await
            }
            GameRequest::ItemCraft {
                npc_id,
                recipe_id,
                count,
                sub_index: _,
                flag: _,
            } => self.handle_item_craft(session, npc_id, recipe_id, count).await,
            // ItemReroll — re-roll the accessory stats on the target item.
            GameRequest::ItemReroll { item_slot, .. } => self.handle_item_reroll(session, item_slot).await,
            GameRequest::ItemSocketIn {
                vip: _,
                inven_portable_pos: _,
                npc_idx: _,
                src_inven_pos,
                dst_inven_pos,
                socket_order,
            } => self.handle_item_socket_in(
                session,
                dst_inven_pos as i16,
                socket_order,
                src_inven_pos as i32,
            ).await,
            // ItemSocketOut — extract the chip at `socket_slot` from the target item.
            GameRequest::ItemSocketOut {
                vip: _,
                inven_portable_pos: _,
                npc_idx: _,
                src_inven_pos: _,
                dst_inven_pos,
                socket_order,
            } => self.handle_item_socket_out(session, dst_inven_pos as i16, socket_order).await,
            // ItemSocketIdentify — analyse the chip slots on the target item.
            GameRequest::ItemSocketIdentify {
                vip: _,
                npc_idx: _,
                inven_portable_pos: _,
                inven_pos,
            } => self.handle_item_socket_identify(session, inven_pos as i16).await,
            GameRequest::ItemReturn {
                kind: _,
                reserved: _,
                item_slot,
                count,
            } => self.handle_item_return(session, item_slot, count).await,
            GameRequest::ItemScan { item_slot } => {
                self.handle_item_scan(session, item_slot).await
            }
            // LoadGiftStorage — return the character's gift storage contents.
            GameRequest::LoadGiftStorage => self.handle_load_gift_storage(session).await,
            // GiftStorageRetrieve — claim a gift item from gift storage.
            GameRequest::GiftStorageRetrieve { item_slot } => {
                self.handle_gift_storage_retrieve(session, item_slot).await
            }
            // LoadRewardStorage — return the character's reward storage contents.
            GameRequest::LoadRewardStorage => self.handle_load_reward_storage(session).await,
            // RecompenseGain — claim a reward item from reward storage.
            GameRequest::RecompenseGain { reward_id } => {
                self.handle_recompense_gain(session, reward_id).await
            }
            // TamerShopOpen — open the personal shop and sync condition 4.
            GameRequest::TamerShopOpen => self.handle_tamer_shop_open(session).await,
            // TamerShopClose — close the personal shop and clear shop condition.
            GameRequest::TamerShopClose => self.handle_tamer_shop_close(session).await,
            // TamerShopBuy — purchase an item from a personal shop.
            GameRequest::TamerShopBuy { item_id, amount } => {
                self.handle_tamer_shop_buy(session, item_id, amount).await
            }
            // ----- Consigned shop slice ------------------------------------------
            // ConsignedShopOpen — open the consigned shop UI.
            GameRequest::ConsignedShopOpen => self.handle_consigned_shop_open(session).await,
            // ConsignedShopView — view a specific consigned shop's listings.
            GameRequest::ConsignedShopView { shop_id } => {
                self.handle_consigned_shop_view(session, shop_id).await
            }
            // ConsignedShopPurchase — purchase from a consigned shop.
            GameRequest::ConsignedShopPurchase { item_id, amount } => {
                self.handle_consigned_shop_purchase(session, item_id, amount).await
            }
            // ConsignedShopRetrieve — retrieve unsold listings from the consigned shop.
            GameRequest::ConsignedShopRetrieve { item_slot } => {
                self.handle_consigned_shop_retrieve(session, item_slot).await
            }
            // ----- Cash shop slice -----------------------------------------------
            // CashShopBuy — purchase items from the cash shop using premium currency.
            GameRequest::CashShopBuy {
                amount,
                total_price,
                order_id,
                product_ids,
            } => self.handle_cash_shop_buy(session, amount, total_price, order_id, product_ids).await,
            // CashShopReload — return current premium/silk balances.
            GameRequest::CashShopReload => self.handle_cash_shop_reload(session).await,
            // QuestAvailableList (11009) is retired on the modern client, which
            // evaluates available quests locally from the 1432-byte quest snapshot.
            GameRequest::QuestAvailableList { npc_id: _ } => Ok(Vec::new()),
            // QuestAccept — register the quest in the character's quest progress.
            GameRequest::QuestAccept { quest_id } => self.handle_quest_accept(session, quest_id).await,
            // QuestDeliver — mark the quest as completed in the character's progress.
            GameRequest::QuestDeliver { quest_id } => self.handle_quest_deliver(session, quest_id).await,
            // QuestGiveUp — remove the quest from the in-progress list.
            GameRequest::QuestGiveUp { quest_id } => self.handle_quest_give_up(session, quest_id).await,
            GameRequest::QuestUpdate {
                quest_id,
                cond_index,
                value,
            } => self.handle_quest_update(session, quest_id, cond_index, value).await,
            GameRequest::QuestAchievement {
                quest_id,
                server_time: _,
                elapsed: _,
            } => self.handle_quest_achievement(session, quest_id).await,
            // DieConfirm — server-side acknowledgement of death; validates request fields,
            // restores safe HP/DS state and start coordinates when defeated, and refreshes peers.
            GameRequest::DieConfirm {
                masked_token,
                account_idx,
                access_code,
                net_version,
            } => self.handle_die_confirm(
                session,
                masked_token,
                account_idx,
                access_code,
                net_version,
            ).await,
            // RemoveBuff — remove the buff from the character's active buff list.
            GameRequest::RemoveBuff { buff_id } => self.handle_remove_buff(session, buff_id).await,
            // DamageSkinChange — equip a damage skin on the character row.
            GameRequest::DamageSkinChange { slot: _, skin_id } => {
                self.handle_damage_skin_change(session, skin_id).await
            }
            GameRequest::DigimonOverclock {
                slot,
                option_type,
                mode,
                catalysts,
            } => {
                self.handle_digimon_overclock(session, slot, option_type, mode, catalysts)
                    .await
            }
            GameRequest::PartyRecruitQueryList { category, page } => {
                self.handle_party_recruit_query_list(session, category, page)
                    .await
            }
            GameRequest::PartyRecruitMake {
                purpose,
                min_level,
                title,
                flag,
                note,
            } => {
                self.handle_party_recruit_make(session, purpose, min_level, title, flag, note)
                    .await
            }
            GameRequest::PartyRecruitApply {
                recruit_id,
                message,
            } => {
                self.handle_party_recruit_apply(session, recruit_id, message)
                    .await
            }
            GameRequest::PartyRecruitApplyResponse {
                accept,
                applicant_uid,
            } => {
                self.handle_party_recruit_apply_response(session, accept, applicant_uid)
                    .await
            }
            GameRequest::PartyRecruitChat { message } => {
                self.handle_party_recruit_chat(session, message).await
            }
            GameRequest::PartyRecruitWithdraw => {
                self.handle_party_recruit_withdraw(session).await
            }
            GameRequest::PartyRecruitKickout { slot } => {
                self.handle_party_recruit_kickout(session, slot).await
            }
            GameRequest::PartyRecruitCreateParty => {
                self.handle_party_recruit_create_party(session).await
            }
            GameRequest::PartyRecruitQueryInfo { recruit_id } => {
                self.handle_party_recruit_query_info(session, recruit_id)
                    .await
            }
            GameRequest::PartyRecruitGetTamerDetailInfo { tamer_name } => {
                self.handle_party_recruit_tamer_detail(session, tamer_name)
                    .await
            }
            GameRequest::ItemUpgrade {
                target_slot,
                item_id,
                aux_a,
                aux_b,
                option_or_guard,
            } => {
                self.handle_item_upgrade(
                    session,
                    target_slot,
                    item_id,
                    aux_a,
                    aux_b,
                    option_or_guard,
                )
                .await
            }
            GameRequest::ItemUpgradeDataTransfer {
                src_slot,
                dst_slot,
                npc_or_mode,
            } => {
                self.handle_item_upgrade_data_transfer(session, src_slot, dst_slot, npc_or_mode)
                    .await
            }
            GameRequest::UnionHackReward { reward_id } => {
                self.handle_union_hack_reward(session, reward_id).await
            }
            GameRequest::UnionHackOpen {
                first,
                second,
                third,
            } => {
                self.handle_union_hack_slot_open(session, first, second, third)
                    .await
            }
            GameRequest::DigimonIncubaterList => {
                self.handle_digimon_incubater_list(session).await
            }
            GameRequest::DigimonFacilitation { raw } => {
                self.handle_digimon_facilitation(session, &raw).await
            }
            GameRequest::DigimonExtraction { slot } => {
                self.handle_digimon_extraction(session, slot).await
            }
            GameRequest::DigimonDataChange {
                tag,
                first_flag,
                second_flag,
                magic,
            } => {
                self.handle_digimon_data_change(session, tag, first_flag, second_flag, magic)
                    .await
            }
            // SealOpen — open the seal at `seal_idx` and persist the change. Without
            // the legacy seal asset table we mark the seal as opened (amount = 1).
            GameRequest::SealOpen { seal_idx } => self.handle_seal_open(session, seal_idx).await,
            // SealClose — close the seal (clear the favorite flag and amount).
            // The trailing `value` of the request has no consumer yet.
            GameRequest::SealClose { seal_idx, value: _ } => {
                self.handle_seal_close(session, seal_idx).await
            }
            // SealSetLeader — set the leader seal id on the character.
            GameRequest::SealSetLeader { card_code } => {
                self.handle_seal_set_leader(session, card_code).await
            }
            // SealRemoveLeader — clear the leader seal id.
            GameRequest::SealRemoveLeader => self.handle_seal_remove_leader(session).await,
            // SealSetFavorite — toggle the favorite flag for a seal.
            GameRequest::SealSetFavorite {
                card_code,
                bookmark,
            } => self.handle_seal_set_favorite(session, card_code, bookmark).await,
            // EncyclopediaLoad — return the current encyclopedia entries.
            GameRequest::EncyclopediaLoad => self.handle_encyclopedia_load(session).await,
            // EncyclopediaGetReward — claim the encyclopedia reward for a digimon.
            GameRequest::EncyclopediaGetReward { digimon_id } => {
                self.handle_encyclopedia_get_reward(session, digimon_id).await
            }
            // EncyclopediaDeckBuff — toggle/select the active deck buff.
            GameRequest::EncyclopediaDeckBuff { deck_idx } => {
                self.handle_encyclopedia_deck_buff(session, deck_idx).await
            }
            GameRequest::OtherTamerDetailInfo { target_handler } => {
                self.handle_other_tamer_detail_info(session, target_handler).await
            }
            // ArenaDailyPoints — add daily arena points and respond with the new total.
            GameRequest::ArenaDailyPoints {
                item_slot: _,
                points,
                item_id: _,
            } => self.handle_arena_daily_points(session, points),
            // ArenaDailyRanking — return the current daily arena state.
            GameRequest::ArenaDailyRanking => self.handle_arena_daily_ranking(session),
            // ArenaRequestRank — live board for the requested rank type.
            GameRequest::ArenaRequestRank { ranking_type } => {
                self.handle_arena_request_rank(session, ranking_type).await
            }
            // ArenaRequestOldRank — the previous period's archived board.
            GameRequest::ArenaRequestOldRank { ranking_type } => {
                self.handle_arena_request_old_rank(session, ranking_type).await
            }
            // ArenaRequestFame — hall of fame for a season (0 = latest season).
            GameRequest::ArenaRequestFame { season } => {
                self.handle_arena_request_fame(session, season).await
            }
            // ArenaRequestFameList — seasons that have a hall of fame.
            GameRequest::ArenaRequestFameList => self.handle_arena_request_fame_list(session).await,
            // DungeonNextStage — advance the dungeon stage. Real dungeon orchestration is
            // out of scope for the current slice; we acknowledge with the next-stage packet
            // carrying a zero remaining time.
            GameRequest::DungeonNextStage => self.handle_dungeon_next_stage(session).await,
            GameRequest::DungeonSurrender => self.handle_dungeon_surrender(session).await,
            // BurningEvent - the modern client sends this as an empty ping and
            // registers no reader for 3132, so there is nothing to answer.
            GameRequest::BurningEvent => Ok(Vec::new()),
            // DailyCheckEvent — return the per-character daily-check info table.
            GameRequest::DailyCheckEvent => self.handle_daily_check_load(session).await,
            // DailyCheckEventRequest — claim today's reward once and grant the reward item.
            GameRequest::DailyCheckEventRequest { event_no } => {
                self.handle_daily_check_claim(session, event_no).await
            }
            // JoinEventQueue — register the character in the event queue without duplicates.
            GameRequest::JoinEventQueue { event_id } => {
                self.handle_event_queue_join(session, event_id).await
            }
            // RegionUnlock — persist the unlocked region in the character's map_region
            // bitmap and broadcast the new map availability to peers in the same channel.
            GameRequest::RegionUnlock { region_idx } => {
                self.handle_region_unlock(session, region_idx).await
            }
            // SetTitle — set the equipped title on the character row, broadcast to peers.
            GameRequest::SetTitle { title_id } => self.handle_set_title(session, title_id).await,
            // ChangeTamerModel — apply a model change item (consumes the item slot, broadcasts).
            GameRequest::ChangeTamerModel {
                model_id,
                inven_slot,
            } => self.handle_change_tamer_model(session, model_id, inven_slot).await,
            // TamerNameChange — apply a rename item, validate uniqueness, persist, broadcast.
            GameRequest::TamerNameChange {
                inven_slot: _,
                new_name,
            } => self.handle_tamer_name_change(session, new_name).await,
            GameRequest::RareMachineOpen { npc_idx } => {
                self.handle_rare_machine_open(session, npc_idx).await
            }
            GameRequest::RareMachineRun {
                npc_idx,
                inven_idx,
                reset_count,
            } => {
                self.handle_rare_machine_run(session, npc_idx, inven_idx, reset_count)
                    .await
            }
            // Party lifecycle handlers
            GameRequest::PartyInvite { target_name } => {
                self.handle_party_invite(session, target_name).await
            }
            GameRequest::PartyInviteResponse {
                result_type,
                inviter_name,
            } => self.handle_party_invite_response(session, result_type, inviter_name).await,
            GameRequest::PartyChat { message } => self.handle_party_chat(session, message).await,
            GameRequest::PartyKick { target_name } => self.handle_party_kick(session, target_name).await,
            GameRequest::PartyLeave => self.handle_party_leave(session).await,
            GameRequest::PartyChangeMaster { new_leader_slot } => {
                self.handle_party_change_master(session, new_leader_slot).await
            }
            GameRequest::PartyChangeLoot {
                loot_type,
                rare_type,
                disp_rare_grade,
            } => self.handle_party_change_loot(session, loot_type, rare_type, disp_rare_grade).await,
            GameRequest::PartyDismiss => self.handle_party_dismiss(session).await,
            // GuildCreate — bootstrap an in-memory guild and emit the bootstrap burst:
            // success packet + GuildInformation + GuildHistoric + GuildRank.
            GameRequest::GuildCreate {
                guild_name,
                inven_slot: _,
                npc_id: _,
            } => self.handle_guild_create(session, guild_name).await,
            GameRequest::GuildDelete => self.handle_guild_delete(session).await,
            GameRequest::GuildInvite { target_name } => {
                self.handle_guild_invite(session, target_name).await
            }
            GameRequest::GuildInviteAccept {
                certified_code: _,
                target_name: _,
            } => self.handle_guild_invite_accept(session).await,
            GameRequest::GuildInviteDeny {
                certified_code: _,
                target_name: _,
            } => self.handle_guild_invite_deny(session).await,
            GameRequest::GuildKick { target_name } => self.handle_guild_kick(session, target_name).await,
            GameRequest::GuildLeave => self.handle_guild_leave(session).await,
            // GuildMessage — broadcast guild chat to every online member of the same guild
            GameRequest::GuildMessage { message } => self.handle_guild_message(session, message).await,
            GameRequest::GuildNotice { notice } => self.handle_guild_notice(session, notice).await,
            // GuildHistory — respond with the in-memory history (or empty if no guild)
            GameRequest::GuildHistory => self.handle_guild_history(session).await,
            GameRequest::GuildSetTitle {
                authority_class,
                title,
                duty,
            } => self.handle_guild_set_title(session, authority_class, title, duty).await,
            // ----- Trade slice ---------------------------------------------------
            // TradeRequest — open a pending request between the inviter and the target.
            GameRequest::TradeRequest { target_handler } => {
                self.handle_trade_request(session, target_handler).await
            }
            // TradeAccept — accept a pending trade request and bootstrap the session.
            GameRequest::TradeAccept { accepter_handler } => {
                self.handle_trade_accept(session, accepter_handler).await
            }
            // TradeCancel — cancel the active trade session (or pending request).
            GameRequest::TradeCancel => self.handle_trade_cancel(session).await,
            // TradeAddItem — add an item from the inventory to the active trade.
            GameRequest::TradeAddItem { inven_pos, amount } => {
                self.handle_trade_add_item(session, inven_pos, amount).await
            }
            // TradeRemoveItem — remove an item from the active trade.
            GameRequest::TradeRemoveItem { trade_slot } => {
                self.handle_trade_remove_item(session, trade_slot).await
            }
            // TradeAddMoney — set the money offered in the active trade.
            GameRequest::TradeAddMoney { amount } => {
                self.handle_trade_add_money(session, amount as i64).await
            }
            // TradeConfirm — first-stage confirm. Both sides must confirm before final.
            GameRequest::TradeConfirm => self.handle_trade_confirm(session).await,
            // TradeLock — lock the local trade slots so both sides see the same state.
            GameRequest::TradeLock => self.handle_trade_lock(session).await,
            // TradeUnlock — unlock the local trade slots, reverting the lock state.
            GameRequest::TradeUnlock => self.handle_trade_unlock(session).await,
            // ----- Season pass slice ---------------------------------------------
            GameRequest::SeasonPassDetails => self.handle_season_pass_details(session).await,
            GameRequest::SeasonPassPurchaseExp { purchase_count } => {
                self.handle_season_pass_purchase_exp(session, purchase_count).await
            }
            GameRequest::SeasonPassMissionReward { mission_id } => {
                self.handle_season_pass_mission_reward(session, mission_id).await
            }
            GameRequest::SeasonPassSeasonReward { level } => {
                self.handle_season_pass_season_reward(session, level).await
            }
            // ----- Channel switch ------------------------------------------------
            GameRequest::ChangeChannel { channel } => {
                self.handle_change_channel(session, channel).await
            }
            GameRequest::ChannelSwitchConfirm => Ok(vec![ChannelSwitchConfirmPacket.encode()]),
            // ----- Personal shop browser ----------------------------------------
            GameRequest::TamerShopList => self.handle_tamer_shop_list(session).await,
            GameRequest::ConsignedWarehouse => self.handle_consigned_warehouse(session).await,
            GameRequest::ConsignedWarehouseRetrieve { item_slot } => {
                self.handle_consigned_warehouse_retrieve(session, item_slot).await
            }
            // ----- Cash shop history -------------------------------------------
            GameRequest::CashShopBuyHistory => self.handle_cash_shop_buy_history(session).await,
            // ----- Friend slice -------------------------------------------------
            GameRequest::AddFriend { friend_name } => self.handle_add_friend(session, friend_name).await,
            GameRequest::DeleteFriend { friend_name } => {
                self.handle_delete_friend(session, friend_name).await
            }
            GameRequest::FriendMemo { tamer_name, memo } => {
                self.handle_friend_memo(session, tamer_name, memo).await
            }
            GameRequest::GuildInviteFailure { inviter_name } => {
                self.handle_guild_invite_failure(session, inviter_name).await
            }
            GameRequest::FriendList => self.handle_friend_list(session).await,
            GameRequest::GuildAuthorityMaster { target_name } => {
                self.handle_guild_authority(session, target_name, 1).await
            }
            GameRequest::GuildAuthoritySubMaster { target_name } => {
                self.handle_guild_authority(session, target_name, 2).await
            }
            GameRequest::GuildAuthorityMember { target_name } => {
                self.handle_guild_authority(session, target_name, 4).await
            }
            GameRequest::GuildAuthorityNewMember { target_name } => {
                self.handle_guild_authority(session, target_name, 5).await
            }
            GameRequest::GuildAuthorityDats { target_name } => {
                self.handle_guild_authority(session, target_name, 3).await
            }
            // ----- Spirit / DigiSummon purchase ---------------------------------
            GameRequest::SpiritToDigimon {
                model_id,
                name,
                npc_id,
            } => self.handle_spirit_to_digimon(session, model_id, name, npc_id).await,
            GameRequest::DigiSummonPurchase {
                product_id,
                ticket_slot,
            } => self.handle_digi_summon_purchase(session, product_id, ticket_slot).await,
            // ----- Account warehouse --------------------------------------------
            GameRequest::LoadAccountWarehouse => self.handle_load_account_warehouse(session).await,
            GameRequest::RetrieveAccountWarehouse { item_slot } => {
                self.handle_retrieve_account_warehouse(session, item_slot).await
            }
            // ----- Party extra ---------------------------------------------------
            GameRequest::PartyMemberDisconnect => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                self.broadcast_party_member_disconnected(character_id).await;
                Ok(Vec::new())
            }
            // ----- Combat misc ---------------------------------------------------
            GameRequest::MonsterRespawnTimer => self.handle_monster_respawn_timer(session).await,
            GameRequest::JumpBooster { vip, slot, order } => {
                self.handle_jump_booster(session, vip, slot, order).await
            }
            GameRequest::SkillLevelUp {
                uid,
                evo_unit_idx,
                skill_idx,
            } => self.handle_skill_level_up(session, uid, evo_unit_idx, skill_idx).await,
            GameRequest::TamerChargeXCrystal => self.handle_tamer_charge_xcrystal(session).await,
            GameRequest::TamerConsumeXCrystal { amount } => {
                self.handle_tamer_consume_xcrystal(session, amount).await
            }
            GameRequest::TamerSummon(summon) => match summon {
                TamerSummonRequest::ByName {
                    target_name,
                    skill_index: _,
                } => self.handle_tamer_summon(session, target_name).await,
                TamerSummonRequest::Accept { .. } => {
                    self.handle_tamer_summon_accept(session).await
                }
                TamerSummonRequest::StateCheck { .. } => Ok(Vec::new()),
            },
            GameRequest::TamerSkillRequest {
                skill_idx,
                target_uid,
            } => self.handle_tamer_skill_request(session, skill_idx, target_uid).await,
            GameRequest::TranscendenceReceiveExp => self.handle_transcendence_receive_exp(session).await,
            GameRequest::TranscendenceSuccess => self.handle_transcendence_success(session).await,
            GameRequest::DigimonInchant { .. } => {
                let _ = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                Ok(vec![odmo_protocol::DigimonInchantPacket::encode_failure(0)])
            }
            GameRequest::DigimonDecreaseInchant {
                stat_flag,
                reset_slot,
            } => {
                self.handle_digimon_decrease_inchant(session, stat_flag, reset_slot)
                    .await
            }
            GameRequest::TimeChargeResult { charge_type } => {
                self.handle_time_charge_result(session, charge_type).await
            }
            GameRequest::WarpGateDungeon => self.handle_warp_gate_dungeon(session).await,
            GameRequest::DigiCombineSyncRequest => self.handle_digi_combine_sync(session).await,
            GameRequest::DigiCombine {
                ceiling_type,
                materials,
            } => self.handle_digi_combine(session, ceiling_type, materials).await,
            GameRequest::DigiCombineRewardClaim { ceiling_type } => {
                self.handle_digi_combine_reward_claim(session, ceiling_type).await
            }
            GameRequest::UnionCombineSyncRequest => self.handle_union_combine_sync(session).await,
            GameRequest::UnionCombine {
                ceiling_type,
                materials,
            } => self.handle_union_combine(session, ceiling_type, materials).await,
            GameRequest::UnionCombineRewardClaim { ceiling_type } => {
                self.handle_union_combine_reward_claim(session, ceiling_type).await
            }
            GameRequest::UnionHackOpenRequest => self.handle_union_hack_open(session).await,
            GameRequest::UnionHackModify {
                slot,
                part_id,
                grade,
            } => self.handle_union_hack_modify(session, slot, part_id, grade).await,
            GameRequest::RandomBoxList { .. } => self.handle_random_box_list(session).await,
            GameRequest::RandomBoxPurchase { .. } => self.handle_random_box_purchase(session).await,
            GameRequest::DigimonToSpirit {
                slot,
                validation,
                npc_id,
            } => self.handle_digimon_to_spirit(session, slot, validation, npc_id).await,
            GameRequest::SyncVerification { .. } => Ok(vec![
                CountedWordNoticePacket {
                    opcode: game_opcode::RES_SYNC_VERIFICATION,
                    values: Vec::new(),
                }
                .encode(),
            ]),
            GameRequest::MailList => self.handle_mail_list(session).await,
            GameRequest::MailDetail { mail_id } => self.handle_mail_detail(session, mail_id).await,
            GameRequest::MailSend {
                recipient,
                title,
                body,
                money,
                items,
            } => self.handle_mail_send(session, &recipient, &title, &body, money, &items).await,
            GameRequest::MailWithdraw { mail_id } => self.handle_mail_withdraw(session, mail_id).await,
            GameRequest::MailDelete { mail_ids } => self.handle_mail_delete(session, &mail_ids).await,
            GameRequest::MacroQuestion { .. } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                self.pending_macro_answers
                    .write()
                    .expect("macro answers poisoned")
                    .insert(character_id, "1234".to_string());
                Ok(Vec::new())
            }
            GameRequest::MacroAnswer { answer } => {
                let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
                let trimmed = answer.trim();
                if trimmed.is_empty() {
                    return Ok(Vec::new());
                }
                let expected = self
                    .pending_macro_answers
                    .read()
                    .expect("macro answers poisoned")
                    .get(&character_id)
                    .cloned();
                if let Some(expected_answer) = expected
                    && trimmed != expected_answer
                {
                    return Ok(Vec::new());
                }
                self.pending_macro_answers
                    .write()
                    .expect("macro answers poisoned")
                    .remove(&character_id);
                Ok(vec![odmo_protocol::MacroSuccessNoticePacket.encode()])
            }
            GameRequest::UserSettingChange { entries } => {
                self.handle_user_setting_change(session, &entries).await
            }
        }?;

        responses.extend(request_responses);
        Ok(responses)
    }

    // ----- Cash shop slice ------------------------------------------------------------

    async fn handle_cash_shop_buy(
        &self,
        session: &GameSession,
        amount: u8,
        total_price: i32,
        order_id: u64,
        product_ids: Vec<i32>,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let effective_premium = character.premium;

        // Reject negative prices, empty orders, or insufficient premium currency.
        if total_price < 0 || amount == 0 || product_ids.is_empty() || effective_premium < total_price
        {
            return Ok(vec![CashShopBuyResponsePacket {
                result: 31010, // generic cash shop failure
                real_cash: effective_premium,
                bonus_cash: character.silk,
                success_product_ids: Vec::new(),
                failed_product_ids: product_ids.clone(),
            }
            .encode()]);
        }

        // Charge the premium currency.
        let new_premium = effective_premium.saturating_sub(total_price);
        self.repository
            .update_currencies(character_id, new_premium, character.silk).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        // Append a history entry.
        let mut history = character.cash_shop_history.clone();
        for product_id in &product_ids {
            history.push(odmo_types::CashShopHistoryEntry {
                order_id: order_id as u32,
                product_id: *product_id,
                amount: i16::from(amount),
                price: total_price,
                purchased_at_unix: current_unix_timestamp(),
            });
        }
        // Cap the history to the most recent 100 entries.
        if history.len() > 100 {
            let drop = history.len() - 100;
            history.drain(0..drop);
        }
        self.repository
            .update_cash_shop_history(character_id, history).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        // Deliver purchased items into Cash Warehouse (account_warehouse)
        let mut warehouse = character
            .account_warehouse
            .clone()
            .unwrap_or_else(|| odmo_types::InventorySnapshot {
                bits: 0,
                size: 49,
                items: Vec::new(),
            });

        for product_id in &product_ids {
            let new_item = odmo_types::ItemRecord::new(*product_id, i32::from(amount));
            if let Some(empty_slot) = warehouse.items.iter().position(|it| it.item_id == 0) {
                warehouse.items[empty_slot] = new_item;
            } else if warehouse.items.len() < warehouse.size as usize {
                warehouse.items.push(new_item);
            }
        }
        self.repository
            .update_account_warehouse(character_id, warehouse).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        tracing::info!(
            "[CASHSHOP] Buy completed character_id={} products={:?} total_price={}",
            character_id,
            product_ids,
            total_price
        );

        Ok(vec![
            CashShopBuyResponsePacket {
                result: 0, // success
                real_cash: new_premium,
                bonus_cash: character.silk,
                success_product_ids: product_ids.clone(),
                failed_product_ids: Vec::new(),
            }
            .encode(),
            CashShopCoinsPacket {
                premium: new_premium,
                silk: character.silk,
            }
            .encode(),
        ])
    }

    async fn handle_cash_shop_reload(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let effective_premium = character.premium;

        tracing::info!("[CASHSHOP] Balance requested character_id={}", character_id);

        Ok(vec![
            CashShopCoinsPacket {
                premium: effective_premium,
                silk: character.silk,
            }
            .encode(),
        ])
    }

    async fn handle_cash_shop_buy_history(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut writer = odmo_protocol::writer::PacketWriter::new(
            odmo_protocol::opcode::game::CASHSHOP_BUY_HISTORY,
        );
        writer.write_u8(0);
        writer.write_u16(character.cash_shop_history.len().min(u16::MAX as usize) as u16);
        for entry in &character.cash_shop_history {
            writer.write_u32(entry.product_id.max(0) as u32);
        }
        Ok(vec![writer.finalize()])
    }

    // ----- Consigned shop slice -------------------------------------------------------

    async fn handle_consigned_shop_open(
        &self,
        _session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        // Pure UI open — return an empty listing envelope so the client renders.
        let mut writer =
            odmo_protocol::writer::PacketWriter::new(odmo_protocol::opcode::game::CONSIGNSHOP_OPEN);
        writer.write_u16(0);
        Ok(vec![writer.finalize()])
    }

    async fn handle_consigned_shop_view(
        &self,
        _session: &GameSession,
        shop_id: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        // Look up the seller character by shop id (treated as the seller character id).
        let seller = self
            .repository
            .character_by_id(shop_id as u64).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let mut writer =
            odmo_protocol::writer::PacketWriter::new(odmo_protocol::opcode::game::CONSIGNSHOP_VIEW);
        if let Some(seller) = seller {
            writer.write_u16(seller.tamer_shop_listings.len().min(u16::MAX as usize) as u16);
            for listing in &seller.tamer_shop_listings {
                writer.write_u32(listing.listing_id);
                writer.write_i32(listing.item_id);
                writer.write_i16(listing.amount);
                writer.write_i64(listing.price_per_unit);
            }
        } else {
            writer.write_u16(0);
        }
        Ok(vec![writer.finalize()])
    }

    async fn handle_consigned_shop_purchase(
        &self,
        session: &GameSession,
        item_id: i32,
        amount: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        // Reuse the tamer-shop buy logic.
        self.handle_tamer_shop_buy(session, item_id, amount).await
    }

    async fn handle_consigned_shop_retrieve(
        &self,
        session: &GameSession,
        item_slot: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let idx = item_slot as usize;
        let mut listings = character.tamer_shop_listings.clone();
        if item_slot < 0 || idx >= listings.len() {
            return Ok(Vec::new());
        }

        let listing = listings.remove(idx);

        // Return the unsold items to inventory.
        let mut inventory = character.inventory.clone();
        if let Some(target_slot) = inventory.items.iter().position(|i| i.item_id == 0) {
            inventory.items[target_slot] =
                odmo_types::ItemRecord::new(listing.item_id, listing.amount as i32);
        }
        self.repository
            .update_inventory(character_id, inventory).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_tamer_shop(character_id, listings).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(Vec::new())
    }

    async fn handle_consigned_warehouse(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut writer = odmo_protocol::writer::PacketWriter::new(
            odmo_protocol::opcode::game::CONSIGNSHOP_WAREHOUSE,
        );
        writer.write_u16(character.tamer_shop_listings.len().min(u16::MAX as usize) as u16);
        for listing in &character.tamer_shop_listings {
            writer.write_u32(listing.listing_id);
            writer.write_i32(listing.item_id);
            writer.write_i16(listing.amount);
            writer.write_i64(listing.price_per_unit);
        }
        Ok(vec![writer.finalize()])
    }

    async fn handle_consigned_warehouse_retrieve(
        &self,
        session: &GameSession,
        item_slot: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        self.handle_consigned_shop_retrieve(session, item_slot).await
    }

    async fn handle_tamer_shop_list(&self, session: &GameSession) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut writer =
            odmo_protocol::writer::PacketWriter::new(odmo_protocol::opcode::game::TAMER_SHOP_LIST);
        writer.write_u16(character.tamer_shop_listings.len().min(u16::MAX as usize) as u16);
        for listing in &character.tamer_shop_listings {
            writer.write_u32(listing.listing_id);
            writer.write_i32(listing.item_id);
            writer.write_i16(listing.amount);
            writer.write_i64(listing.price_per_unit);
        }
        Ok(vec![writer.finalize()])
    }

    // ----- Friend slice ----------------------------------------------------------------

    async fn handle_add_friend(
        &self,
        session: &GameSession,
        friend_name: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let target = self
            .repository
            .character_by_name(&friend_name).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let mut friends = character.friend_list.clone();

        let Some(target) = target else {
            return Ok(vec![BuddyNotFoundPacket { name: friend_name }.encode()]);
        };

        if target.id != character.id && !friends.iter().any(|f| f.character_id == target.id) {
            friends.push(odmo_types::FriendListEntry {
                character_id: target.id,
                name: target.name.clone(),
                annotation: String::new(),
                favorite: false,
            });
            self.repository
                .update_friend_list(character_id, friends).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        }

        let is_online = self
            .broadcast
            .as_ref()
            .is_some_and(|b| b.is_online(target.id));
        Ok(vec![
            BuddyAddPacket {
                flag: if is_online { 1 } else { 0 },
                name: target.name,
            }
            .encode(),
        ])
    }

    /// `pBuddy::Delete` (2402): drops the named friend, then refreshes the panel
    /// from storage so a name that was never stored cannot leave the client's
    /// optimistic removal standing.
    async fn handle_delete_friend(
        &self,
        session: &GameSession,
        friend_name: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let target = friend_name.trim();
        let mut friends = character.friend_list.clone();
        friends.retain(|friend| friend.name != target);
        if friends.len() != character.friend_list.len() {
            self.repository
                .update_friend_list(character_id, friends).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        }

        self.handle_friend_list(session).await
    }

    /// `pBuddy::Memo` (2405): rewrites the annotation of one stored friend.
    async fn handle_friend_memo(
        &self,
        session: &GameSession,
        tamer_name: String,
        memo: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let target = tamer_name.trim();
        let mut friends = character.friend_list.clone();
        let mut changed = false;
        for friend in friends.iter_mut().filter(|friend| friend.name == target) {
            friend.annotation = memo.clone();
            changed = true;
        }
        if changed {
            self.repository
                .update_friend_list(character_id, friends).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        }

        self.handle_friend_list(session).await
    }

    /// `pGuild::ReqAddFailure` (2110): the sender could not take a pending invite
    /// and names the tamer who sent it, so that tamer receives the failure
    /// notice. Code 3 is the one the client renders as "cannot be invited right
    /// now", which covers a client caught mid-flow.
    async fn handle_guild_invite_failure(
        &self,
        session: &GameSession,
        inviter_name: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let inviter = self
            .repository
            .character_by_name(inviter_name.trim()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let Some(inviter) = inviter else {
            return Ok(Vec::new());
        };

        let packet = GuildInviteFailPacket {
            reason: 3,
            target_name: character.name,
        }
        .encode();
        if let Some(broadcast) = &self.broadcast {
            let _ = broadcast.send_to(inviter.id, &packet);
        }

        Ok(Vec::new())
    }

    async fn handle_friend_list(&self, session: &GameSession) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        // Each record leads with live presence, which only the broadcast registry knows,
        // and the packet carries the block list as its second count-prefixed section.
        let friends = character
            .friend_list
            .iter()
            .map(|friend| odmo_types::RelationEntry {
                name: friend.name.clone(),
                connected: self
                    .broadcast
                    .as_ref()
                    .is_some_and(|broadcast| broadcast.is_online(friend.character_id)),
                annotation: friend.annotation.clone(),
            })
            .collect();

        Ok(vec![
            TamerRelationsPacket {
                friends,
                foes: character.foes.clone(),
            }
            .encode(),
        ])
    }

    // ----- Season pass slice ----------------------------------------------------------

    async fn handle_season_pass_details(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut writer = odmo_protocol::writer::PacketWriter::new(
            odmo_protocol::opcode::game::SEASON_PASS_DETAILS,
        );
        writer.write_i32(character.season_pass.current_level);
        writer.write_i32(character.season_pass.current_experience);
        writer.write_u8(if character.season_pass.purchased_premium {
            1
        } else {
            0
        });
        writer.write_u16(
            character
                .season_pass
                .claimed_mission_ids
                .len()
                .min(u16::MAX as usize) as u16,
        );
        for mission_id in &character.season_pass.claimed_mission_ids {
            writer.write_i32(*mission_id);
        }
        writer.write_u16(
            character
                .season_pass
                .claimed_season_levels
                .len()
                .min(u16::MAX as usize) as u16,
        );
        for level in &character.season_pass.claimed_season_levels {
            writer.write_i32(*level);
        }
        Ok(vec![writer.finalize()])
    }

    async fn handle_season_pass_purchase_exp(
        &self,
        session: &GameSession,
        purchase_count: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        // Each purchase block adds 100 EXP and costs 100 premium.
        let cost_per_block = 100i32;
        let exp_per_block = 100i32;
        let count = purchase_count.clamp(0, 50);
        let total_cost = cost_per_block.saturating_mul(count);
        if character.premium < total_cost {
            let mut writer = odmo_protocol::writer::PacketWriter::new(
                odmo_protocol::opcode::game::SEASON_PASS_PURCHASE_EXP,
            );
            writer.write_u8(0);
            return Ok(vec![writer.finalize()]);
        }

        let mut state = character.season_pass.clone();
        state.current_experience = state
            .current_experience
            .saturating_add(exp_per_block * count);
        // Bump level every 1000 EXP.
        while state.current_experience >= 1000 && state.current_level < 100 {
            state.current_experience -= 1000;
            state.current_level += 1;
        }
        self.repository
            .update_season_pass(character_id, state.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_currencies(character_id, character.premium - total_cost, character.silk).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let mut writer = odmo_protocol::writer::PacketWriter::new(
            odmo_protocol::opcode::game::SEASON_PASS_PURCHASE_EXP,
        );
        writer.write_u8(1);
        writer.write_i32(state.current_level);
        writer.write_i32(state.current_experience);
        Ok(vec![writer.finalize()])
    }

    async fn handle_season_pass_mission_reward(
        &self,
        session: &GameSession,
        mission_id: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut state = character.season_pass.clone();
        if mission_id <= 0 || state.claimed_mission_ids.contains(&mission_id) {
            return Ok(Vec::new());
        }
        state.claimed_mission_ids.push(mission_id);
        self.repository
            .update_season_pass(character_id, state).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let mut writer = odmo_protocol::writer::PacketWriter::new(
            odmo_protocol::opcode::game::SEASON_PASS_MISSION_REWARD,
        );
        writer.write_i32(mission_id);
        writer.write_u8(1);
        Ok(vec![writer.finalize()])
    }

    async fn handle_season_pass_season_reward(
        &self,
        session: &GameSession,
        level: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut state = character.season_pass.clone();
        if level <= 0 || state.claimed_season_levels.contains(&level) || level > state.current_level
        {
            return Ok(Vec::new());
        }
        state.claimed_season_levels.push(level);
        self.repository
            .update_season_pass(character_id, state).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let mut writer = odmo_protocol::writer::PacketWriter::new(
            odmo_protocol::opcode::game::SEASON_PASS_SEASON_REWARD,
        );
        writer.write_i32(level);
        writer.write_u8(1);
        Ok(vec![writer.finalize()])
    }

    // ----- Channel switching ----------------------------------------------------------

    async fn handle_change_channel(
        &self,
        session: &mut GameSession,
        channel: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let target_channel = u8::try_from(channel)
            .ok()
            .filter(|ch| character.available_channels.iter().any(|entry| entry.channel == *ch));
        let Some(target_channel) = target_channel else {
            return Ok(vec![SvrSelectPortalFailurePacket { skipped: 0 }.encode()]);
        };

        let updated = match self.map_departure.change_channel(character_id, target_channel).await {
            Ok(character) => character,
            Err(GameFlowError::ChannelUnavailable(_)) => {
                return Ok(vec![SvrSelectPortalFailurePacket { skipped: 0 }.encode()]);
            }
            Err(error) => return Err(error),
        };
        self.broadcast_party_member_map_change(&updated).await;
        session.registered_map_presence = false;
        session.viewed_characters.clear();
        session.viewed_mobs.clear();
        session.viewed_drops.clear();

        Ok(vec![
            MapSwapPacket {
                address: self.game_server_address.clone(),
                port: self.game_server_port,
                map_id: i32::from(updated.map_id),
                x: updated.x,
                y: updated.y,
            }
            .encode(),
        ])
    }

    // ----- Spirit / DigiSummon --------------------------------------------------------

    async fn handle_spirit_to_digimon(
        &self,
        session: &GameSession,
        model_id: i32,
        name: String,
        npc_id: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;
        let Some(npc) = self
            .repository
            .extra_evolution_npcs().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .into_iter()
            .find(|npc| npc.npc_id == npc_id)
        else {
            return Ok(Vec::new());
        };

        let Some(recipe) = npc
            .recipes
            .iter()
            .find(|recipe| {
                recipe.exchange_type == EXTRA_EVOLUTION_ITEM_TO_DIGIMON
                    && recipe.object_id == model_id
            })
            .cloned()
        else {
            return Ok(Vec::new());
        };

        if recipe.price < 0 || character.inventory_bits < recipe.price {
            return Ok(Vec::new());
        }

        let next_slot = (1..=character.digimon_slots).find(|slot| {
            !character
                .partner_slots
                .iter()
                .any(|partner| partner.slot == *slot)
        });
        let Some(next_slot) = next_slot else {
            return Ok(Vec::new());
        };

        let original_inventory = character.inventory.clone();
        let original_bits = character.inventory_bits;
        let mut consumed_items = Vec::new();

        if !consume_item_material_groups(
            &mut character.inventory,
            recipe.way_type,
            &recipe.main_materials,
            &recipe.sub_materials,
            &mut consumed_items,
        ) {
            return Ok(Vec::new());
        }

        let remaining_bits = character.inventory_bits.saturating_sub(recipe.price).max(0);
        character.inventory_bits = remaining_bits;
        character.inventory.bits = remaining_bits;

        let new_partner = default_partner_for_type(model_id, next_slot, name.clone());
        let mut partner_slots = character.partner_slots.clone();
        partner_slots.push(new_partner.clone());

        self.repository
            .update_inventory(character_id, character.inventory.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_inventory_bits(character_id, character.inventory_bits).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_partner_roster(character_id, character.partner_current_slot, partner_slots).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let consumed_packet_items = consumed_items
            .iter()
            .map(|item| {
                (
                    item.amount.clamp(1, u8::MAX as i32) as u8,
                    item.item_id as u32,
                )
            })
            .collect();

        let _ = original_inventory;
        let _ = original_bits;

        Ok(vec![
            SpiritToDigimonResultPacket {
                digimon_id: model_id as u32,
                remaining_bits: character.inventory_bits,
                consumed_items: consumed_packet_items,
            }
            .encode(),
            LoadInventoryPacket {
                inventory: character.inventory,
                inventory_type: InventoryType::Inventory,
            }
            .encode(),
        ])
    }

    async fn handle_digi_summon_sync(
        &self,
        _session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let products = self
            .repository
            .digi_summon_products().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let result = if products.is_empty() {
            DIGI_SUMMON_NO_PRODUCTS
        } else {
            DIGI_SUMMON_SUCCESS
        };
        Ok(vec![
            DigiSummonSyncResponsePacket { result, products }.encode(),
        ])
    }

    async fn handle_digi_summon_purchase(
        &self,
        session: &GameSession,
        product_id: i32,
        ticket_slot: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;
        let products = self
            .repository
            .digi_summon_products().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        if products.is_empty() {
            return Ok(vec![
                DigiSummonPurchaseResponsePacket {
                    result: DIGI_SUMMON_NO_PRODUCTS,
                    product_id,
                    rewards: Vec::new(),
                    products,
                }
                .encode(),
            ]);
        }

        let Some(product) = products
            .iter()
            .find(|product| product.product_id == product_id)
        else {
            return Ok(vec![
                DigiSummonPurchaseResponsePacket {
                    result: DIGI_SUMMON_INVALID_PRODUCT,
                    product_id,
                    rewards: Vec::new(),
                    products,
                }
                .encode(),
            ]);
        };

        let Some((ticket_index, ticket)) =
            find_usable_digi_summon_ticket(&character.inventory, product, ticket_slot)
        else {
            return Ok(vec![
                DigiSummonPurchaseResponsePacket {
                    result: DIGI_SUMMON_NOT_ENOUGH_TICKET,
                    product_id,
                    rewards: Vec::new(),
                    products,
                }
                .encode(),
            ]);
        };

        let original_inventory = character.inventory.clone();
        let Some(_) =
            consume_inventory_item_at(&mut character.inventory, ticket_index, ticket.cost.max(0))
        else {
            return Ok(vec![
                DigiSummonPurchaseResponsePacket {
                    result: DIGI_SUMMON_NOT_ENOUGH_TICKET,
                    product_id,
                    rewards: Vec::new(),
                    products,
                }
                .encode(),
            ]);
        };

        let rewards = roll_digi_summon_rewards(product);
        for reward in &rewards {
            if !add_stackable_inventory_item(
                &mut character.inventory,
                reward.item_id,
                reward.amount.max(1),
            ) {
                character.inventory = original_inventory.clone();
                return Ok(vec![
                    DigiSummonPurchaseResponsePacket {
                        result: DIGI_SUMMON_INVENTORY_FULL,
                        product_id,
                        rewards: Vec::new(),
                        products,
                    }
                    .encode(),
                ]);
            }
        }

        self.repository
            .update_inventory(character_id, character.inventory.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            LoadInventoryPacket {
                inventory: character.inventory,
                inventory_type: InventoryType::Inventory,
            }
            .encode(),
            DigiSummonPurchaseResponsePacket {
                result: DIGI_SUMMON_SUCCESS,
                product_id,
                rewards,
                products,
            }
            .encode(),
        ])
    }

    async fn handle_digi_combine_sync(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        self.handle_combine_sync(session, false).await
    }

    async fn handle_union_combine_sync(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        self.handle_combine_sync(session, true).await
    }

    /// Emit the combine ceiling map for the gacha window. The result mirrors the
    /// summon sync convention: zero for a populated catalog, one when empty.
    async fn handle_combine_sync(
        &self,
        _session: &GameSession,
        is_union: bool,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let catalog = self.combine_catalog(is_union).await?;
        let ceiling = combine_ceiling_all(&catalog);
        let result = if catalog.rank_rows.is_empty() {
            COMBINE_SYNC_NO_CATALOG
        } else {
            COMBINE_RESULT_SUCCESS
        };
        let packet = if is_union {
            CombineSyncResponsePacket::union(result, ceiling)
        } else {
            CombineSyncResponsePacket::digi(result, ceiling)
        };
        Ok(vec![packet.encode()])
    }

    async fn handle_digi_combine(
        &self,
        session: &GameSession,
        ceiling_type: u8,
        materials: Vec<CombineItemRef>,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        self.handle_combine(session, ceiling_type, materials, false).await
    }

    async fn handle_union_combine(
        &self,
        session: &GameSession,
        ceiling_type: u8,
        materials: Vec<CombineItemRef>,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        self.handle_combine(session, ceiling_type, materials, true).await
    }

    /// Run a Digi/Union combine roll. Union shares Digi's byte-identical layouts,
    /// so both flow through here with `is_union` selecting catalog and opcode.
    ///
    /// The grid is re-validated defensively; a malformed submission rejects with
    /// no mutation. On a valid grid the submitted materials are consumed exactly,
    /// a rank is rolled by weight over the matching ceiling, and its rewards are
    /// granted. Any inventory overflow rolls the inventory back to its pre-state.
    async fn handle_combine(
        &self,
        session: &GameSession,
        ceiling_type: u8,
        materials: Vec<CombineItemRef>,
        is_union: bool,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let catalog = self.combine_catalog(is_union).await?;
        let ceiling = combine_ceiling_for_type(&catalog, ceiling_type);

        let reject = |result: u8| -> Vec<u8> {
            if is_union {
                CombineResultResponsePacket::union_result(
                    result,
                    ceiling.clone(),
                    Vec::new(),
                    Vec::new(),
                )
            } else {
                CombineResultResponsePacket::digi_result(
                    result,
                    ceiling.clone(),
                    Vec::new(),
                    Vec::new(),
                )
            }
            .encode()
        };

        if !combine_grid_is_valid(&materials) {
            return Ok(vec![reject(COMBINE_RESULT_INVALID_GRID)]);
        }

        let original_inventory = character.inventory.clone();
        if !consume_combine_materials(&mut character.inventory, &materials) {
            character.inventory = original_inventory;
            return Ok(vec![reject(COMBINE_RESULT_MISSING_MATERIAL)]);
        }

        let ranks: Vec<odmo_types::DigiCombineRank> = catalog
            .rank_rows
            .iter()
            .filter(|rank| rank.ceiling_type == ceiling_type)
            .cloned()
            .collect();
        let rewards = pick_weighted_combine_rank(&ranks)
            .map(|rank| rank.rewards)
            .unwrap_or_default();

        for reward in &rewards {
            if !add_stackable_inventory_item(
                &mut character.inventory,
                reward.item_id,
                i32::from(reward.amount.max(1)),
            ) {
                character.inventory = original_inventory;
                return Ok(vec![reject(COMBINE_RESULT_INVENTORY_FULL)]);
            }
        }

        self.repository
            .update_inventory(character_id, character.inventory.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let result = if is_union {
            CombineResultResponsePacket::union_result(
                COMBINE_RESULT_SUCCESS,
                ceiling,
                materials,
                rewards,
            )
        } else {
            CombineResultResponsePacket::digi_result(
                COMBINE_RESULT_SUCCESS,
                ceiling,
                materials,
                rewards,
            )
        };

        Ok(vec![
            LoadInventoryPacket {
                inventory: character.inventory,
                inventory_type: InventoryType::Inventory,
            }
            .encode(),
            result.encode(),
        ])
    }

    async fn handle_digi_combine_reward_claim(
        &self,
        session: &GameSession,
        ceiling_type: u8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        self.handle_combine_reward_claim(session, ceiling_type, false).await
    }

    async fn handle_union_combine_reward_claim(
        &self,
        session: &GameSession,
        ceiling_type: u8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        self.handle_combine_reward_claim(session, ceiling_type, true).await
    }

    /// Claim the reward for a resolved ceiling tier. The reward block is keyed on
    /// `ceiling_type`; a successful claim grants exactly that reward and an
    /// inventory overflow rolls back fully and rejects.
    async fn handle_combine_reward_claim(
        &self,
        session: &GameSession,
        ceiling_type: u8,
        is_union: bool,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let catalog = self.combine_catalog(is_union).await?;
        let ceiling = combine_ceiling_for_type(&catalog, ceiling_type);
        let rewards: Vec<DigiCombineReward> = catalog
            .rank_rows
            .iter()
            .filter(|rank| rank.ceiling_type == ceiling_type)
            .flat_map(|rank| rank.rewards.iter().cloned())
            .collect();

        let reward_packet = |result: u8, rewards: Vec<DigiCombineReward>| -> Vec<u8> {
            if is_union {
                CombineResultResponsePacket::union_reward(
                    result,
                    ceiling.clone(),
                    Vec::new(),
                    rewards,
                )
            } else {
                CombineResultResponsePacket::digi_reward(
                    result,
                    ceiling.clone(),
                    Vec::new(),
                    rewards,
                )
            }
            .encode()
        };

        let original_inventory = character.inventory.clone();
        for reward in &rewards {
            if !add_stackable_inventory_item(
                &mut character.inventory,
                reward.item_id,
                i32::from(reward.amount.max(1)),
            ) {
                character.inventory = original_inventory;
                return Ok(vec![reward_packet(
                    COMBINE_RESULT_INVENTORY_FULL,
                    Vec::new(),
                )]);
            }
        }

        self.repository
            .update_inventory(character_id, character.inventory.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            LoadInventoryPacket {
                inventory: character.inventory,
                inventory_type: InventoryType::Inventory,
            }
            .encode(),
            reward_packet(COMBINE_RESULT_SUCCESS, rewards),
        ])
    }

    // ----- D-Unit (Union) hacking tool slice ----------------------------------------

    /// Open the D-Unit hacking grid window. Returns the unlocked slot count and
    /// the equipped parts per slot for the current character.
    async fn handle_union_hack_open(&self, session: &GameSession) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let rows = self
            .repository
            .union_hack_slots(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let unlocked_slots = rows.len().min(u8::MAX as usize) as u8;
        let slots: Vec<UnionHackSlot> = rows
            .into_iter()
            .enumerate()
            .map(|(index, row)| UnionHackSlot {
                slot: index as u8,
                part_id: row.part_id,
                grade: row.grade,
                locked: row.locked,
            })
            .collect();

        Ok(vec![
            UnionHackOpenResponsePacket {
                result: 0,
                unlocked_slots,
                slots,
            }
            .encode(),
        ])
    }

    /// Replace the part installed in a given D-Unit slot for the current character.
    /// Returns the modified slot plus the recomputed total rating.
    async fn handle_union_hack_modify(
        &self,
        session: &GameSession,
        slot: u8,
        part_id: i32,
        grade: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;

        let updated = self
            .repository
            .update_union_hack_slot(character_id, slot, part_id, grade).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        if !updated {
            return Ok(vec![
                UnionHackModifyResponsePacket {
                    result: 1,
                    slot,
                    new_part_id: part_id,
                    new_grade: grade,
                    total_rating: 0,
                }
                .encode(),
            ]);
        }

        let rows = self
            .repository
            .union_hack_slots(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let total_rating: i32 = rows.iter().map(|row| i32::from(row.grade)).sum();

        Ok(vec![
            UnionHackModifyResponsePacket {
                result: 0,
                slot,
                new_part_id: part_id,
                new_grade: grade,
                total_rating,
            }
            .encode(),
        ])
    }

    /// Build the initial union state notification emitted on world entry so
    /// the client marks its union panel initialized before rating reward calls.
    pub async fn build_union_init_data(&self, session: &GameSession) -> Result<Vec<u8>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let _rows = self
            .repository
            .union_hack_slots(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(InitUnionDataPacket {
            words: Vec::new(),
            rows: Vec::new(),
        }
        .encode())
    }

    /// Read the Digi or Union combine catalog from the repository.
    async fn combine_catalog(&self, is_union: bool) -> Result<DigiCombineCatalog, GameFlowError> {
        if is_union {
            self.repository.union_combine_catalog().await
        } else {
            self.repository.digi_combine_catalog().await
        }
        .map_err(|error| GameFlowError::Storage(error.to_string()))
    }

    /// Emit the random box window contents from the server-side reward table.
    ///
    /// The wire list fields are not yet decoded, so the reward pool is projected
    /// onto the fixed entry shape neutrally: one entry per reward carrying its
    /// item id, amount, and weight. The leading field stays zero. This keeps the
    /// frame well-formed on the correct opcode while the field meanings remain an
    /// open item.
    async fn handle_random_box_list(
        &self,
        _session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let rewards = self
            .repository
            .random_box_rewards().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let entries = rewards
            .iter()
            .map(|reward| RandomBoxListEntry {
                a: reward.item_id,
                b: i32::from(reward.amount),
                c: reward.weight as i32,
                d: 0,
            })
            .collect();

        Ok(vec![
            RandomBoxListResponsePacket { field0: 0, entries }.encode(),
        ])
    }

    /// Roll and grant one random box reward.
    ///
    /// Exactly one reward is selected by relative weight over the server-side
    /// table and granted to the inventory. If the grant would overflow the
    /// inventory the snapshot is restored and the purchase is rejected without
    /// persisting, answering with an empty result block. On success the inventory
    /// is persisted and the granted reward is projected neutrally onto the result
    /// list pending the field-semantics decode.
    async fn handle_random_box_purchase(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let rewards = self
            .repository
            .random_box_rewards().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let empty_result = || -> Vec<u8> {
            RandomBoxPurchaseResponsePacket {
                field0: 0,
                field1: 0,
                field2: 0,
                list_a: Vec::new(),
                list_b: Vec::new(),
                summary: (0, 0),
            }
            .encode()
        };

        let Some(reward) = pick_weighted_random_box_reward(&rewards) else {
            return Ok(vec![empty_result()]);
        };

        let original_inventory = character.inventory.clone();
        if !add_stackable_inventory_item(
            &mut character.inventory,
            reward.item_id,
            i32::from(reward.amount.max(1)),
        ) {
            character.inventory = original_inventory;
            return Ok(vec![empty_result()]);
        }

        self.repository
            .update_inventory(character_id, character.inventory.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            LoadInventoryPacket {
                inventory: character.inventory,
                inventory_type: InventoryType::Inventory,
            }
            .encode(),
            RandomBoxPurchaseResponsePacket {
                field0: 0,
                field1: 0,
                field2: 0,
                list_a: vec![(reward.item_id, i32::from(reward.amount.max(1)))],
                list_b: Vec::new(),
                summary: (0, 0),
            }
            .encode(),
        ])
    }

    async fn handle_digimon_to_spirit(
        &self,
        session: &GameSession,
        slot: u8,
        validation: String,
        npc_id: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let account_id = session.account_id.ok_or(GameFlowError::Unauthenticated)?;
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let account = self
            .repository
            .account_by_id(account_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::Unauthenticated)?;
        if validation != account.email
            && account.secondary_password.as_deref() != Some(validation.as_str())
        {
            let mut writer = odmo_protocol::writer::PacketWriter::new(
                odmo_protocol::opcode::game::PARTNER_DELETE_RESPONSE,
            );
            writer.write_i32(-1);
            return Ok(vec![writer.finalize()]);
        }

        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;
        let Some(npc) = self
            .repository
            .extra_evolution_npcs().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .into_iter()
            .find(|npc| npc.npc_id == npc_id)
        else {
            return Ok(Vec::new());
        };

        if slot == 0 || slot == character.partner_current_slot {
            return Ok(Vec::new());
        }

        let Some(target_partner) = character
            .partner_slots
            .iter()
            .find(|partner| partner.slot == slot)
            .cloned()
        else {
            return Ok(Vec::new());
        };

        let Some(recipe) = npc
            .recipes
            .iter()
            .find(|recipe| {
                recipe.exchange_type == EXTRA_EVOLUTION_DIGIMON_TO_ITEM
                    && recipe.main_materials.iter().any(|material| {
                        material.material_id == target_partner.digimon_type
                            && target_partner.level as i32 >= recipe.need_material_value
                    })
            })
            .cloned()
        else {
            return Ok(Vec::new());
        };

        if recipe.price < 0 || character.inventory_bits < recipe.price {
            return Ok(Vec::new());
        }

        let original_inventory = character.inventory.clone();
        let mut consumed_items = Vec::new();
        if !consume_item_material_groups(
            &mut character.inventory,
            recipe.way_type,
            &[],
            &recipe.sub_materials,
            &mut consumed_items,
        ) {
            return Ok(Vec::new());
        }

        let remaining_bits = character.inventory_bits.saturating_sub(recipe.price).max(0);
        character.inventory_bits = remaining_bits;
        character.inventory.bits = remaining_bits;
        if !add_stackable_inventory_item(&mut character.inventory, recipe.object_id, 1) {
            character.inventory = original_inventory;
            return Ok(Vec::new());
        }

        let mut partner_slots = character.partner_slots.clone();
        partner_slots.retain(|partner| partner.slot != slot);

        self.repository
            .update_inventory(character_id, character.inventory.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_inventory_bits(character_id, character.inventory_bits).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_partner_roster(character_id, character.partner_current_slot, partner_slots).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let consumed_packet_items = consumed_items
            .iter()
            .map(|item| {
                (
                    item.amount.clamp(1, u8::MAX as i32) as u8,
                    item.item_id as u32,
                )
            })
            .collect();

        Ok(vec![
            DigimonToSpiritResultPacket {
                slot,
                remaining_bits: character.inventory_bits,
                consumed_items: consumed_packet_items,
                gained_items: vec![(1, recipe.object_id as u32)],
            }
            .encode(),
            LoadInventoryPacket {
                inventory: character.inventory,
                inventory_type: InventoryType::Inventory,
            }
            .encode(),
        ])
    }

    // ----- Account warehouse ----------------------------------------------------------

    async fn handle_load_account_warehouse(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let items = character
            .account_warehouse
            .map(|w| w.items)
            .unwrap_or_default();

        Ok(vec![CashShopWarehousePacket { items }.encode()])
    }

    async fn handle_retrieve_account_warehouse(
        &self,
        session: &GameSession,
        item_slot: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut warehouse =
            character
                .account_warehouse
                .clone()
                .unwrap_or_else(|| odmo_types::InventorySnapshot {
                    bits: 0,
                    size: 49,
                    items: Vec::new(),
                });
        let mut inventory = character.inventory.clone();

        let idx = item_slot as usize;
        if item_slot < 0 || idx >= warehouse.items.len() || warehouse.items[idx].item_id == 0 {
            return Ok(Vec::new());
        }
        let target_slot = inventory.items.iter().position(|i| i.item_id == 0);
        let Some(target_slot) = target_slot else {
            return Ok(vec![CashShopCropResponsePacket {
                result: 30322, // cash inventory limit reached
                rtime: 0,
                cash_warehouse_slot: item_slot as u16,
                slot_type: 0,
                slot_no: 0,
                item_type: 0,
                item_count: 0,
                item_rate: 0,
                item_end_time: 0,
                remain_trade_limit_time: 0,
            }
            .encode()]);
        };

        let claimed =
            std::mem::replace(&mut warehouse.items[idx], odmo_types::ItemRecord::new(0, 0));
        let item_type = claimed.item_id as u32;
        let item_count = claimed.amount as u32;
        inventory.items[target_slot] = claimed;

        self.repository
            .update_inventory(character_id, inventory).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_account_warehouse(character_id, warehouse).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![CashShopCropResponsePacket {
            result: 100, // crop completed
            rtime: 0,
            cash_warehouse_slot: item_slot as u16,
            slot_type: 0, // player inventory tab
            slot_no: target_slot as u8,
            item_type,
            item_count,
            item_rate: 100,
            item_end_time: 0,
            remain_trade_limit_time: 0,
        }
        .encode()])
    }

    // ----- Combat misc handlers --------------------------------------------------------

    async fn handle_monster_respawn_timer(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;
        let entries = self
            .repository
            .world_boss_respawns(character.map_id, character.channel)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        let rows = entries
            .into_iter()
            .map(|entry| odmo_protocol::MonsterRespawnTimerRow {
                state: entry.state,
                target_mob_type: entry.target_mob_type,
                remaining_value: (entry.respawn_at_unix - now_unix).max(0) as i32,
                source_mob_type: entry.source_mob_type,
            })
            .collect();
        Ok(vec![MonsterRespawnTimerPacket { rows }.encode()])
    }

    async fn handle_jump_booster(
        &self,
        session: &mut GameSession,
        vip: u32,
        slot: u16,
        order: u16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let fail = |result: u32| {
            Ok(vec![
                JumpBoosterResultPacket {
                    result,
                    map_id: u32::from(order),
                    x: character.x,
                    y: character.y,
                }
                .encode(),
            ])
        };

        let dest_map_id = order as i16;
        let Some((dest_x, dest_y)) = crate::jump_booster::jump_destination_coords(dest_map_id)
        else {
            return fail(3);
        };

        let mode = if vip != 0 {
            crate::map_departure::JumpBoosterMode::Vip
        } else {
            crate::map_departure::JumpBoosterMode::InventorySlot(slot)
        };
        let request = crate::map_departure::JumpBoosterRequest {
            mode,
            dest_map_id,
            dest_x,
            dest_y,
        };

        let commit = match self.map_departure.jump_booster(character_id, request).await {
            Ok(commit) => commit,
            Err(GameFlowError::JumpBoosterRejected(code)) => return fail(code),
            Err(error) => return Err(error),
        };

        self.broadcast_party_member_map_change(&commit.character)
            .await;
        session.registered_map_presence = false;
        session.viewed_characters.clear();
        session.viewed_mobs.clear();
        session.viewed_drops.clear();

        let updated = commit.character;
        let mut responses = vec![
            JumpBoosterResultPacket {
                result: 0,
                map_id: u32::from(order),
                x: updated.x,
                y: updated.y,
            }
            .encode(),
        ];
        if commit.consumed_inventory {
            responses.push(
                LoadInventoryPacket {
                    inventory: updated.inventory,
                    inventory_type: InventoryType::Inventory,
                }
                .encode(),
            );
        }
        if commit.same_map {
            responses.push(
                LocalMapSwapPacket {
                    tamer_handler: updated.general_handler as i32,
                    partner_handler: updated.partner_handler as i32,
                    x: updated.x,
                    y: updated.y,
                }
                .encode(),
            );
        } else {
            responses.push(
                MapSwapPacket {
                    address: self.game_server_address.clone(),
                    port: self.game_server_port,
                    map_id: i32::from(updated.map_id),
                    x: updated.x,
                    y: updated.y,
                }
                .encode(),
            );
        }
        Ok(responses)
    }

    async fn handle_mail_list(&self, session: &GameSession) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let now_unix = current_unix_timestamp() as u32;
        let mut responses = Vec::new();
        let expired_ids = self
            .repository
            .purge_expired_mails(character_id, now_unix).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        for mail_id in expired_ids {
            responses.push(
                RawNoticePacket {
                    opcode: game_opcode::NOTICE_16055,
                    body: RawNoticeBody::DoubleWord(mail_id),
                }
                .encode(),
            );
        }
        let mails = self
            .repository
            .list_mails_by_character(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let rows = mails.iter().map(mail_record_to_info_row).collect();
        responses.push(
            MailListPacket {
                value: 0,
                rows,
                update_view: 1,
            }
            .encode(),
        );
        Ok(responses)
    }

    async fn handle_mail_detail(
        &self,
        session: &GameSession,
        mail_id: u64,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mail = self
            .repository
            .mark_mail_read(character_id, mail_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let packet = match mail {
            Some(mail) => {
                let (field_value, items) = if mail.has_withdrawn {
                    (0, Vec::new())
                } else {
                    (
                        mail.bits,
                        mail.items
                            .iter()
                            .enumerate()
                            .map(|(idx, item)| SerializedItemRow::from_item_record(idx as u16, item))
                            .collect(),
                    )
                };
                MailDetailPacket {
                    result: 0,
                    mail_id: mail.id,
                    mail_type: mail.mail_type,
                    title: mail.message,
                    field_value,
                    items,
                }
            }
            None => MailDetailPacket {
                result: 1,
                mail_id,
                mail_type: 0,
                title: String::new(),
                field_value: 0,
                items: Vec::new(),
            },
        };
        Ok(vec![packet.encode()])
    }

    async fn handle_mail_send(
        &self,
        session: &GameSession,
        recipient: &str,
        title: &str,
        body: &str,
        money: u64,
        items: &[(u32, u16, u16)],
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut sender = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let current_bits = sender.inventory_bits.max(0) as u64;
        let trimmed_recipient = recipient.trim();
        let trimmed_title = title.trim();
        if trimmed_recipient.is_empty() || trimmed_title.is_empty() || items.len() > 3 {
            return Ok(vec![
                MailSendPacket {
                    result: 3,
                    money: current_bits,
                    refs: Vec::new(),
                }
                .encode(),
            ]);
        }

        let Some(recipient_char) = self
            .repository
            .character_by_name(trimmed_recipient).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
        else {
            return Ok(vec![
                MailSendPacket {
                    result: 1,
                    money: current_bits,
                    refs: Vec::new(),
                }
                .encode(),
            ]);
        };

        if money > current_bits {
            return Ok(vec![
                MailSendPacket {
                    result: 2,
                    money: current_bits,
                    refs: Vec::new(),
                }
                .encode(),
            ]);
        }

        let mut next_inventory = sender.inventory.clone();
        let mut refs = Vec::with_capacity(items.len());
        let mut attached_items = Vec::with_capacity(items.len());

        for &(item_id, arg_a, arg_b) in items {
            let expected_id = item_id as i32;
            let resolved = resolve_mail_send_slot(&next_inventory, expected_id, arg_a, arg_b);
            let Some((slot_idx, count)) = resolved else {
                return Ok(vec![
                    MailSendPacket {
                        result: 3,
                        money: current_bits,
                        refs: Vec::new(),
                    }
                    .encode(),
                ]);
            };

            let mut attached = next_inventory.items[slot_idx].clone();
            attached.amount = count;
            attached.sync_record();
            if consume_inventory_item_at(&mut next_inventory, slot_idx, count).is_none() {
                return Ok(vec![
                    MailSendPacket {
                        result: 3,
                        money: current_bits,
                        refs: Vec::new(),
                    }
                    .encode(),
                ]);
            }
            refs.push(ItemInfoRow {
                id: item_id,
                first_word: slot_idx as u16,
                second_word: count as u16,
            });
            attached_items.push(attached);
        }

        let remaining_bits = (sender.inventory_bits - money as i64).max(0);
        next_inventory.bits = remaining_bits;
        sender.inventory = next_inventory.clone();
        sender.inventory_bits = remaining_bits;

        self.repository
            .update_inventory(character_id, next_inventory.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_inventory_bits(character_id, remaining_bits).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let now_unix = current_unix_timestamp() as u32;
        let saved = self
            .repository
            .create_mail(MailRecord {
                id: 0,
                recipient_character_id: recipient_char.id,
                sender_name: sender.name.clone(),
                mail_type: MAIL_TYPE_PLAYER,
                is_read: false,
                has_withdrawn: false,
                title: trimmed_title.to_string(),
                message: body.to_string(),
                bits: money,
                items: attached_items,
                created_at_unix: now_unix,
                expires_at_unix: now_unix.saturating_add(30 * 86_400),
            }).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let recv_frame = MailRecvPacket {
            rows: vec![mail_record_to_info_row(&saved)],
        }
        .encode();

        let mut responses = vec![
            MailSendPacket {
                result: 0,
                money: remaining_bits as u64,
                refs,
            }
            .encode(),
            LoadInventoryPacket {
                inventory: next_inventory,
                inventory_type: InventoryType::Inventory,
            }
            .encode(),
        ];

        if recipient_char.id == character_id {
            responses.push(recv_frame);
        } else if let Some(broadcast) = &self.broadcast
            && broadcast.is_online(recipient_char.id)
        {
            let _ = broadcast.send_to(recipient_char.id, &recv_frame);
        }

        Ok(responses)
    }

    async fn handle_mail_withdraw(
        &self,
        session: &GameSession,
        mail_id: u64,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let current_bits = character.inventory_bits.max(0) as u64;
        let Some(mail) = self
            .repository
            .mail_by_id(character_id, mail_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
        else {
            return Ok(vec![
                MailWithdrawPacket {
                    value: 1,
                    gold: mail_id,
                    first_wide: 0,
                    second_wide: current_bits,
                    items: Vec::new(),
                }
                .encode(),
            ]);
        };

        if mail.has_withdrawn || (mail.bits == 0 && mail.items.is_empty()) {
            return Ok(vec![
                MailWithdrawPacket {
                    value: 1,
                    gold: mail_id,
                    first_wide: 0,
                    second_wide: current_bits,
                    items: Vec::new(),
                }
                .encode(),
            ]);
        }

        let mut next_inventory = character.inventory.clone();
        let item_assets = self
            .repository
            .item_assets().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let mut withdrawn_rows = Vec::with_capacity(mail.items.len());

        for item in &mail.items {
            if let Some(slot_idx) = place_exact_item_record(&mut next_inventory, item.clone()) {
                withdrawn_rows.push(SerializedItemRow::from_item_record(slot_idx as u16, item));
                continue;
            }
            if !record_has_custom_attrs(item) {
                let overlap = max_overlap_for_item(&item_assets, item.item_id);
                if let Some(changes) =
                    place_item_delta(&mut next_inventory, item.item_id, item.amount, overlap)
                    && let Some((slot_idx, _)) = changes.first()
                {
                    withdrawn_rows
                        .push(SerializedItemRow::from_item_record(*slot_idx as u16, item));
                    continue;
                }
            }
            return Ok(vec![
                MailWithdrawPacket {
                    value: 1,
                    gold: mail_id,
                    first_wide: 0,
                    second_wide: current_bits,
                    items: Vec::new(),
                }
                .encode(),
            ]);
        }

        let Some(withdrawn) = self
            .repository
            .withdraw_mail_attachments(character_id, mail_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
        else {
            return Ok(vec![
                MailWithdrawPacket {
                    value: 1,
                    gold: mail_id,
                    first_wide: 0,
                    second_wide: current_bits,
                    items: Vec::new(),
                }
                .encode(),
            ]);
        };

        let new_bits = character
            .inventory_bits
            .saturating_add(withdrawn.bits.min(i64::MAX as u64) as i64)
            .max(0);
        next_inventory.bits = new_bits;

        self.repository
            .update_inventory(character_id, next_inventory.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_inventory_bits(character_id, new_bits).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            MailWithdrawPacket {
                value: 0,
                gold: mail_id,
                first_wide: withdrawn.bits,
                second_wide: new_bits as u64,
                items: withdrawn_rows,
            }
            .encode(),
            LoadInventoryPacket {
                inventory: next_inventory,
                inventory_type: InventoryType::Inventory,
            }
            .encode(),
        ])
    }

    async fn handle_mail_delete(
        &self,
        session: &GameSession,
        mail_ids: &[u64],
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let (removed, failed) = self
            .repository
            .delete_mails(character_id, mail_ids).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let to_pairs = |ids: Vec<u64>| {
            ids.into_iter()
                .map(|id| (id as u32, (id >> 32) as u32))
                .collect::<Vec<_>>()
        };
        Ok(vec![
            MailDeleteResultPacket {
                first: MailDeleteRun {
                    entries: to_pairs(removed),
                },
                second: MailDeleteRun {
                    entries: to_pairs(failed),
                },
            }
            .encode(),
        ])
    }

    async fn handle_user_setting_change(
        &self,
        session: &GameSession,
        entries: &[UserSettingEntry],
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut merged = character.user_settings;
        for entry in entries {
            if let Some(existing) = merged.iter_mut().find(|item| item.prefix == entry.prefix) {
                existing.value = entry.value.clone();
            } else {
                merged.push(entry.clone());
            }
        }
        self.repository
            .update_user_settings(character_id, merged).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(Vec::new())
    }

    async fn handle_skill_level_up(
        &self,
        session: &GameSession,
        uid: u32,
        evo_unit_idx: u8,
        skill_idx: u8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        if uid != 0 && !matches_target_handler(character.partner_handler, uid) {
            return Ok(Vec::new());
        }

        let mut partner_slots = character.partner_slots.clone();
        if let Some(active) = partner_slots
            .iter_mut()
            .find(|p| p.slot == character.partner_current_slot)
            && let Some(evo) = active.evolutions.get_mut(evo_unit_idx as usize)
            && let Some(level) = evo.skill_levels.get_mut(skill_idx as usize)
        {
            let cap = evo
                .max_skill_levels
                .get(skill_idx as usize)
                .copied()
                .filter(|&max| max > 0)
                .unwrap_or(u8::MAX);
            if *level < cap {
                *level = level.saturating_add(1);
                if evo.skill_points > 0 {
                    evo.skill_points -= 1;
                }
                let new_level = *level;
                let remaining_sp = evo.skill_points;
                let digimon_type_id = active.digimon_type as u32;
                self.repository
                    .update_partner_roster(
                        character_id,
                        character.partner_current_slot,
                        partner_slots,
                    ).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                return Ok(vec![
                    DigimonSkillLevelUpPacket {
                        result: 0,
                        digimon_type_id,
                        evo_unit_idx,
                        skill_idx,
                        remaining_sp,
                        new_level,
                    }
                    .encode(),
                ]);
            }
            return Ok(Vec::new());
        }

        let mut memory_skills = character.partner_memory_skills;
        let slot = (skill_idx as usize).min(memory_skills.len() - 1);
        memory_skills[slot] = memory_skills[slot].saturating_add(1);
        self.repository
            .update_partner_memory_skills(character_id, memory_skills).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(Vec::new())
    }

    async fn handle_tamer_charge_xcrystal(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        // Refill the xgauge to its max defined by the xai snapshot.
        let max = character.xai.as_ref().map(|x| x.max_xgauge).unwrap_or(2000);
        let mut writer = odmo_protocol::writer::PacketWriter::new(
            odmo_protocol::opcode::game::TAMER_XAI_RESOURCES,
        );
        writer.write_i32(max);
        writer.write_i16(character.current_xcrystals);
        let x_gauge_notice = crate::cycle15_notices::encode_x_gauge_update(
            max.max(0) as u32,
            character.current_xcrystals.max(0) as u16,
        );
        Ok(vec![writer.finalize(), x_gauge_notice])
    }

    async fn handle_tamer_consume_xcrystal(
        &self,
        session: &GameSession,
        amount: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let new_crystals = (i32::from(character.current_xcrystals) - amount).max(0) as i16;
        let mut writer = odmo_protocol::writer::PacketWriter::new(
            odmo_protocol::opcode::game::TAMER_XAI_RESOURCES,
        );
        writer.write_i32(character.current_xgauge);
        writer.write_i16(new_crystals);
        let x_gauge_notice = crate::cycle15_notices::encode_x_gauge_update(
            character.current_xgauge.max(0) as u32,
            new_crystals.max(0) as u16,
        );
        Ok(vec![writer.finalize(), x_gauge_notice])
    }

    async fn handle_tamer_summon(
        &self,
        session: &GameSession,
        target_name: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let summoner = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let target = self
            .repository
            .character_by_name(&target_name).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let Some(target) = target else {
            return Ok(Vec::new());
        };
        if target.id == summoner.id {
            return Ok(Vec::new());
        }
        if let Some(broadcast) = &self.broadcast
            && !broadcast.is_online(target.id)
        {
            return Ok(Vec::new());
        }

        // Queue a pending summon invite instead of blindly teleporting an uninvited target.
        self.pending_summons
            .write()
            .expect("pending summons poisoned")
            .insert(target.id, (summoner.map_id, summoner.x, summoner.y));
        Ok(Vec::new())
    }

    async fn handle_tamer_summon_accept(
        &self,
        session: &mut GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let Some((dest_map_id, dest_x, dest_y)) = self
            .pending_summons
            .write()
            .expect("pending summons poisoned")
            .remove(&character_id)
        else {
            return Ok(Vec::new());
        };

        let updated = self
            .map_departure
            .depart(character_id, dest_map_id, dest_x, dest_y)
            .await?;
        self.broadcast_party_member_map_change(&updated).await;
        session.registered_map_presence = false;
        session.viewed_characters.clear();
        session.viewed_mobs.clear();
        session.viewed_drops.clear();

        Ok(vec![
            MapSwapPacket {
                address: self.game_server_address.clone(),
                port: self.game_server_port,
                map_id: i32::from(updated.map_id),
                x: updated.x,
                y: updated.y,
            }
            .encode(),
        ])
    }

    async fn handle_tamer_skill_request(
        &self,
        session: &GameSession,
        skill_idx: u32,
        target_uid: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        if skill_idx == 0 || character.current_hp <= 0 {
            return Ok(Vec::new());
        }

        const TAMER_SKILL_DS_COST: i32 = 10;
        const TAMER_SKILL_COOLDOWN_SECS: i32 = 5;
        if character.current_ds < TAMER_SKILL_DS_COST {
            return Ok(Vec::new());
        }
        let now_unix = current_unix_timestamp() as i32;
        let skill_key = (character_id, skill_idx as i32);
        if self
            .skill_cooldowns
            .read()
            .expect("skill cooldowns poisoned")
            .get(&skill_key)
            .is_some_and(|&end_ts| end_ts > now_unix)
        {
            return Ok(Vec::new());
        }

        let valid_target = target_uid == 0
            || matches_tamer_target_handler(&character, target_uid)
            || matches_target_handler(character.partner_handler, target_uid)
            || session
                .viewed_mobs
                .values()
                .any(|mob| matches_mob_handler(mob.handler, target_uid))
            || session
                .viewed_characters
                .values()
                .any(|peer| matches_tamer_target_handler(peer, target_uid));
        if !valid_target {
            return Ok(Vec::new());
        }

        let new_ds = character.current_ds.saturating_sub(TAMER_SKILL_DS_COST);
        self.repository
            .update_tamer_resources(
                character_id,
                character.current_hp,
                new_ds,
                character.current_xgauge,
            )
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.skill_cooldowns
            .write()
            .expect("skill cooldowns poisoned")
            .insert(skill_key, now_unix.saturating_add(TAMER_SKILL_COOLDOWN_SECS));

        let packet = TamerSkillSuccessPacket {
            index: skill_idx,
            arg: target_uid,
        }
        .encode();
        if let Some(broadcast) = &self.broadcast {
            let _ = broadcast.send_to_visible(
                character.map_id,
                character.channel,
                character.id,
                &packet,
            );
        }
        let mut updated = character;
        updated.current_ds = new_ds;
        Ok(vec![
            packet,
            UpdateStatusPacket { character: updated }.encode(),
        ])
    }

    async fn handle_transcendence_receive_exp(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let _ = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        Ok(vec![
            odmo_protocol::game::TranscendenceReceiveExpPacket { result: 0 }.encode(),
        ])
    }

    async fn handle_transcendence_success(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let _ = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        Ok(vec![
            odmo_protocol::game::TranscendenceSuccessPacket { result: 0 }.encode(),
        ])
    }

    async fn handle_time_charge_result(
        &self,
        _session: &GameSession,
        _charge_type: u8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        Ok(Vec::new())
    }

    async fn handle_warp_gate_dungeon(
        &self,
        _session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        Ok(Vec::new())
    }

    async fn handle_party_invite(
        &self,
        session: &GameSession,
        target_name: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let inviter_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let inviter = self
            .repository
            .character_by_id(inviter_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(inviter_id))?;

        let Some(target) = self
            .repository
            .character_by_name(&target_name).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
        else {
            return Ok(vec![
                PartyInviteResultPacket {
                    result_type: PARTY_INVITE_OFFLINE,
                    target_name,
                }
                .encode(),
            ]);
        };

        let Some(broadcast) = &self.broadcast else {
            return Ok(vec![
                PartyInviteResultPacket {
                    result_type: PARTY_INVITE_OFFLINE,
                    target_name: target.name,
                }
                .encode(),
            ]);
        };

        if !broadcast.is_online(target.id) || target.id == inviter.id {
            return Ok(vec![
                PartyInviteResultPacket {
                    result_type: PARTY_INVITE_OFFLINE,
                    target_name: target.name,
                }
                .encode(),
            ]);
        }

        {
            let mut runtime = self.party_runtime.write().expect("party runtime poisoned");
            if runtime.party_by_member.contains_key(&target.id) {
                return Ok(vec![
                    PartyInviteResultPacket {
                        result_type: PARTY_INVITE_ALREADY_IN_PARTY,
                        target_name: target.name,
                    }
                    .encode(),
                ]);
            }

            runtime.pending_invites.insert(
                target.id,
                PendingPartyInvite {
                    inviter_id: inviter.id,
                    target_id: target.id,
                },
            );
        }

        broadcast
            .send_to(
                target.id,
                &PartyInvitePacket {
                    inviter_name: inviter.name,
                }
                .encode(),
            )
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![])
    }

    async fn handle_party_invite_response(
        &self,
        session: &GameSession,
        result_type: i32,
        inviter_name: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let invitee_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let invitee = self
            .repository
            .character_by_id(invitee_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(invitee_id))?;
        let Some(inviter) = self
            .repository
            .character_by_name(&inviter_name).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
        else {
            return Ok(vec![]);
        };

        let pending = {
            let mut runtime = self.party_runtime.write().expect("party runtime poisoned");
            match runtime.pending_invites.remove(&invitee.id) {
                Some(pending)
                    if pending.inviter_id == inviter.id && pending.target_id == invitee.id =>
                {
                    Some(pending)
                }
                Some(other) => {
                    runtime.pending_invites.insert(other.target_id, other);
                    None
                }
                None => None,
            }
        };
        if pending.is_none() {
            return Ok(vec![]);
        }

        let Some(broadcast) = &self.broadcast else {
            return Ok(vec![]);
        };

        if result_type != PARTY_INVITE_ACCEPTED {
            if broadcast.is_online(inviter.id) {
                let _ = broadcast.send_to(
                    inviter.id,
                    &PartyInviteResultPacket {
                        result_type,
                        target_name: invitee.name,
                    }
                    .encode(),
                );
            }
            return Ok(vec![]);
        }

        let (party, created_new, existing_members_before_add) = {
            let mut runtime = self.party_runtime.write().expect("party runtime poisoned");
            if runtime.party_by_member.contains_key(&invitee.id) {
                drop(runtime);
                if broadcast.is_online(inviter.id) {
                    let _ = broadcast.send_to(
                        inviter.id,
                        &PartyInviteResultPacket {
                            result_type: PARTY_INVITE_ALREADY_IN_PARTY,
                            target_name: invitee.name,
                        }
                        .encode(),
                    );
                }
                return Ok(vec![]);
            }

            let existing_party_id = runtime.party_by_member.get(&inviter.id).copied();
            if let Some(party_id) = existing_party_id {
                let snapshot = {
                    let party = runtime
                        .parties
                        .get_mut(&party_id)
                        .expect("party should exist for member mapping");
                    let existing_members = party.members.to_vec();
                    party.members.push(invitee.id);
                    (party.clone(), false, existing_members)
                };
                runtime.party_by_member.insert(invitee.id, party_id);
                snapshot
            } else {
                let party_id = runtime.next_party_id;
                runtime.next_party_id = runtime.next_party_id.saturating_add(1);
                let party = PartyGroup {
                    id: party_id,
                    leader_id: inviter.id,
                    loot_type: 0,
                    rare_rate: 0,
                    disp_rare_grade: 0,
                    members: vec![inviter.id, invitee.id],
                };
                runtime.parties.insert(party_id, party.clone());
                runtime.party_by_member.insert(inviter.id, party_id);
                runtime.party_by_member.insert(invitee.id, party_id);
                (party, true, vec![inviter.id])
            }
        };

        let invitee_list_packet = self.build_party_member_list_packet(&party, invitee.id).await?;

        if broadcast.is_online(inviter.id) {
            if created_new {
                let _ = broadcast.send_to(
                    inviter.id,
                    &PartyCreatedPacket {
                        party_id: party.id,
                        loot_type: party.loot_type,
                    }
                    .encode(),
                );
            }

            let _ = broadcast.send_to(
                inviter.id,
                &PartyInviteResultPacket {
                    result_type: PARTY_INVITE_ACCEPTED,
                    target_name: invitee.name.clone(),
                }
                .encode(),
            );
        }

        let join_packet = self.build_party_join_packet(&invitee, &inviter)?;
        for member_id in existing_members_before_add {
            if member_id != invitee.id && broadcast.is_online(member_id) {
                let _ = broadcast.send_to(member_id, &join_packet);
            }
        }

        Ok(vec![invitee_list_packet])
    }

    async fn handle_party_leave(&self, session: &GameSession) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let Some(broadcast) = &self.broadcast else {
            return Ok(vec![]);
        };

        let (party_member_ids, leaving_slot, new_leader_slot, destroy_party) = {
            let mut runtime = self.party_runtime.write().expect("party runtime poisoned");
            let Some(party_id) = runtime.party_by_member.get(&character_id).copied() else {
                return Ok(vec![]);
            };
            let Some(party) = runtime.parties.get_mut(&party_id) else {
                runtime.party_by_member.remove(&character_id);
                return Ok(vec![]);
            };
            let Some(leaving_slot) = party
                .members
                .iter()
                .position(|member_id| *member_id == character_id)
            else {
                runtime.party_by_member.remove(&character_id);
                return Ok(vec![]);
            };

            let recipients = party.members.clone();
            party.members.remove(leaving_slot);

            let mut new_leader_slot = None;
            if party.leader_id == character_id
                && let Some(new_leader_id) = party.members.first().copied()
            {
                party.leader_id = new_leader_id;
                new_leader_slot = party
                    .members
                    .iter()
                    .position(|member_id| *member_id == new_leader_id)
                    .map(|slot| slot as i32);
            }

            let remaining_members = party.members.clone();
            let destroy_party = party.members.len() < 2;
            let _ = party;
            runtime.party_by_member.remove(&character_id);
            if destroy_party {
                runtime.parties.remove(&party_id);
                for member_id in &remaining_members {
                    runtime.party_by_member.remove(member_id);
                }
            }

            (
                recipients,
                leaving_slot as u8,
                new_leader_slot,
                destroy_party,
            )
        };

        let leave_packet = PartyLeavePacket {
            member_slot: leaving_slot,
        }
        .encode();
        for member_id in party_member_ids {
            if broadcast.is_online(member_id) {
                let _ = broadcast.send_to(member_id, &leave_packet);
                if !destroy_party && let Some(new_leader_slot) = new_leader_slot {
                    let _ = broadcast.send_to(
                        member_id,
                        &PartyLeaderChangedPacket { new_leader_slot }.encode(),
                    );
                }
            }
        }

        Ok(vec![])
    }

    async fn handle_party_kick(
        &self,
        session: &GameSession,
        target_name: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let requester_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let Some(target) = self
            .repository
            .character_by_name(&target_name).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
        else {
            return Ok(vec![]);
        };
        let Some(broadcast) = &self.broadcast else {
            return Ok(vec![]);
        };

        let (party_member_ids, target_slot, destroy_party) = {
            let mut runtime = self.party_runtime.write().expect("party runtime poisoned");
            let Some(party_id) = runtime.party_by_member.get(&requester_id).copied() else {
                return Ok(vec![]);
            };
            let Some(target_party_id) = runtime.party_by_member.get(&target.id).copied() else {
                return Ok(vec![]);
            };
            if party_id != target_party_id {
                return Ok(vec![]);
            }
            let Some(party) = runtime.parties.get_mut(&party_id) else {
                return Ok(vec![]);
            };
            if party.leader_id != requester_id || target.id == requester_id {
                return Ok(vec![]);
            }
            let Some(target_slot) = party
                .members
                .iter()
                .position(|member_id| *member_id == target.id)
            else {
                return Ok(vec![]);
            };
            let recipients = party.members.clone();
            party.members.remove(target_slot);

            let remaining_members = party.members.clone();
            let destroy_party = party.members.len() < 2;
            let _ = party;
            runtime.party_by_member.remove(&target.id);
            if destroy_party {
                runtime.parties.remove(&party_id);
                for member_id in &remaining_members {
                    runtime.party_by_member.remove(member_id);
                }
            }

            (recipients, target_slot as u8, destroy_party)
        };

        let kick_packet = PartyKickPacket {
            member_slot: target_slot,
        }
        .encode();
        for member_id in &party_member_ids {
            if broadcast.is_online(*member_id) {
                let _ = broadcast.send_to(*member_id, &kick_packet);
            }
        }

        let _ = destroy_party;
        Ok(vec![])
    }

    async fn handle_party_change_master(
        &self,
        session: &GameSession,
        new_leader_slot: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let requester_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let Some(broadcast) = &self.broadcast else {
            return Ok(vec![]);
        };

        let recipients = {
            let mut runtime = self.party_runtime.write().expect("party runtime poisoned");
            let Some(party_id) = runtime.party_by_member.get(&requester_id).copied() else {
                return Ok(vec![]);
            };
            let Some(party) = runtime.parties.get_mut(&party_id) else {
                return Ok(vec![]);
            };
            if party.leader_id != requester_id {
                return Ok(vec![]);
            }
            let Some(new_leader_id) = party.members.get(new_leader_slot.max(0) as usize).copied()
            else {
                return Ok(vec![]);
            };
            party.leader_id = new_leader_id;
            party.members.clone()
        };

        let packet = PartyLeaderChangedPacket { new_leader_slot }.encode();
        for member_id in recipients {
            if broadcast.is_online(member_id) {
                let _ = broadcast.send_to(member_id, &packet);
            }
        }

        Ok(vec![])
    }

    async fn handle_party_chat(
        &self,
        session: &GameSession,
        message: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        // Party chat carries the sender as text: the client matches that name against the
        // local tamer to suppress its own echo, so no handler id is on the wire.
        let mut writer =
            odmo_protocol::writer::PacketWriter::new(odmo_protocol::opcode::game::PARTY_CHAT);
        writer.write_modern_utf8_string(&character.name);
        writer.write_modern_utf8_string(&message);
        let packet = writer.finalize();

        // Broadcast to other party members through the live broadcast sink.
        let recipients = self.party_other_members(character.id).await;
        self.broadcast_party_packet(&recipients, &packet).await;

        // The sender doesn't need to receive their own message back (legacy behaviour).
        Ok(Vec::new())
    }

    async fn handle_party_dismiss(&self, session: &GameSession) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let Some((party_id, _slot)) = self.party_context_for_member(character_id).await else {
            return Ok(Vec::new());
        };

        // Only the current party leader can dismiss (even after leader transfer).
        if party_id.leader_id != character_id {
            return Ok(Vec::new());
        }

        // Send PartyLeavePacket to every member and tear down the party state.
        let recipients: Vec<u64> = {
            // `party_id` is actually a `PartyGroup` since the helper returns the group.
            party_id.members.clone()
        };
        for (idx, member_id) in recipients.iter().enumerate() {
            let leave = PartyLeavePacket {
                member_slot: idx as u8,
            }
            .encode();
            self.broadcast_party_packet(&[*member_id], &leave).await;
        }

        // Drop the party from the runtime.
        let mut runtime = self.party_runtime.write().expect("party runtime poisoned");
        if let Some(party) = runtime.parties.remove(&party_id.id) {
            for member_id in &party.members {
                runtime.party_by_member.remove(member_id);
            }
        }
        Ok(Vec::new())
    }

    async fn handle_party_change_loot(
        &self,
        session: &GameSession,
        loot_type: i32,
        rare_type: u8,
        disp_rare_grade: u8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let requester_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let Some(broadcast) = &self.broadcast else {
            return Ok(vec![]);
        };

        let recipients = {
            let mut runtime = self.party_runtime.write().expect("party runtime poisoned");
            let Some(party_id) = runtime.party_by_member.get(&requester_id).copied() else {
                return Ok(vec![]);
            };
            let Some(party) = runtime.parties.get_mut(&party_id) else {
                return Ok(vec![]);
            };
            if party.leader_id != requester_id {
                return Ok(vec![]);
            }
            party.loot_type = loot_type.max(0) as u32;
            party.rare_rate = rare_type;
            party.disp_rare_grade = disp_rare_grade;
            party.members.clone()
        };

        let packet = PartyChangeLootTypePacket {
            loot_type,
            rare_type,
            disp_rare_grade,
        }
        .encode();
        for member_id in recipients {
            if broadcast.is_online(member_id) {
                let _ = broadcast.send_to(member_id, &packet);
            }
        }

        Ok(vec![])
    }

    pub async fn handle_disconnect(&self, session: &GameSession) -> Result<(), GameFlowError> {
        let Some(character_id) = session.character_id else {
            return Ok(());
        };

        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        if session.registered_map_presence {
            self.portal_bridge
                .remove_map_presence(character.map_id, character.channel, character.id)
                .await
                .map_err(|error| GameFlowError::PortalBridge(error.to_string()))?;
        }

        let _ = self.handle_trade_cancel(session).await;
        {
            let mut trade = self.trade_runtime.write().expect("trade runtime poisoned");
            trade
                .pending_requests
                .retain(|&inviter, &mut target| inviter != character_id && target != character_id);
        }
        let _ = self.handle_party_recruit_withdraw(session).await;

        self.broadcast_party_member_disconnected(character_id).await;

        if let Some(broadcast) = &self.broadcast {
            let buddy_off = crate::cycle16_notices::encode_buddy_off(
                &odmo_protocol::game::BuddyOffPacket {
                    name: character.name.clone(),
                },
            );
            for friend in &character.friends {
                if let Ok(Some(friend_char)) = self.repository.character_by_name(&friend.name).await
                    && friend_char.id != character_id
                    && broadcast.is_online(friend_char.id)
                {
                    let _ = broadcast.send_to(friend_char.id, &buddy_off);
                }
            }
        }

        let mut runtime = self.party_runtime.write().expect("party runtime poisoned");
        runtime.pending_invites.retain(|_, invite| {
            invite.inviter_id != character_id && invite.target_id != character_id
        });
        if let Some(party_id) = runtime.party_by_member.remove(&character_id)
            && let Some(party) = runtime.parties.get_mut(&party_id)
        {
            party.members.retain(|member_id| *member_id != character_id);
            if party.leader_id == character_id
                && let Some(new_leader) = party.members.first().copied()
            {
                party.leader_id = new_leader;
            }
            if party.members.len() < 2 {
                let members_to_clear = party.members.clone();
                runtime.parties.remove(&party_id);
                for member_id in members_to_clear {
                    runtime.party_by_member.remove(&member_id);
                }
            }
        }

        Ok(())
    }

    async fn build_party_member_list_packet(
        &self,
        party: &PartyGroup,
        receiver_id: u64,
    ) -> Result<Vec<u8>, GameFlowError> {
        let receiver = self
            .repository
            .character_by_id(receiver_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(receiver_id))?;
        let my_slot = party
            .members
            .iter()
            .position(|member_id| *member_id == receiver_id)
            .map(|index| index as i32)
            .ok_or_else(|| GameFlowError::Storage("receiver not found in party".to_string()))?;
        let leader_slot = party
            .members
            .iter()
            .position(|member_id| *member_id == party.leader_id)
            .map(|index| index as i32)
            .unwrap_or(0);

        let mut members = Vec::new();
        for (index, member_id) in party.members.iter().enumerate() {
            if *member_id == receiver_id {
                continue;
            }
            let member = self
                .repository
                .character_by_id(*member_id).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?
                .ok_or(GameFlowError::CharacterNotFound(*member_id))?;
            members.push(PartyMemberListEntry {
                party_slot: index as i32,
                character: self.party_visible_character(&receiver, &member),
            });
        }

        Ok(PartyMemberListPacket {
            party_id: party.id,
            my_slot,
            leader_slot,
            loot_type: party.loot_type.min(u8::MAX as u32) as u8,
            rare_rate: party.rare_rate,
            disp_rare_grade: party.disp_rare_grade,
            members,
        }
        .encode())
    }

    fn build_party_join_packet(
        &self,
        joined_member: &odmo_types::CharacterSummary,
        viewer: &odmo_types::CharacterSummary,
    ) -> Result<Vec<u8>, GameFlowError> {
        let runtime = self.party_runtime.read().expect("party runtime poisoned");
        let Some(party_id) = runtime.party_by_member.get(&joined_member.id).copied() else {
            return Err(GameFlowError::Storage(
                "joined member is not mapped to a party".to_string(),
            ));
        };
        let Some(party) = runtime.parties.get(&party_id) else {
            return Err(GameFlowError::Storage(
                "party mapping exists without party".to_string(),
            ));
        };
        let Some(slot) = party
            .members
            .iter()
            .position(|member_id| *member_id == joined_member.id)
        else {
            return Err(GameFlowError::Storage(
                "joined member missing from party".to_string(),
            ));
        };
        Ok(PartyJoinPacket {
            member: PartyMemberListEntry {
                party_slot: slot as i32,
                character: self.party_visible_character(viewer, joined_member),
            },
        }
        .encode())
    }

    fn party_visible_character(
        &self,
        viewer: &odmo_types::CharacterSummary,
        member: &odmo_types::CharacterSummary,
    ) -> odmo_types::CharacterSummary {
        let mut visible = member.clone();
        if viewer.map_id != member.map_id || viewer.channel != member.channel {
            visible.general_handler = 0;
            visible.partner_handler = 0;
        }
        visible
    }

    async fn party_context_for_member(&self, character_id: u64) -> Option<(PartyGroup, usize)> {
        let runtime = self.party_runtime.read().expect("party runtime poisoned");
        let party_id = runtime.party_by_member.get(&character_id).copied()?;
        let party = runtime.parties.get(&party_id)?.clone();
        let slot = party
            .members
            .iter()
            .position(|member_id| *member_id == character_id)?;
        Some((party, slot))
    }

    async fn party_other_members(&self, character_id: u64) -> Vec<u64> {
        self.party_context_for_member(character_id).await
            .map(|(party, _)| {
                party
                    .members
                    .into_iter()
                    .filter(|member_id| *member_id != character_id)
                    .collect()
            })
            .unwrap_or_default()
    }

    async fn broadcast_party_packet(&self, recipients: &[u64], packet: &[u8]) {
        let Some(broadcast) = &self.broadcast else {
            return;
        };
        for member_id in recipients {
            if broadcast.is_online(*member_id) {
                let _ = broadcast.send_to(*member_id, packet);
            }
        }
    }

    async fn broadcast_party_member_info(&self, character: &odmo_types::CharacterSummary) {
        let Some((_, slot)) = self.party_context_for_member(character.id).await else {
            return;
        };
        let packet = PartyMemberInfoPacket {
            member_slot: slot as u8,
            digimon_type: character.partner_current_type,
            tamer_hp: character.current_hp,
            tamer_max_hp: character.hp,
            tamer_ds: character.current_ds,
            tamer_max_ds: character.ds,
            digimon_hp: character.partner_current_hp,
            digimon_max_hp: character.partner_hp,
            digimon_ds: character.partner_current_ds,
            digimon_max_ds: character.partner_ds,
            tamer_level: u16::from(character.level),
            digimon_level: u16::from(character.partner_level),
        }
        .encode();
        let recipients = self.party_other_members(character.id).await;
        self.broadcast_party_packet(&recipients, &packet).await;
    }

    async fn broadcast_party_member_position(&self, character: &odmo_types::CharacterSummary) {
        let Some((_, slot)) = self.party_context_for_member(character.id).await else {
            return;
        };
        let packet = PartyMemberPositionPacket {
            member_slot: slot as u8,
            tamer_x: character.x,
            tamer_y: character.y,
            digimon_x: character.partner_x,
            digimon_y: character.partner_y,
        }
        .encode();
        let recipients = self.party_other_members(character.id).await;
        self.broadcast_party_packet(&recipients, &packet).await;
    }

    async fn broadcast_party_member_map_change(&self, character: &odmo_types::CharacterSummary) {
        let Some((_, slot)) = self.party_context_for_member(character.id).await else {
            return;
        };
        let recipients = self.party_other_members(character.id).await;
        let Some(broadcast) = &self.broadcast else {
            return;
        };

        for member_id in recipients {
            if !broadcast.is_online(member_id) {
                continue;
            }
            let viewer = match self.repository.character_by_id(member_id).await {
                Ok(Some(viewer)) => viewer,
                Ok(None) => continue,
                Err(error) => {
                    tracing::warn!(
                        member_id,
                        "failed to load party member for map-change broadcast: {error:#}"
                    );
                    continue;
                }
            };
            let packet = self.party_member_map_change_packet_for_viewer(&viewer, character, slot).await;
            let _ = broadcast.send_to(member_id, &packet);
        }
    }

    async fn broadcast_party_member_digimon_change(&self, character: &odmo_types::CharacterSummary) {
        let Some((_, slot)) = self.party_context_for_member(character.id).await else {
            return;
        };
        let packet = odmo_protocol::PartyMemberDigimonChangePacket {
            member_slot: slot as u8,
            digimon_type: character.partner_current_type,
            digimon_name: character.partner_name.clone(),
            digimon_hp: character.partner_current_hp.clamp(0, u16::MAX as i32) as u16,
            digimon_max_hp: character.partner_hp.clamp(0, u16::MAX as i32) as u16,
            digimon_ds: character.partner_current_ds.clamp(0, u16::MAX as i32) as u16,
            digimon_max_ds: character.partner_ds.clamp(0, u16::MAX as i32) as u16,
        }
        .encode();
        let recipients = self.party_other_members(character.id).await;
        self.broadcast_party_packet(&recipients, &packet).await;
    }

    async fn broadcast_party_member_buff_change(
        &self,
        character: &odmo_types::CharacterSummary,
        active_buffs: &[odmo_types::ActiveBuffSnapshot],
    ) {
        let Some((_, slot)) = self.party_context_for_member(character.id).await else {
            return;
        };
        let packet = PartyMemberBuffChangePacket {
            member_slot: slot as u8,
            buffs: active_buffs
                .iter()
                .map(|buff| PartyMemberBuffEntry {
                    status: 1,
                    buff_code: buff.buff_id,
                })
                .collect(),
        }
        .encode();
        let recipients = self.party_other_members(character.id).await;
        self.broadcast_party_packet(&recipients, &packet).await;
    }

    async fn broadcast_party_member_disconnected(&self, character_id: u64) {
        let Some((_, slot)) = self.party_context_for_member(character_id).await else {
            return;
        };
        let packet = PartyMemberDisconnectedPacket {
            member_slot: slot as i32,
        }
        .encode();
        let recipients = self.party_other_members(character_id).await;
        self.broadcast_party_packet(&recipients, &packet).await;
    }

    async fn party_member_map_change_packet_for_viewer(
        &self,
        viewer: &odmo_types::CharacterSummary,
        member: &odmo_types::CharacterSummary,
        member_slot: usize,
    ) -> Vec<u8> {
        let same_map = viewer.map_id == member.map_id && viewer.channel == member.channel;
        PartyMemberMapChangePacket {
            member_slot: member_slot as u8,
            map_id: i32::from(member.map_id),
            channel: i32::from(member.channel),
            tamer_handler: if same_map { member.general_handler } else { 0 },
            digimon_handler: if same_map { member.partner_handler } else { 0 },
        }
        .encode()
    }

    /// Handle a partner attack or partner skill against a target. The target is currently
    /// always a mob (PvP and event paths are not yet ported). The HP transition is calculated
    /// server-side and the resulting hit/miss/kill packet is broadcast to every player who
    /// shares visibility with the attacker.
    async fn handle_set_target(
        &self,
        session: &GameSession,
        target_handler: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        if let Some(mob) = self.resolve_target_mob(session, &character, target_handler).await {
            return Ok(vec![
                GameTargetInfoPacket {
                    target_handler,
                    flag: combat_hp_rate(mob.current_hp, mob.max_hp),
                    owner_uid: 0,
                    expire_ts: 0,
                    created_ts: 0,
                }
                .encode(),
            ]);
        }

        if matches_target_handler(character.partner_handler, target_handler) {
            return Ok(vec![
                GameTargetInfoPacket {
                    target_handler,
                    flag: combat_hp_rate(character.partner_current_hp, character.partner_hp),
                    owner_uid: character.general_handler,
                    expire_ts: 0,
                    created_ts: 0,
                }
                .encode(),
            ]);
        }

        if matches_tamer_target_handler(&character, target_handler) {
            return Ok(vec![
                GameTargetInfoPacket {
                    target_handler,
                    flag: combat_hp_rate(character.current_hp, character.hp),
                    owner_uid: 0,
                    expire_ts: 0,
                    created_ts: 0,
                }
                .encode(),
            ]);
        }

        Ok(Vec::new())
    }

    async fn resolve_target_mob(
        &self,
        session: &GameSession,
        character: &odmo_types::CharacterSummary,
        target_handler: u32,
    ) -> Option<odmo_types::MobSummary> {
        let viewed = session
            .viewed_mobs
            .values()
            .find(|mob| matches_mob_handler(mob.handler, target_handler))
            .cloned()?;

        if let Ok(map_mobs) = self
            .repository
            .mobs_by_map(character.map_id, character.channel).await
            && let Some(fresh) = map_mobs.into_iter().find(|mob| mob.id == viewed.id)
        {
            return Some(fresh);
        }

        Some(viewed)
    }

    async fn handle_partner_combat(
        &self,
        session: &mut GameSession,
        character: &odmo_types::CharacterSummary,
        target_handler: u32,
        skill_slot: Option<u8>,
        memory_skill_code: Option<u32>,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let attacker_handler = character.partner_handler;
        if character.partner_current_hp <= 0 {
            if let Some(slot) = skill_slot {
                return Ok(vec![
                    PartnerSkillErrorPacket {
                        attacker_handler,
                        parameter: 2,
                        value: slot,
                        value2: 0,
                        context: target_handler as i32,
                    }
                    .encode(),
                ]);
            }
            return Ok(vec![
                MissHitPacket {
                    attacker_handler,
                    target_handler,
                }
                .encode(),
            ]);
        }
        let Some(mob) = self.resolve_target_mob(session, character, target_handler).await else {
            // Target left visibility window or never existed; respond with miss/skill error
            // to keep the client consistent without crashing the runtime.
            if let Some(slot) = skill_slot {
                return Ok(vec![
                    PartnerSkillErrorPacket {
                        attacker_handler,
                        parameter: 2,
                        value: slot,
                        value2: 0,
                        context: target_handler as i32,
                    }
                    .encode(),
                ]);
            }
            return Ok(vec![
                MissHitPacket {
                    attacker_handler,
                    target_handler,
                }
                .encode(),
            ]);
        };

        if mob.current_hp <= 0 {
            return Ok(vec![
                MissHitPacket {
                    attacker_handler,
                    target_handler,
                }
                .encode(),
            ]);
        }

        let damage = compute_partner_damage(character, &mob, skill_slot);
        let hp_after = i64::from(mob.current_hp).saturating_sub(i64::from(damage)).max(0);
        let new_hp = hp_after as i32;
        let lethal = new_hp == 0;
        let hp_rate = combat_hp_rate(new_hp, mob.max_hp);
        let wire_target = if target_handler != 0 {
            target_handler
        } else {
            mob.handler
        };

        self.repository
            .update_mob_hp(mob.map_id, mob.channel, mob.handler, new_hp).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        if lethal {
            session.viewed_mobs.remove(&mob.id);
        } else if let Some(viewed) = session.viewed_mobs.get_mut(&mob.id) {
            viewed.current_hp = new_hp;
        }

        let mut session_packets: Vec<Vec<u8>> = Vec::new();
        let mut broadcast_packets: Vec<Vec<u8>> = Vec::new();

        if let Some(skill_code) = memory_skill_code {
            if lethal {
                let kill = KillOnSkillPacket {
                    attacker_handler,
                    target_handler: wire_target,
                    skill_slot: skill_code,
                    final_damage: damage,
                }
                .encode();
                session_packets.push(kill.clone());
                broadcast_packets.push(kill);
            } else {
                let battle_on = GameBattleOnPacket {
                    handler_id: attacker_handler,
                }
                .encode();
                session_packets.push(battle_on.clone());
                broadcast_packets.push(battle_on);

                let skill_hit = SkillApplyAroundPacket {
                    body: SkillApplyAroundBody::StatUpdate {
                        caster: attacker_handler,
                        target: wire_target,
                        skill_id: skill_code,
                        caster_flag: Some(combat_hp_rate(
                            character.partner_current_hp,
                            character.partner_hp,
                        )),
                        target_hp_rate: hp_rate,
                        caster_stats: Vec::new(),
                        target_stats: vec![SkillStatRow {
                            value: damage,
                            extra: 0,
                            stat: 4,
                        }],
                    },
                }
                .encode();
                session_packets.push(skill_hit.clone());
                broadcast_packets.push(skill_hit);
            }
        } else if let Some(slot) = skill_slot {
            if lethal {
                let kill = KillOnSkillPacket {
                    attacker_handler,
                    target_handler: wire_target,
                    skill_slot: u32::from(slot),
                    final_damage: damage,
                }
                .encode();
                session_packets.push(kill.clone());
                broadcast_packets.push(kill);
            } else {
                let battle_on = GameBattleOnPacket {
                    handler_id: attacker_handler,
                }
                .encode();
                session_packets.push(battle_on.clone());
                broadcast_packets.push(battle_on);

                let skill_hit = SkillApplyAroundPacket {
                    body: SkillApplyAroundBody::Melee {
                        caster: attacker_handler,
                        target: wire_target,
                        skill_id: u32::from(slot),
                        flag: combat_hp_rate(character.partner_current_hp, character.partner_hp),
                        caster_block: Some([0u8; 40]),
                        target_hp_rate: hp_rate,
                        caster_stats: Vec::new(),
                        target_stats: vec![SkillStatRow {
                            value: damage,
                            extra: 0,
                            stat: 4,
                        }],
                        tail: 0,
                    },
                }
                .encode();
                session_packets.push(skill_hit.clone());
                broadcast_packets.push(skill_hit);

                let rate_update = GameHpRatePacket {
                    handler_id: wire_target,
                    rate: hp_rate,
                }
                .encode();
                session_packets.push(rate_update.clone());
                broadcast_packets.push(rate_update);
            }
        } else if lethal {
            let kill = KillOnHitPacket {
                attacker_handler,
                target_handler: wire_target,
                final_damage: damage,
                hit_type: HitType::Normal,
            }
            .encode();
            session_packets.push(kill.clone());
            broadcast_packets.push(kill);
        } else {
            let battle_on = GameBattleOnPacket {
                handler_id: attacker_handler,
            }
            .encode();
            session_packets.push(battle_on.clone());
            broadcast_packets.push(battle_on);

            let hit = HitPacket {
                attacker_handler,
                target_handler: wire_target,
                final_damage: damage,
                hp_before_hit: i64::from(mob.max_hp),
                hp_after_hit: i64::from(new_hp),
                hit_type: HitType::Normal,
            }
            .encode();
            session_packets.push(hit.clone());
            broadcast_packets.push(hit);
        }

        if lethal {
            let battle_off = GameBattleOffPacket {
                handler_id: attacker_handler,
            }
            .encode();
            session_packets.push(battle_off.clone());
            broadcast_packets.push(battle_off);

            let tamer_gain = (i64::from(mob.level.max(1)) * 25).max(50);
            let partner_gain = (i64::from(mob.level.max(1)) * 50).max(100);
            let skill_exp_gain = (u32::from(mob.level.max(1)) * 5).max(10);

            let (new_tamer_level, new_tamer_exp, tamer_leveled) =
                apply_level_gain(character.level, character.current_experience, tamer_gain);
            let (new_partner_level, new_partner_exp, partner_leveled) = apply_level_gain(
                character.partner_level,
                character.partner_current_experience,
                partner_gain,
            );

            self.repository
                .update_character_experience(
                    character.id,
                    new_tamer_level,
                    new_tamer_exp,
                    new_partner_level,
                    new_partner_exp,
                ).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;

            session_packets.push(
                ReceiveExpPacket {
                    tamer_bonus_x100: 0,
                    tamer_base_x100: tamer_gain.saturating_mul(100),
                    tamer_total_x100: new_tamer_exp.saturating_mul(100),
                    partner_handle: attacker_handler,
                    partner_bonus_x100: 0,
                    partner_base_x100: partner_gain.saturating_mul(100),
                    partner_total_x100: new_partner_exp.saturating_mul(100),
                    skill_exp: skill_exp_gain,
                }
                .encode(),
            );

            if tamer_leveled {
                let level_up = LevelUpPacket {
                    handler: character.general_handler,
                    level: new_tamer_level,
                }
                .encode();
                session_packets.push(level_up.clone());
                broadcast_packets.push(level_up);
            }
            if partner_leveled {
                let level_up = LevelUpPacket {
                    handler: attacker_handler,
                    level: new_partner_level,
                }
                .encode();
                session_packets.push(level_up.clone());
                broadcast_packets.push(level_up);
            }

            let now = current_unix_timestamp();
            let bits_amount = (i32::from(mob.level.max(1)) * 10).max(50);
            let viewer_handler = if character.general_handler != 0 {
                character.general_handler
            } else {
                character.id.min(u32::MAX as u64) as u32
            };
            let kill_drops = [
                odmo_types::DropSummary {
                    map_id: mob.map_id,
                    channel: mob.channel,
                    owner_id: character.id,
                    owner_handler: character.general_handler,
                    item_id: 90_600,
                    amount: bits_amount,
                    x: mob.x + 25,
                    y: mob.y + 15,
                    owner_expires_at_unix: now + 120,
                    expires_at_unix: now + 300,
                    bits_drop: true,
                    ..odmo_types::DropSummary::default()
                },
                odmo_types::DropSummary {
                    map_id: mob.map_id,
                    channel: mob.channel,
                    owner_id: character.id,
                    owner_handler: character.general_handler,
                    item_id: 5101,
                    amount: 1,
                    x: mob.x - 25,
                    y: mob.y - 15,
                    owner_expires_at_unix: now + 120,
                    expires_at_unix: now + 300,
                    bits_drop: false,
                    ..odmo_types::DropSummary::default()
                },
            ];

            for candidate in kill_drops {
                let spawned = self
                    .repository
                    .spawn_drop(candidate).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                session.viewed_drops.insert(spawned.id, spawned.clone());
                let drop_packet = LoadDropsPacket {
                    drop: spawned,
                    viewer_handler,
                }
                .encode();
                session_packets.push(drop_packet.clone());
                broadcast_packets.push(drop_packet);
            }
        }

        // Notify other visible players via the live broadcast sink. Cross-session
        // propagation goes through the same channel as the existing partner-switch path.
        if let Some(broadcast) = &self.broadcast {
            for packet in &broadcast_packets {
                let _ = broadcast.send_to_visible(
                    character.map_id,
                    character.channel,
                    character.id,
                    packet,
                );
            }
        }

        Ok(session_packets)
    }

    // ----- Tamer state slice ---------------------------------------------------------

    async fn handle_set_title(
        &self,
        session: &GameSession,
        title_id: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        // Persist the new title id. Negative values are treated as 0 (no title).
        let new_title = title_id.max(0) as u16;
        self.repository
            .update_current_title(character_id, new_title).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let packet = UpdateCurrentTitlePacket {
            handler: character.general_handler,
            title_id,
        }
        .encode();

        // Broadcast to peers so other players see the new title above the tamer.
        if let Some(broadcast) = &self.broadcast {
            let _ = broadcast.send_to_visible(
                character.map_id,
                character.channel,
                character.id,
                &packet,
            );
        }

        Ok(vec![packet])
    }

    async fn handle_change_tamer_model(
        &self,
        session: &GameSession,
        model_id: i32,
        inven_slot: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        // Validate the new model id against the known tamer model range
        // (legacy uses 80_000-89_999 for tamer models).
        if !(80_000..=89_999).contains(&model_id) {
            return Ok(Vec::new());
        }

        self.repository
            .update_tamer_model(character_id, model_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let packet = ChangeTamerModelPacket {
            new_model: model_id,
            item_slot: inven_slot as i16,
        }
        .encode();

        if let Some(broadcast) = &self.broadcast {
            let _ = broadcast.send_to_visible(
                character.map_id,
                character.channel,
                character.id,
                &packet,
            );
        }

        Ok(vec![packet])
    }

    async fn handle_tamer_name_change(
        &self,
        session: &GameSession,
        new_name: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        // Reject empty or oversized names. Legacy limits names to 16 characters.
        let trimmed = new_name.trim();
        if trimmed.is_empty() || trimmed.len() > 16 {
            return Ok(vec![TamerChangeNamePacket::Rejected { result: 1 }.encode()]);
        }

        // Reject duplicates.
        let conflict = self
            .repository
            .character_by_name(trimmed).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        if let Some(other) = conflict
            && other.id != character.id
        {
            return Ok(vec![TamerChangeNamePacket::Rejected { result: 1 }.encode()]);
        }

        let previous_name = character.name.clone();
        let new_name_string = trimmed.to_string();
        self.repository
            .update_tamer_name(character_id, &new_name_string).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let packet = TamerChangeNamePacket::Applied {
            item_slot: -1,
            name: new_name_string.clone(),
        }
        .encode();

        // Viewers nearby need the previous name, because they still hold the old
        // object handle; only the requester receives the applied form.
        if let Some(broadcast) = &self.broadcast {
            let nearby = TamerChangeNamePacket::Nearby {
                previous: previous_name,
                next: new_name_string,
            }
            .encode();
            let _ = broadcast.send_to_visible(
                character.map_id,
                character.channel,
                character.id,
                &nearby,
            );
        }

        Ok(vec![packet])
    }

    async fn handle_region_unlock(
        &self,
        session: &GameSession,
        region_idx: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        if !(0..319).contains(&character.map_id) || !(0..7).contains(&region_idx) {
            return Ok(Vec::new());
        }

        self.repository
            .update_character_map_region_bit(
                character_id,
                character.map_id,
                region_idx as u8,
                true,
            ).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(Vec::new())
    }

    // ----- Quest & NPC shop slices ---------------------------------------------------

    async fn handle_npc_purchase(
        &self,
        session: &GameSession,
        npc_id: i32,
        shop_slot: i32,
        purchase_count: u16,
        item_index: Option<u16>,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let shop = self
            .repository
            .shop_by_npc(npc_id, character.map_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::Storage(format!(
                "NPC shop {npc_id} not found on map {}",
                character.map_id
            )))?;

        let current_bits = effective_inventory_bits(&character);
        if purchase_count == 0 {
            return Ok(vec![NpcPurchaseResultPacket::failure(current_bits).encode()]);
        }

        let Some(npc_item) = resolve_shop_item(&shop, shop_slot, item_index) else {
            return Ok(vec![NpcPurchaseResultPacket::failure(current_bits).encode()]);
        };

        let qty = i32::from(purchase_count);
        let Some(total_cost_i32) = npc_item.buy_price.checked_mul(qty) else {
            return Ok(vec![NpcPurchaseResultPacket::failure(current_bits).encode()]);
        };
        let total_cost = i64::from(total_cost_i32.max(0));

        if shop.shop_type != 14 && current_bits < total_cost {
            return Ok(vec![NpcPurchaseResultPacket::failure(current_bits).encode()]);
        }

        let mut next_inventory = character.inventory.clone();
        if shop.shop_type == 14 && npc_item.barter_item_id > 0 && npc_item.barter_count > 0 {
            let need = npc_item.barter_count.saturating_mul(qty);
            if !consume_item_across_inventory(&mut next_inventory, npc_item.barter_item_id, need) {
                return Ok(vec![NpcPurchaseResultPacket::failure(current_bits).encode()]);
            }
        }

        let item_assets = self
            .repository
            .item_assets().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let max_overlap = max_overlap_for_item(&item_assets, npc_item.item_id);
        let Some(placed_slots) = place_item_delta(&mut next_inventory, npc_item.item_id, qty, max_overlap)
        else {
            return Ok(vec![NpcPurchaseResultPacket::failure(current_bits).encode()]);
        };

        let new_bits = if shop.shop_type == 14 {
            current_bits
        } else {
            current_bits - total_cost
        };
        character.inventory = next_inventory;
        sync_bits_and_inventory(&*self.repository, &mut character, new_bits).await?;

        let rows = placed_slots
            .into_iter()
            .filter_map(|(slot_idx, record)| {
                u8::try_from(slot_idx).ok().map(|inven_slot| NpcPurchaseRow {
                    inven_slot,
                    item_id: record.item_id.max(0) as u32,
                    total_stack: record.amount.clamp(0, u16::MAX as i32) as u16,
                    rate: record.record[6],
                    limited: record.record[8],
                })
            })
            .collect();

        Ok(vec![
            NpcPurchaseResultPacket {
                remaining_bits: new_bits,
                items: rows,
            }
            .encode(),
        ])
    }

    async fn handle_npc_sell(
        &self,
        session: &GameSession,
        npc_id: i32,
        item_slot: u8,
        sell_amount: u16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let shop = self
            .repository
            .shop_by_npc(npc_id, character.map_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let item_assets = self
            .repository
            .item_assets().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let slot_idx = usize::from(item_slot);
        let Some(existing) = character.inventory.items.get(slot_idx) else {
            return Ok(Vec::new());
        };
        if existing.item_id <= 0 || existing.amount < i32::from(sell_amount) || sell_amount == 0 {
            return Ok(Vec::new());
        }

        let unit_price =
            resolve_sell_unit_price(shop.as_ref(), &item_assets, existing.item_id, false);
        let mut repurchase_log = character.npc_repurchase_log.clone();
        let Some((earned, rem_item_id, rem_stack)) = apply_sell_delta(
            &mut character.inventory,
            Some(&mut repurchase_log),
            slot_idx,
            sell_amount,
            unit_price,
        ) else {
            return Ok(Vec::new());
        };

        let new_bits = effective_inventory_bits(&character).saturating_add(earned);
        character.npc_repurchase_log = repurchase_log.clone();
        sync_bits_and_inventory(&*self.repository, &mut character, new_bits).await?;
        self.repository
            .update_npc_repurchase_log(character_id, repurchase_log).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            NpcSellResultPacket {
                remaining_bits: new_bits,
                rows: vec![NpcSellRow {
                    inven_slot: item_slot,
                    item_id: rem_item_id,
                    stack: rem_stack,
                }],
            }
            .encode(),
        ])
    }

    async fn handle_npc_multi_sell(
        &self,
        session: &GameSession,
        npc_id: i32,
        entries: Vec<MultiSellEntry>,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let shop = self
            .repository
            .shop_by_npc(npc_id, character.map_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let item_assets = self
            .repository
            .item_assets().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let mut next_inventory = character.inventory.clone();
        let mut next_log = character.npc_repurchase_log.clone();
        let mut total_earned = 0i64;
        let mut sold_slots = Vec::with_capacity(entries.len());

        for entry in entries {
            let slot_idx = usize::from(entry.slot);
            let Some(existing) = next_inventory.items.get(slot_idx) else {
                return Ok(Vec::new());
            };
            if existing.item_id <= 0
                || (entry.item_id != 0 && existing.item_id.max(0) as u32 != entry.item_id)
            {
                return Ok(Vec::new());
            }

            let unit_price =
                resolve_sell_unit_price(shop.as_ref(), &item_assets, existing.item_id, false);
            let Some((earned, _, _)) = apply_sell_delta(
                &mut next_inventory,
                Some(&mut next_log),
                slot_idx,
                entry.count,
                unit_price,
            ) else {
                return Ok(Vec::new());
            };
            total_earned = total_earned.saturating_add(earned);
            sold_slots.push(entry.slot);
        }

        let new_bits = effective_inventory_bits(&character).saturating_add(total_earned);
        character.inventory = next_inventory;
        character.npc_repurchase_log = next_log.clone();
        sync_bits_and_inventory(&*self.repository, &mut character, new_bits).await?;
        self.repository
            .update_npc_repurchase_log(character_id, next_log).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            MultiSellResultPacket {
                first: 1,
                second: new_bits,
                third: total_earned,
                entries: sold_slots,
            }
            .encode(),
        ])
    }

    async fn handle_load_npc_repurchase_list(
        &self,
        session: &GameSession,
        _npc_id: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        Ok(vec![
            NpcRepurchaseListPacket {
                items: character.npc_repurchase_log,
            }
            .encode(),
        ])
    }

    async fn handle_repurchase_item(
        &self,
        session: &GameSession,
        npc_id: i32,
        index: u16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let idx = usize::from(index);
        if idx >= character.npc_repurchase_log.len() {
            return Ok(vec![
                NpcRepurchaseBuyPacket::Failure { error_code: 1 }.encode(),
            ]);
        }

        let item = character.npc_repurchase_log[idx].clone();
        let shop = self
            .repository
            .shop_by_npc(npc_id, character.map_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let item_assets = self
            .repository
            .item_assets().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let unit_price =
            resolve_sell_unit_price(shop.as_ref(), &item_assets, item.item_id, false);
        let cost = unit_price.saturating_mul(i64::from(item.amount.max(1)));
        let current_bits = effective_inventory_bits(&character);
        if current_bits < cost {
            return Ok(vec![
                NpcRepurchaseBuyPacket::Failure { error_code: 1 }.encode(),
            ]);
        }

        let Some(placed_slot) = place_exact_item_record(&mut character.inventory, item.clone())
        else {
            return Ok(vec![
                NpcRepurchaseBuyPacket::Failure { error_code: 7 }.encode(),
            ]);
        };
        let Ok(inven_slot) = u8::try_from(placed_slot) else {
            return Ok(vec![
                NpcRepurchaseBuyPacket::Failure { error_code: 7 }.encode(),
            ]);
        };

        character.npc_repurchase_log.remove(idx);
        let repurchase_log = character.npc_repurchase_log.clone();
        let new_bits = current_bits - cost;
        sync_bits_and_inventory(&*self.repository, &mut character, new_bits).await?;
        self.repository
            .update_npc_repurchase_log(character_id, repurchase_log).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            NpcRepurchaseBuyPacket::Success {
                remaining_bits: new_bits,
                items: vec![RepurchaseBuyRow::from_item_record(inven_slot, &item)],
            }
            .encode(),
        ])
    }

    async fn handle_item_craft(
        &self,
        session: &GameSession,
        _npc_id: u32,
        recipe_id: u32,
        count: u16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let fail = |code: u32| {
            Ok(vec![
                ItemCraftResponsePacket {
                    result: code,
                    items: Vec::new(),
                    money: -1,
                    reserved_a: 0,
                    crafted_count: 0,
                    reserved_b: 0,
                    reserved_c: 0,
                }
                .encode(),
            ])
        };

        if count == 0 {
            return fail(1);
        }

        let Some(recipe) = craft_recipe(recipe_id) else {
            return fail(1);
        };

        let qty = i32::from(count);
        let Some(total_cost) = recipe.cost.checked_mul(i64::from(qty)) else {
            return fail(1);
        };
        let current_bits = effective_inventory_bits(&character);
        if total_cost > 0 && current_bits < total_cost {
            return fail(3);
        }

        let Some(total_materials) = recipe.material_amount.checked_mul(qty) else {
            return fail(1);
        };
        let mut next_inventory = character.inventory.clone();
        let Some(consumed_slots) = consume_item_across_inventory_tracked(
            &mut next_inventory,
            recipe.material_item_id,
            total_materials,
        ) else {
            return fail(1);
        };

        let item_assets = self
            .repository
            .item_assets().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let max_overlap = max_overlap_for_item(&item_assets, recipe.output_item_id);
        let output_total = recipe.output_amount.saturating_mul(qty);
        let Some(output_slots) = place_item_delta(
            &mut next_inventory,
            recipe.output_item_id,
            output_total,
            max_overlap,
        ) else {
            return fail(2);
        };

        let mut updated_map: std::collections::BTreeMap<usize, ItemRecord> =
            consumed_slots.into_iter().collect();
        for (slot_idx, rec) in output_slots {
            updated_map.insert(slot_idx, rec);
        }
        let changed_rows = updated_map
            .into_iter()
            .filter_map(|(slot_idx, rec)| {
                u16::try_from(slot_idx)
                    .ok()
                    .map(|slot| SerializedItemRow::from_item_record(slot, &rec))
            })
            .collect();

        let new_bits = current_bits - total_cost;
        let wire_money = if total_cost > 0 { new_bits } else { -1 };
        character.inventory = next_inventory;
        sync_bits_and_inventory(&*self.repository, &mut character, new_bits).await?;

        Ok(vec![
            ItemCraftResponsePacket {
                result: 0,
                items: changed_rows,
                money: wire_money,
                reserved_a: 0,
                crafted_count: u32::from(count),
                reserved_b: 0,
                reserved_c: 0,
            }
            .encode(),
        ])
    }

    async fn handle_quest_accept(
        &self,
        session: &GameSession,
        quest_id: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut progress = character.quest_progress.clone();
        if progress.in_progress.iter().any(|q| q.quest_id == quest_id) {
            return Ok(Vec::new());
        }
        if quest_completed(&progress, quest_id as i32) {
            return Ok(Vec::new());
        }

        let apply_items = quest_apply_items(quest_id);
        if !apply_items.is_empty() {
            let item_assets = self
            .repository
            .item_assets().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
            let mut next_inventory = character.inventory.clone();
            for &(item_id, amount) in apply_items {
                let max_overlap = max_overlap_for_item(&item_assets, item_id);
                if place_item_delta(&mut next_inventory, item_id, amount, max_overlap).is_none() {
                    return Ok(Vec::new());
                }
            }
            character.inventory = next_inventory.clone();
            self.repository
                .update_inventory(character_id, next_inventory).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        }

        progress.in_progress.push(odmo_types::InProgressQuest {
            quest_id,
            ..Default::default()
        });

        self.repository
            .update_quest_progress(character_id, progress).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(Vec::new())
    }

    async fn handle_quest_deliver(
        &self,
        session: &GameSession,
        quest_id: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let qid_u16 = quest_id.max(0) as u16;
        if quest_id <= 0 || is_quest_completed(&character.quest_progress, i32::from(quest_id)) {
            return Ok(vec![QuestCompletePacket::failure(1, qid_u16).encode()]);
        }
        let reward = quest_reward_spec(quest_id);
        let item_assets = self
            .repository
            .item_assets().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let mut next_inventory = character.inventory.clone();
        let mut reward_rows = Vec::new();
        let reward_bits = reward.as_ref().map_or(0, |spec| spec.bits);

        if let Some(spec) = &reward {
            for &(item_id, amount) in spec.items {
                let max_overlap = max_overlap_for_item(&item_assets, item_id);
                let Some(placed) = place_item_delta(&mut next_inventory, item_id, amount, max_overlap)
                else {
                    return Ok(vec![QuestCompletePacket::failure(2, qid_u16).encode()]);
                };
                for (slot_idx, rec) in placed {
                    if let Ok(inven_slot) = u16::try_from(slot_idx) {
                        reward_rows.push(QuestCompleteRewardRow {
                            item_id: rec.item_id.max(0) as u32,
                            extra: 0,
                            new_stack: rec.amount.max(0) as u32,
                            inven_slot,
                        });
                    }
                }
            }
        }

        let mut progress = character.quest_progress.clone();
        progress.in_progress.retain(|q| q.quest_id != quest_id);
        set_quest_completed(&mut progress, quest_id as i32);

        let new_bits = effective_inventory_bits(&character).saturating_add(reward_bits);
        character.inventory = next_inventory;
        sync_bits_and_inventory(&*self.repository, &mut character, new_bits).await?;
        self.repository
            .update_quest_progress(character_id, progress).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            QuestCompletePacket::success(qid_u16, new_bits, reward_rows).encode(),
        ])
    }

    async fn handle_quest_give_up(
        &self,
        session: &GameSession,
        quest_id: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut progress = character.quest_progress.clone();
        progress.in_progress.retain(|q| q.quest_id != quest_id);

        self.repository
            .update_quest_progress(character_id, progress).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(Vec::new())
    }

    async fn handle_quest_update(
        &self,
        session: &GameSession,
        quest_id: i16,
        cond_index: u8,
        value: u8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut progress = character.quest_progress.clone();

        let cond_idx = cond_index as usize;
        if cond_idx >= 5 {
            return Ok(Vec::new());
        }

        let Some(quest) = progress
            .in_progress
            .iter_mut()
            .find(|q| q.quest_id == quest_id)
        else {
            return Ok(Vec::new());
        };

        quest.goals[cond_idx] = i16::from(value);
        let current = quest.goals[cond_idx].clamp(0, u8::MAX as i16) as u8;

        self.repository
            .update_quest_progress(character_id, progress).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            QuestGoalUpdatePacket {
                quest_id,
                goal_index: cond_index,
                current_goal_value: current,
            }
            .encode(),
        ])
    }

    async fn handle_quest_achievement(
        &self,
        session: &GameSession,
        quest_id: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        if let Ok(qid) = i32::try_from(quest_id) {
            let mut progress = character.quest_progress;
            set_quest_completed(&mut progress, qid);
            self.repository
                .update_quest_progress(character_id, progress).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        }

        Ok(Vec::new())
    }

    // ----- Combat status helpers ----------------------------------------------------

    async fn handle_die_confirm(
        &self,
        session: &GameSession,
        _masked_token: u32,
        account_idx: u32,
        _access_code: u32,
        _net_version: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        if account_idx != 0 && u64::from(account_idx) != character.account_id {
            return Ok(Vec::new());
        }

        let defeated = character.current_hp <= 0 || character.partner_current_hp <= 0;
        if !defeated {
            return Ok(Vec::new());
        }
        let restored_hp = (character.hp / 2).max(1);
        let restored_ds = character.ds.max(1);
        self.repository
            .update_tamer_resources(
                character_id,
                restored_hp,
                restored_ds,
                character.current_xgauge,
            ).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let restored_partner_hp = (character.partner_hp / 2).max(1);
        let restored_partner_ds = character.partner_ds.max(1);
        self.repository
            .update_partner_resources(character_id, restored_partner_hp, restored_partner_ds).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        if defeated {
            self.repository
                .update_character_position(
                    character_id,
                    odmo_types::DEFAULT_START_X,
                    odmo_types::DEFAULT_START_Y,
                    0.0,
                ).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
            self.repository
                .update_partner_position(
                    character_id,
                    odmo_types::DEFAULT_START_X,
                    odmo_types::DEFAULT_START_Y,
                    0.0,
                ).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        }

        let updated = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;
        let status = UpdateStatusPacket { character: updated }.encode();
        if let Some(broadcast) = &self.broadcast {
            let _ = broadcast.send_to_visible(
                character.map_id,
                character.channel,
                character.id,
                &status,
            );
        }
        Ok(vec![status])
    }

    async fn handle_remove_buff(
        &self,
        session: &GameSession,
        buff_id: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let Ok(buff_id_u16) = u16::try_from(buff_id) else {
            return Ok(Vec::new());
        };
        if buff_id_u16 == 0 {
            return Ok(Vec::new());
        }
        let mut buffs = character.active_buffs.clone();
        let original_len = buffs.len();
        buffs.retain(|b| b.buff_id != buff_id_u16);

        if buffs.len() == original_len {
            return Ok(Vec::new());
        }

        self.repository
            .update_active_buffs(character_id, buffs).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let packet = odmo_protocol::BuffClearPacket {
            target: character.general_handler,
            buffs: vec![buff_id_u16],
        }
        .encode();

        if let Some(broadcast) = &self.broadcast {
            let _ = broadcast.send_to_visible(
                character.map_id,
                character.channel,
                character.id,
                &packet,
            );
        }

        Ok(vec![packet])
    }

    async fn handle_damage_skin_change(
        &self,
        session: &GameSession,
        skin_id: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        // No skin id validation table available; legacy clamps to non-negative.
        if skin_id < 0 {
            return Ok(Vec::new());
        }
        self.repository
            .update_damage_skin(character_id, skin_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        if skin_id > 0 {
            self.repository
                .upsert_damage_skin(character_id, 0, skin_id, Some(0)).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        }
        Ok(vec![odmo_protocol::ChangeSkinResultPacket { result: 0 }.encode()])
    }

    async fn handle_digimon_overclock(
        &self,
        session: &GameSession,
        slot: u8,
        option_type: u8,
        mode: u8,
        catalysts: Vec<odmo_protocol::OverclockCatalyst>,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let fail = |result: u16| {
            Ok(vec![odmo_protocol::DigimonOverclockResultPacket {
                result,
                first_flag: slot,
                second_flag: option_type,
                third_flag: mode,
                value: 0,
                items: Vec::new(),
                bits_left: character.inventory.bits,
            }
            .encode()])
        };

        let owns_partner = character.partner_current_slot == slot
            || character
                .partner_slots
                .iter()
                .any(|partner| partner.slot == slot);
        if !owns_partner {
            return fail(1);
        }

        let mut staged_inventory = character.inventory.clone();
        let mut touched_slots: Vec<usize> = Vec::new();
        let mut total_consumed: u32 = 0;

        for catalyst in &catalysts {
            if catalyst.item_id == 0 || catalyst.count == 0 {
                return fail(2);
            }
            let slot_idx = usize::from(catalyst.slot_or_kind);
            let required = i32::from(catalyst.count);
            let Some(existing) = staged_inventory.items.get(slot_idx) else {
                return fail(2);
            };
            if existing.item_id != catalyst.item_id as i32 || existing.amount < required {
                return fail(2);
            }
            if consume_inventory_item_at(&mut staged_inventory, slot_idx, required).is_none() {
                return fail(2);
            }
            if !touched_slots.contains(&slot_idx) {
                touched_slots.push(slot_idx);
            }
            total_consumed = total_consumed.saturating_add(u32::from(catalyst.count));
        }

        if !touched_slots.is_empty() {
            self.repository
                .update_inventory(character_id, staged_inventory.clone())
                .await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        }

        let updated_items = touched_slots
            .into_iter()
            .filter_map(|slot_idx| {
                staged_inventory
                    .items
                    .get(slot_idx)
                    .map(|item| SerializedItemRow::from_item_record(slot_idx as u16, item))
            })
            .collect();

        Ok(vec![odmo_protocol::DigimonOverclockResultPacket {
            result: 0,
            first_flag: slot,
            second_flag: option_type,
            third_flag: mode,
            value: total_consumed,
            items: updated_items,
            bits_left: staged_inventory.bits,
        }
        .encode()])
    }

    async fn handle_digimon_incubater_list(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;
        let rows = character
            .hatch_state
            .incubator_slots
            .iter()
            .map(|slot| (slot.digimon_id, slot.item_id, slot.state_value))
            .collect();
        Ok(vec![odmo_protocol::DigimonIncubaterListPacket { rows }.encode()])
    }

    async fn handle_digimon_facilitation(
        &self,
        session: &GameSession,
        raw: &[u8],
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let Some(&slot_byte) = raw.first() else {
            return Ok(vec![odmo_protocol::DigimonIncubaterErrorPacket { code: 1 }.encode()]);
        };
        let slot_idx = usize::from(slot_byte);
        if slot_idx >= character.hatch_state.incubator_slots.len() {
            return Ok(vec![odmo_protocol::DigimonIncubaterErrorPacket { code: 1 }.encode()]);
        }
        if character.hatch_state.incubator_slots[slot_idx].digimon_id != 0 {
            return Ok(vec![odmo_protocol::DigimonIncubaterErrorPacket { code: 2 }.encode()]);
        }

        if raw.len() < 9 {
            return Ok(vec![odmo_protocol::DigimonIncubaterErrorPacket { code: 3 }.encode()]);
        }
        let digimon_id = u32::from_le_bytes([raw[1], raw[2], raw[3], raw[4]]);
        let item_id = u32::from_le_bytes([raw[5], raw[6], raw[7], raw[8]]);
        if digimon_id == 0 || item_id == 0 {
            return Ok(vec![odmo_protocol::DigimonIncubaterErrorPacket { code: 3 }.encode()]);
        }

        character.hatch_state.incubator_slots[slot_idx] = odmo_types::IncubatorSlotState {
            digimon_id,
            item_id,
            state_value: 1,
        };
        self.repository
            .update_hatch_state(character_id, character.hatch_state)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            odmo_protocol::DigimonFacilitationPacket {
                kind: slot_byte,
                arg: digimon_id,
            }
            .encode(),
            odmo_protocol::DigimonIncubaterSlotChangePacket {
                slot: u32::from(slot_byte),
                value: 1,
            }
            .encode(),
        ])
    }

    async fn handle_digimon_extraction(
        &self,
        session: &GameSession,
        slot: u8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let slot_idx = usize::from(slot);
        if slot_idx >= character.hatch_state.incubator_slots.len()
            || character.hatch_state.incubator_slots[slot_idx].digimon_id == 0
        {
            return Ok(vec![odmo_protocol::DigimonExtractionPacket { result: 1 }.encode()]);
        }

        character.hatch_state.incubator_slots[slot_idx] = odmo_types::IncubatorSlotState::default();
        self.repository
            .update_hatch_state(character_id, character.hatch_state)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            odmo_protocol::DigimonExtractionPacket { result: 0 }.encode(),
            odmo_protocol::DigimonIncubaterSlotChangePacket {
                slot: u32::from(slot),
                value: 0,
            }
            .encode(),
        ])
    }

    async fn handle_digimon_data_change(
        &self,
        session: &GameSession,
        tag: u32,
        first_flag: u8,
        second_flag: u8,
        magic: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let owns_partner = character.partner_current_slot == first_flag
            || character
                .partner_slots
                .iter()
                .any(|partner| partner.slot == first_flag);

        Ok(vec![odmo_protocol::DigimonDataChangePacket {
            tag,
            field_a: first_flag,
            field_b: second_flag,
            magic,
            payload: odmo_protocol::DigimonDataChangePayload::Window {
                c: character.partner_current_slot,
                d: character.partner_level as u16,
                e: if owns_partner { 1 } else { 0 },
                f: character.partner_handler as u16,
            },
        }
        .encode()])
    }

    async fn handle_item_upgrade(
        &self,
        session: &GameSession,
        target_slot: u16,
        item_id: u32,
        aux_a: u16,
        _aux_b: u16,
        _option_or_guard: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let fail = |result: u32| {
            let bits = character.inventory.bits.max(0) as u64;
            Ok(vec![odmo_protocol::ItemUpgradePacket {
                result,
                processed: odmo_protocol::ProcessResult {
                    rows: Vec::new(),
                    first_value: bits as u32,
                    second_value: (bits >> 32) as u32,
                },
                second_result: 0,
                row: SerializedItemRow::default(),
            }
            .encode()])
        };

        let target_idx = usize::from(target_slot);
        let mut staged = character.inventory.clone();
        let Some(target) = staged.items.get_mut(target_idx) else {
            return fail(1);
        };
        if target.item_id <= 0 || target.amount <= 0 || target.item_id != item_id as i32 {
            return fail(1);
        }

        target.sync_record();
        target.record[7] = target.record[7].saturating_add(1);
        let upgraded_level = u32::from(target.record[7]);

        let mut updated_rows = vec![SerializedItemRow::from_item_record(
            target_slot,
            &staged.items[target_idx],
        )];

        if aux_a != u16::MAX {
            let aux_idx = usize::from(aux_a);
            if aux_idx != target_idx
                && staged
                    .items
                    .get(aux_idx)
                    .is_some_and(|item| item.item_id > 0 && item.amount > 0)
            {
                let _ = consume_inventory_item_at(&mut staged, aux_idx, 1);
                updated_rows.push(SerializedItemRow::from_item_record(
                    aux_a,
                    &staged.items[aux_idx],
                ));
            }
        }

        self.repository
            .update_inventory(character_id, staged.clone())
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let target_row = SerializedItemRow::from_item_record(target_slot, &staged.items[target_idx]);
        let bits = staged.bits.max(0) as u64;
        Ok(vec![odmo_protocol::ItemUpgradePacket {
            result: 0,
            processed: odmo_protocol::ProcessResult {
                rows: updated_rows,
                first_value: bits as u32,
                second_value: (bits >> 32) as u32,
            },
            second_result: upgraded_level,
            row: target_row,
        }
        .encode()])
    }

    async fn handle_item_upgrade_data_transfer(
        &self,
        session: &GameSession,
        src_slot: u16,
        dst_slot: u16,
        _npc_or_mode: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let fail = |code: u32| {
            Ok(vec![odmo_protocol::InventoryProcessResultPacket {
                opcode: odmo_protocol::opcode::game::RES_ITEM_UPGRADE_DATA_TRANSFER,
                value: code,
                items: Vec::new(),
                bits_left: character.inventory.bits,
            }
            .encode()])
        };

        if src_slot == dst_slot {
            return fail(1);
        }
        let src_idx = usize::from(src_slot);
        let dst_idx = usize::from(dst_slot);
        let mut staged = character.inventory.clone();
        let (Some(src_level), true) = (
            staged
                .items
                .get(src_idx)
                .filter(|item| {
                    item.item_id > 0 && item.amount > 0 && item.record.get(7).copied().unwrap_or(0) > 0
                })
                .map(|item| item.record[7]),
            staged
                .items
                .get(dst_idx)
                .is_some_and(|item| item.item_id > 0 && item.amount > 0),
        ) else {
            return fail(1);
        };

        staged.items[src_idx].sync_record();
        staged.items[src_idx].record[7] = 0;
        staged.items[dst_idx].sync_record();
        staged.items[dst_idx].record[7] = src_level;

        self.repository
            .update_inventory(character_id, staged.clone())
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let updated_rows = vec![
            SerializedItemRow::from_item_record(src_slot, &staged.items[src_idx]),
            SerializedItemRow::from_item_record(dst_slot, &staged.items[dst_idx]),
        ];
        Ok(vec![odmo_protocol::InventoryProcessResultPacket {
            opcode: odmo_protocol::opcode::game::RES_ITEM_UPGRADE_DATA_TRANSFER,
            value: 0,
            items: updated_rows,
            bits_left: staged.bits,
        }
        .encode()])
    }

    fn party_recruit_member_from_character(
        character: &odmo_types::CharacterSummary,
        slot_flag: u8,
    ) -> odmo_protocol::PartyRecruitMember {
        odmo_protocol::PartyRecruitMember {
            flag: slot_flag,
            tamer: character.model.max(0) as u32,
            digimon: character.partner_model.max(0) as u32,
            level: u32::from(character.level),
            icon: character.partner_level as u16,
            name: character.name.clone(),
        }
    }

    async fn handle_party_recruit_make(
        &self,
        session: &GameSession,
        purpose: u32,
        min_level: u32,
        title: String,
        flag: u8,
        note: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut registry = self
            .party_recruit_runtime
            .write()
            .expect("party recruit registry poisoned");
        if registry.listing_id_for_member(character_id).is_some() {
            return Ok(vec![odmo_protocol::PartyRecruitReplyPacket {
                opcode: odmo_protocol::opcode::game::PARTY_RECRUIT_MAKE,
                result: 1,
            }
            .encode()]);
        }

        let id = registry.allocate_id();
        let leader_member = Self::party_recruit_member_from_character(&character, 0);
        let listing = PartyRecruitListing {
            id,
            leader_id: character_id,
            purpose,
            min_level,
            title,
            flag,
            note,
            members: vec![(character_id, leader_member)],
            applicants: Vec::new(),
        };
        let body = listing.to_body();
        registry.listings.insert(id, listing);

        Ok(vec![
            odmo_protocol::PartyRecruitReplyPacket {
                opcode: odmo_protocol::opcode::game::PARTY_RECRUIT_MAKE,
                result: 0,
            }
            .encode(),
            odmo_protocol::PartyRecruitCreatePacket { body }.encode(),
        ])
    }

    async fn handle_party_recruit_query_list(
        &self,
        session: &GameSession,
        category: u32,
        page: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let _ = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let registry = self
            .party_recruit_runtime
            .read()
            .expect("party recruit registry poisoned");
        let matching: Vec<&PartyRecruitListing> = registry
            .listings
            .values()
            .filter(|listing| category == 0 || listing.purpose == category)
            .collect();
        let total = matching.len() as u32;
        let per_page = 10usize;
        let start = (page as usize).saturating_mul(per_page);
        let views = matching
            .into_iter()
            .skip(start)
            .take(per_page)
            .map(PartyRecruitListing::to_view)
            .collect();
        Ok(vec![odmo_protocol::PartyRecruitQueryListPacket {
            value: category,
            second_value: page,
            views,
            third_value: total,
            fourth_value: 0,
            fifth_value: 0,
        }
        .encode()])
    }

    async fn handle_party_recruit_query_info(
        &self,
        session: &GameSession,
        recruit_id: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let _ = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let registry = self
            .party_recruit_runtime
            .read()
            .expect("party recruit registry poisoned");
        if let Some(listing) = registry.listings.get(&recruit_id) {
            Ok(vec![odmo_protocol::PartyRecruitQueryInfoPacket {
                value: 0,
                body: listing.to_body(),
            }
            .encode()])
        } else {
            Ok(vec![odmo_protocol::PartyRecruitQueryInfoPacket {
                value: 1,
                body: odmo_protocol::PartyRecruitBody {
                    wide_value: 0,
                    first_value: 0,
                    second_value: 0,
                    message: String::new(),
                    flag: 0,
                    members: Vec::new(),
                },
            }
            .encode()])
        }
    }

    async fn handle_party_recruit_apply(
        &self,
        session: &GameSession,
        recruit_id: u32,
        message: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut registry = self
            .party_recruit_runtime
            .write()
            .expect("party recruit registry poisoned");
        if registry.listing_id_for_member(character_id).is_some() {
            return Ok(vec![odmo_protocol::PartyRecruitReplyPacket {
                opcode: odmo_protocol::opcode::game::PARTY_RECRUIT_APPLY,
                result: 1,
            }
            .encode()]);
        }
        let Some(listing) = registry.listings.get_mut(&recruit_id) else {
            return Ok(vec![odmo_protocol::PartyRecruitReplyPacket {
                opcode: odmo_protocol::opcode::game::PARTY_RECRUIT_APPLY,
                result: 1,
            }
            .encode()]);
        };
        if listing.members.len() >= 4
            || listing
                .applicants
                .iter()
                .any(|(uid, _, _)| *uid == character_id)
        {
            return Ok(vec![odmo_protocol::PartyRecruitReplyPacket {
                opcode: odmo_protocol::opcode::game::PARTY_RECRUIT_APPLY,
                result: 2,
            }
            .encode()]);
        }

        let member =
            Self::party_recruit_member_from_character(&character, listing.members.len() as u8);
        listing
            .applicants
            .push((character_id, member, message.clone()));

        Ok(vec![
            odmo_protocol::PartyRecruitReplyPacket {
                opcode: odmo_protocol::opcode::game::PARTY_RECRUIT_APPLY,
                result: 0,
            }
            .encode(),
            odmo_protocol::PartyRecruitApplyPacket {
                wide_value: character_id,
                text: message,
                short_value: character.level as u16,
                value: recruit_id,
            }
            .encode(),
        ])
    }

    async fn handle_party_recruit_apply_response(
        &self,
        session: &GameSession,
        accept: u8,
        applicant_uid: u64,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut registry = self
            .party_recruit_runtime
            .write()
            .expect("party recruit registry poisoned");
        let Some(listing_id) = registry.listing_id_for_leader(character_id) else {
            return Ok(Vec::new());
        };
        let Some(listing) = registry.listings.get_mut(&listing_id) else {
            return Ok(Vec::new());
        };
        let Some(pos) = listing
            .applicants
            .iter()
            .position(|(uid, _, _)| *uid == applicant_uid)
        else {
            return Ok(Vec::new());
        };
        let (uid, mut member, _) = listing.applicants.remove(pos);
        if accept == 0 || listing.members.len() >= 4 {
            return Ok(Vec::new());
        }
        member.flag = listing.members.len() as u8;
        listing.members.push((uid, member.clone()));
        let body = listing.to_body();
        Ok(vec![
            odmo_protocol::PartyRecruitMemberNoticePacket {
                opcode: odmo_protocol::opcode::game::PARTY_RECRUIT_NEW_MEMBER,
                member,
            }
            .encode(),
            odmo_protocol::PartyRecruitJoinPacket { value: 0, body }.encode(),
        ])
    }

    async fn handle_party_recruit_chat(
        &self,
        session: &GameSession,
        message: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let registry = self
            .party_recruit_runtime
            .read()
            .expect("party recruit registry poisoned");
        if registry.listing_id_for_member(character_id).is_none() {
            return Ok(vec![odmo_protocol::PartyRecruitReplyPacket {
                opcode: odmo_protocol::opcode::game::PARTY_RECRUIT_CHAT,
                result: 1,
            }
            .encode()]);
        }

        Ok(vec![
            odmo_protocol::PartyRecruitReplyPacket {
                opcode: odmo_protocol::opcode::game::PARTY_RECRUIT_CHAT,
                result: 0,
            }
            .encode(),
            odmo_protocol::PartyRecruitMessagePacket {
                wide_value: character_id,
                first_text: character.name,
                second_text: message,
            }
            .encode(),
        ])
    }

    async fn handle_party_recruit_withdraw(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut registry = self
            .party_recruit_runtime
            .write()
            .expect("party recruit registry poisoned");
        let Some(listing_id) = registry.listing_id_for_member(character_id) else {
            return Ok(vec![odmo_protocol::PartyRecruitReplyPacket {
                opcode: odmo_protocol::opcode::game::PARTY_RECRUIT_WITHDRAW,
                result: 1,
            }
            .encode()]);
        };
        let remove_listing = if let Some(listing) = registry.listings.get_mut(&listing_id) {
            listing.members.retain(|(uid, _)| *uid != character_id);
            listing.leader_id == character_id || listing.members.is_empty()
        } else {
            false
        };
        if remove_listing {
            registry.listings.remove(&listing_id);
        }
        Ok(vec![
            odmo_protocol::PartyRecruitReplyPacket {
                opcode: odmo_protocol::opcode::game::PARTY_RECRUIT_WITHDRAW,
                result: 0,
            }
            .encode(),
            odmo_protocol::PartyRecruitLeaveMemberPacket {
                member_type: 0,
                member: character_id as u32,
            }
            .encode(),
        ])
    }

    async fn handle_party_recruit_kickout(
        &self,
        session: &GameSession,
        slot: u8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut registry = self
            .party_recruit_runtime
            .write()
            .expect("party recruit registry poisoned");
        let Some(listing_id) = registry.listing_id_for_leader(character_id) else {
            return Ok(vec![odmo_protocol::PartyRecruitReplyPacket {
                opcode: odmo_protocol::opcode::game::PARTY_RECRUIT_KICKOUT,
                result: 1,
            }
            .encode()]);
        };
        let slot_idx = usize::from(slot);
        let Some(listing) = registry.listings.get_mut(&listing_id) else {
            return Ok(vec![odmo_protocol::PartyRecruitReplyPacket {
                opcode: odmo_protocol::opcode::game::PARTY_RECRUIT_KICKOUT,
                result: 1,
            }
            .encode()]);
        };
        if slot_idx == 0 || slot_idx >= listing.members.len() {
            return Ok(vec![odmo_protocol::PartyRecruitReplyPacket {
                opcode: odmo_protocol::opcode::game::PARTY_RECRUIT_KICKOUT,
                result: 1,
            }
            .encode()]);
        }
        let (kicked_uid, _) = listing.members.remove(slot_idx);
        Ok(vec![
            odmo_protocol::PartyRecruitReplyPacket {
                opcode: odmo_protocol::opcode::game::PARTY_RECRUIT_KICKOUT,
                result: 0,
            }
            .encode(),
            odmo_protocol::PartyRecruitLeaveMemberPacket {
                member_type: 1,
                member: kicked_uid as u32,
            }
            .encode(),
        ])
    }

    async fn handle_party_recruit_create_party(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut registry = self
            .party_recruit_runtime
            .write()
            .expect("party recruit registry poisoned");
        let Some(listing_id) = registry.listing_id_for_leader(character_id) else {
            return Ok(vec![odmo_protocol::PartyRecruitReplyPacket {
                opcode: odmo_protocol::opcode::game::PARTY_RECRUIT_CREATE_PARTY,
                result: 1,
            }
            .encode()]);
        };
        registry.listings.remove(&listing_id);
        Ok(vec![odmo_protocol::PartyRecruitReplyPacket {
            opcode: odmo_protocol::opcode::game::PARTY_RECRUIT_CREATE_PARTY,
            result: 0,
        }
        .encode()])
    }

    async fn handle_party_recruit_tamer_detail(
        &self,
        session: &GameSession,
        tamer_name: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let _ = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let found = self
            .repository
            .character_by_name(&tamer_name)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .is_some();
        Ok(vec![odmo_protocol::PartyRecruitReplyPacket {
            opcode: odmo_protocol::opcode::game::REPLY_2513,
            result: if found { 0 } else { 1 },
        }
        .encode()])
    }

    async fn handle_union_hack_reward(
        &self,
        session: &GameSession,
        reward_id: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let slots = self
            .repository
            .union_hack_slots(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let unlocked_count = slots.iter().filter(|slot| slot.part_id != 0).count();
        let code = if reward_id > 0 && unlocked_count > 0 {
            0
        } else {
            1
        };
        Ok(vec![odmo_protocol::RawNoticePacket {
            opcode: odmo_protocol::opcode::game::NOTICE_3172,
            body: odmo_protocol::RawNoticeBody::Word(code),
        }
        .encode()])
    }

    async fn handle_union_hack_slot_open(
        &self,
        session: &GameSession,
        first: u32,
        second: u32,
        third: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let slot = second.min(u8::MAX as u32) as u8;
        let part_id = if third != 0 { third } else { first.max(1) };
        let grade = 1u8;
        let updated = self
            .repository
            .update_union_hack_slot(character_id, slot, part_id as i32, i16::from(grade))
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let result_code = if updated { 0 } else { 1 };
        Ok(vec![odmo_protocol::UnionHackResultPacket {
            opcode: odmo_protocol::opcode::game::RES_UNION_HACK_OPEN,
            first: result_code,
            second,
            third,
            fourth: part_id,
            fifth_word: u32::from(grade),
            short_value: u16::from(slot),
            flag: grade,
            items: Vec::new(),
            wide_value: character.inventory.bits.max(0) as u64,
        }
        .encode()])
    }

    async fn handle_item_scan(
        &self,
        session: &GameSession,
        item_slot: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let Ok(slot_idx) = usize::try_from(item_slot) else {
            return Ok(Vec::new());
        };
        let character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut staged = character.inventory.clone();
        if consume_inventory_item_at(&mut staged, slot_idx, 1).is_none() {
            return Ok(Vec::new());
        }

        self.repository
            .update_inventory(character_id, staged.clone())
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![LoadInventoryPacket {
            inventory: staged,
            inventory_type: InventoryType::Inventory,
        }
        .encode()])
    }

    /// Validates that the active session belongs to an account with `GameMaster` or
    /// `Administrator` privilege before executing any GM / Master command.
    pub async fn require_gm_gate(
        &self,
        session: &GameSession,
    ) -> Result<crate::cycle16_notices::GmCommandGate, GameFlowError> {
        let _ = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let account_id = session.account_id.ok_or(GameFlowError::Unauthenticated)?;
        let account = self
            .repository
            .account_by_id(account_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::Unauthenticated)?;
        let gate = crate::cycle16_notices::GmCommandGate::from_access_level(account.access_level);
        gate.require_gm()
            .map_err(|error| GameFlowError::InsufficientPrivilege(error.to_string()))?;
        Ok(gate)
    }

    /// Role-gated GM command to set a target character's inventory bits.
    pub async fn execute_gm_set_money(
        &self,
        session: &GameSession,
        target_character_id: u64,
        amount: i64,
    ) -> Result<Vec<u8>, GameFlowError> {
        let gate = self.require_gm_gate(session).await?;
        if amount < 0 {
            return Err(GameFlowError::InsufficientPrivilege(
                "GM set money amount must be non-negative".to_string(),
            ));
        }
        let target = self
            .repository
            .character_by_id(target_character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(target_character_id))?;
        let mut inventory = target.inventory.clone();
        inventory.bits = amount;
        self.repository
            .update_inventory_bits(target_character_id, amount)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_inventory(target_character_id, inventory)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        gate.encode_set_money(&odmo_protocol::game::MasterSetMoneyPacket {
            money: amount as u64,
        })
        .map_err(|error| GameFlowError::InsufficientPrivilege(error.to_string()))
    }

    async fn handle_dungeon_surrender(
        &self,
        session: &mut GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let (dest_map_id, dest_x, dest_y) = (3i16, 19_981i32, 14_501i32);
        let updated = self
            .map_departure
            .depart(character_id, dest_map_id, dest_x, dest_y)
            .await?;
        self.broadcast_party_member_map_change(&updated).await;
        session.registered_map_presence = false;
        session.viewed_characters.clear();
        session.viewed_mobs.clear();
        session.viewed_drops.clear();

        Ok(vec![MapSwapPacket {
            address: self.game_server_address.clone(),
            port: self.game_server_port,
            map_id: i32::from(updated.map_id),
            x: updated.x,
            y: updated.y,
        }
        .encode()])
    }

    async fn handle_digimon_decrease_inchant(
        &self,
        session: &GameSession,
        _stat_flag: u32,
        reset_slot: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut staged = character.inventory.clone();
        let consumed = usize::try_from(reset_slot)
            .ok()
            .and_then(|idx| consume_inventory_item_at(&mut staged, idx, 1))
            .is_some();

        let mut responses = Vec::new();
        if consumed {
            self.repository
                .update_inventory(character_id, staged.clone())
                .await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
            responses.push(
                LoadInventoryPacket {
                    inventory: staged,
                    inventory_type: InventoryType::Inventory,
                }
                .encode(),
            );
        }

        responses.push(
            odmo_protocol::DigimonDecreaseInchantPacket {
                anchor: u16::from(character.partner_current_slot).saturating_add(1),
                first_run: vec![0; 7],
                second_run: vec![0; 7],
            }
            .encode(),
        );
        Ok(responses)
    }

    async fn handle_tamer_shop_open(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        self.repository
            .update_character_state(character_id, 1)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![odmo_protocol::game::SyncConditionPacket {
            handler: character.general_handler as i32,
            condition: 4,
            shop_title: Some(format!("{}'s Shop", character.name)),
        }
        .encode()])
    }

    async fn handle_tamer_shop_close(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        self.repository
            .update_character_state(character_id, 0)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![odmo_protocol::game::SyncConditionPacket {
            handler: character.general_handler as i32,
            condition: 0,
            shop_title: None,
        }
        .encode()])
    }

    // ----- Items extended slice ------------------------------------------------------

    async fn handle_inventory_sort(
        &self,
        session: &GameSession,
        sort_type: u8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let (inventory, inv_type) = match sort_type {
            1 | 2 => {
                sort_snapshot_with_locks(&mut character.warehouse, WAREHOUSE_MAX_SLOTS);
                self.repository
                    .update_warehouse(character_id, character.warehouse.clone()).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                (character.warehouse, InventoryType::Warehouse)
            }
            3 => {
                sort_snapshot_with_locks(&mut character.extra_inventory, usize::MAX);
                self.repository
                    .update_extra_inventory(character_id, character.extra_inventory.clone()).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                (character.extra_inventory, InventoryType::ExtraInventory)
            }
            9 => match character.account_warehouse.as_mut() {
                Some(aw) => {
                    sort_snapshot_with_locks(aw, ACCOUNT_WAREHOUSE_MAX_SLOTS);
                    self.repository
                        .update_account_warehouse(character_id, aw.clone()).await
                        .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                    (aw.clone(), InventoryType::AccountWarehouse)
                }
                None => {
                    return Ok(Vec::new());
                }
            },
            _ => {
                sort_snapshot_with_locks(&mut character.inventory, INVENTORY_MAX_SLOTS);
                self.repository
                    .update_inventory(character_id, character.inventory.clone()).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                (character.inventory, InventoryType::Inventory)
            }
        };

        Ok(vec![
            LoadInventoryPacket {
                inventory,
                inventory_type: inv_type,
            }
            .encode(),
        ])
    }

    /// Returns active `(skill_id, end_timestamp)` cooldown pairs for `character_id`.
    pub fn active_skill_cooldowns(&self, character_id: u64, now_unix: i32) -> Vec<(i32, i32)> {
        let mut entries: Vec<(i32, i32)> = self
            .skill_cooldowns
            .read()
            .expect("skill cooldowns poisoned")
            .iter()
            .filter(|&(&(cid, _), &end_ts)| cid == character_id && end_ts > now_unix)
            .map(|(&(_, skill_id), &end_ts)| (skill_id, end_ts))
            .collect();
        entries.sort_unstable_by_key(|&(skill_id, _)| skill_id);
        entries
    }

    /// Advances active buff timers and applies capped passive HP/DS regeneration for an alive character.
    pub async fn tick_character_buffs_and_regen(
        &self,
        character_id: u64,
        elapsed_seconds: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        if elapsed_seconds <= 0 {
            return Ok(Vec::new());
        }
        let mut character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut packets = Vec::new();
        let mut expired_buffs = Vec::new();
        let mut remaining_buffs = Vec::with_capacity(character.active_buffs.len());
        let mut buffs_changed = false;
        for mut buff in character.active_buffs.clone() {
            if buff.remaining_seconds > 0 {
                buff.remaining_seconds = buff.remaining_seconds.saturating_sub(elapsed_seconds);
                buffs_changed = true;
                if buff.remaining_seconds <= 0 {
                    expired_buffs.push(buff.buff_id);
                    continue;
                }
            }
            remaining_buffs.push(buff);
        }
        if buffs_changed {
            character.active_buffs = remaining_buffs.clone();
            self.repository
                .update_active_buffs(character_id, remaining_buffs)
                .await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        }
        if !expired_buffs.is_empty() {
            packets.push(
                odmo_protocol::BuffClearPacket {
                    target: character.general_handler,
                    buffs: expired_buffs,
                }
                .encode(),
            );
        }

        if character.current_hp > 0 {
            let regen = elapsed_seconds.saturating_mul(5);
            let next_hp = character.current_hp.saturating_add(regen).min(character.hp);
            let next_ds = character.current_ds.saturating_add(regen).min(character.ds);
            if next_hp != character.current_hp || next_ds != character.current_ds {
                character.current_hp = next_hp;
                character.current_ds = next_ds;
                self.repository
                    .update_tamer_resources(
                        character_id,
                        next_hp,
                        next_ds,
                        character.current_xgauge,
                    )
                    .await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                packets.push(UpdateStatusPacket { character }.encode());
            }
        }

        Ok(packets)
    }

    async fn handle_daily_check_load(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let claimed_days = self
            .daily_check_claims
            .read()
            .expect("daily check claims poisoned")
            .get(&(character_id, 1))
            .cloned()
            .unwrap_or_else(|| vec![0u8; 1]);
        Ok(vec![
            DailyCheckEventInfoPacket {
                rows: vec![DailyCheckEventInfoRow {
                    group_id: 1,
                    current_day: 1,
                    next_left_seconds: seconds_until_next_day(),
                    claimed_days,
                }],
            }
            .encode(),
        ])
    }

    async fn handle_daily_check_claim(
        &self,
        session: &GameSession,
        event_no: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        if event_no <= 0 {
            return Ok(vec![
                DailyCheckEventItemResultPacket {
                    result: 0,
                    group_id: event_no,
                    current_day: 1,
                    next_left_seconds: seconds_until_next_day(),
                    items: Vec::new(),
                }
                .encode(),
            ]);
        }

        {
            let claims = self
                .daily_check_claims
                .read()
                .expect("daily check claims poisoned");
            if claims
                .get(&(character_id, event_no))
                .and_then(|days| days.first())
                .copied()
                .unwrap_or(0)
                != 0
            {
                return Ok(vec![
                    DailyCheckEventItemResultPacket {
                        result: 0,
                        group_id: event_no,
                        current_day: 1,
                        next_left_seconds: seconds_until_next_day(),
                        items: Vec::new(),
                    }
                    .encode(),
                ]);
            }
        }

        let mut character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let reward_item_id = 66_001i32;
        if !add_stackable_inventory_item(&mut character.inventory, reward_item_id, 1) {
            return Ok(vec![
                DailyCheckEventItemResultPacket {
                    result: 0,
                    group_id: event_no,
                    current_day: 1,
                    next_left_seconds: seconds_until_next_day(),
                    items: Vec::new(),
                }
                .encode(),
            ]);
        }

        self.repository
            .update_inventory(character_id, character.inventory.clone())
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        self.daily_check_claims
            .write()
            .expect("daily check claims poisoned")
            .insert((character_id, event_no), vec![1u8]);

        Ok(vec![
            DailyCheckEventItemResultPacket {
                result: 1,
                group_id: event_no,
                current_day: 1,
                next_left_seconds: seconds_until_next_day(),
                items: Vec::new(),
            }
            .encode(),
            LoadInventoryPacket {
                inventory: character.inventory,
                inventory_type: InventoryType::Inventory,
            }
            .encode(),
        ])
    }

    async fn handle_event_queue_join(
        &self,
        session: &GameSession,
        event_id: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        if event_id <= 0 {
            return Ok(Vec::new());
        }
        let mut queues = self
            .event_queue_members
            .write()
            .expect("event queue poisoned");
        let members = queues.entry(event_id).or_default();
        if !members.contains(&character_id) {
            members.push(character_id);
        }
        Ok(Vec::new())
    }

    async fn handle_rare_machine_open(
        &self,
        session: &GameSession,
        npc_idx: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        if npc_idx == 0 {
            return Ok(vec![
                odmo_protocol::game::GotchaMachineItemResultPacket {
                    result: 1,
                    detail: None,
                }
                .encode(),
            ]);
        }
        let character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;
        Ok(vec![
            odmo_protocol::game::GotchaMachineItemResultPacket {
                result: 0,
                detail: Some(odmo_protocol::game::GotchaMachineDetail {
                    money: character.inventory_bits.max(0) as u64,
                    rows: Vec::new(),
                    bonus_flag: 0,
                    bonuses: None,
                }),
            }
            .encode(),
        ])
    }

    async fn handle_rare_machine_run(
        &self,
        session: &GameSession,
        npc_idx: u32,
        inven_idx: u32,
        reset_count: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let slot_idx = inven_idx as usize;
        if npc_idx == 0
            || slot_idx >= character.inventory.items.len()
            || character.inventory.items[slot_idx].item_id <= 0
            || character.inventory.items[slot_idx].amount <= 0
        {
            return Ok(vec![
                odmo_protocol::game::GotchaMachineItemResultPacket {
                    result: 1,
                    detail: None,
                }
                .encode(),
            ]);
        }

        let mut next_inventory = character.inventory.clone();
        if consume_inventory_item_at(&mut next_inventory, slot_idx, 1).is_none() {
            return Ok(vec![
                odmo_protocol::game::GotchaMachineItemResultPacket {
                    result: 1,
                    detail: None,
                }
                .encode(),
            ]);
        }

        let rewards = self
            .repository
            .random_box_rewards()
            .await
            .unwrap_or_default();
        let (reward_item_id, reward_count): (i32, u16) = if !rewards.is_empty() {
            let pick = (npc_idx as usize).wrapping_add(reset_count as usize) % rewards.len();
            let entry = &rewards[pick];
            (entry.item_id.max(1), entry.amount.max(1))
        } else {
            (66_001, 1)
        };

        if !add_stackable_inventory_item(&mut next_inventory, reward_item_id, i32::from(reward_count))
        {
            return Ok(vec![
                odmo_protocol::game::GotchaMachineItemResultPacket {
                    result: 2,
                    detail: None,
                }
                .encode(),
            ]);
        }

        let reward_slot = next_inventory
            .items
            .iter()
            .position(|item| item.item_id == reward_item_id)
            .unwrap_or(0) as u16;
        character.inventory = next_inventory.clone();
        self.repository
            .update_inventory(character_id, next_inventory.clone())
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            odmo_protocol::game::GotchaMachineItemResultPacket {
                result: 0,
                detail: Some(odmo_protocol::game::GotchaMachineDetail {
                    money: character.inventory_bits.max(0) as u64,
                    rows: vec![odmo_protocol::game::GotchaMachineRow {
                        item: reward_item_id as u32,
                        slot: reward_slot,
                        count: reward_count,
                        rate: 100,
                        flag: 0,
                    }],
                    bonus_flag: 0,
                    bonuses: None,
                }),
            }
            .encode(),
            LoadInventoryPacket {
                inventory: next_inventory,
                inventory_type: InventoryType::Inventory,
            }
            .encode(),
        ])
    }

    async fn handle_item_identify(
        &self,
        session: &GameSession,
        item_slot: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let idx = item_slot as usize;
        if item_slot < 0 || idx >= character.inventory.items.len() {
            return Ok(Vec::new());
        }
        let item = &mut character.inventory.items[idx];
        if item.item_id <= 0 || item.amount <= 0 {
            return Ok(Vec::new());
        }

        item.sync_record();
        if item.record.len() < 45 {
            item.record.resize(69, 0);
        }
        let power = if item.record[6] == 0 {
            item.record[6] = 100;
            100u8
        } else {
            item.record[6]
        };
        let reroll_left = if item.record[7] == 0 {
            item.record[7] = 5;
            5u8
        } else {
            item.record[7]
        };
        let mut types = [1i16, 2i16, 3i16, 4i16];
        let mut values = [100i16, 150i16, 200i16, 250i16];
        for i in 0..4 {
            let t_off = 29 + i * 2;
            let v_off = 37 + i * 2;
            let existing_t = i16::from_le_bytes([item.record[t_off], item.record[t_off + 1]]);
            let existing_v = i16::from_le_bytes([item.record[v_off], item.record[v_off + 1]]);
            if existing_t != 0 {
                types[i] = existing_t;
                values[i] = existing_v;
            } else {
                item.record[t_off..t_off + 2].copy_from_slice(&types[i].to_le_bytes());
                item.record[v_off..v_off + 2].copy_from_slice(&values[i].to_le_bytes());
            }
        }

        self.repository
            .update_inventory(character_id, character.inventory)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            ItemIdentifyPacket {
                slot: item_slot,
                power,
                reroll_left,
                types,
                values,
            }
            .encode(),
        ])
    }

    async fn handle_item_reroll(
        &self,
        session: &GameSession,
        item_slot: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let idx = item_slot as usize;
        if item_slot < 0
            || idx >= character.inventory.items.len()
            || character.inventory.items[idx].item_id <= 0
            || character.inventory.items[idx].amount <= 0
        {
            return Ok(vec![
                ItemRerollPacket {
                    result: 0,
                    item: SerializedItemRow::default(),
                    stones: Vec::new(),
                }
                .encode(),
            ]);
        }

        let item_rec = &mut character.inventory.items[idx];
        item_rec.sync_record();
        if item_rec.record.len() < 45 {
            item_rec.record.resize(69, 0);
        }
        if item_rec.record[7] == 0 {
            return Ok(vec![
                ItemRerollPacket {
                    result: 0,
                    item: SerializedItemRow::from_item_record(item_slot as u16, item_rec),
                    stones: Vec::new(),
                }
                .encode(),
            ]);
        }
        item_rec.record[7] = item_rec.record[7].saturating_sub(1);
        for i in 0..4 {
            let v_off = 37 + i * 2;
            let cur = u16::from_le_bytes([item_rec.record[v_off], item_rec.record[v_off + 1]]);
            let next = cur.saturating_add(25);
            item_rec.record[v_off..v_off + 2].copy_from_slice(&next.to_le_bytes());
        }
        let item = SerializedItemRow::from_item_record(item_slot as u16, item_rec);

        self.repository
            .update_inventory(character_id, character.inventory)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            ItemRerollPacket {
                result: 1,
                item,
                stones: Vec::new(),
            }
            .encode(),
        ])
    }

    async fn handle_item_socket_in(
        &self,
        session: &GameSession,
        item_slot: i16,
        socket_slot: u8,
        chip_item_id: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let idx = item_slot as usize;
        let cost = 100i64;
        if item_slot < 0
            || idx >= character.inventory.items.len()
            || socket_slot >= 5
            || chip_item_id <= 0
            || character.inventory_bits < cost
        {
            return Ok(Vec::new());
        }
        let item = &mut character.inventory.items[idx];
        if item.item_id <= 0 || item.amount <= 0 {
            return Ok(Vec::new());
        }
        item.sync_record();
        if item.record.len() < 29 {
            item.record.resize(69, 0);
        }
        let off = 9 + usize::from(socket_slot) * 4;
        let existing_chip = i32::from_le_bytes([
            item.record[off],
            item.record[off + 1],
            item.record[off + 2],
            item.record[off + 3],
        ]);
        if existing_chip != 0 {
            return Ok(Vec::new());
        }
        item.record[off..off + 4].copy_from_slice(&chip_item_id.to_le_bytes());

        let new_bits = character.inventory_bits.saturating_sub(cost);
        character.inventory.bits = new_bits;
        self.repository
            .update_inventory(character_id, character.inventory)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_inventory_bits(character_id, new_bits).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            ItemSocketInPacket {
                money: new_bits as i32,
            }
            .encode(),
        ])
    }

    async fn handle_item_socket_out(
        &self,
        session: &GameSession,
        item_slot: i16,
        socket_slot: u8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let idx = item_slot as usize;
        let cost = 100i64;
        if item_slot < 0
            || idx >= character.inventory.items.len()
            || socket_slot >= 5
            || character.inventory_bits < cost
        {
            return Ok(Vec::new());
        }
        let item = &mut character.inventory.items[idx];
        if item.item_id <= 0 || item.amount <= 0 {
            return Ok(Vec::new());
        }
        item.sync_record();
        if item.record.len() < 29 {
            item.record.resize(69, 0);
        }
        let off = 9 + usize::from(socket_slot) * 4;
        let existing_chip = i32::from_le_bytes([
            item.record[off],
            item.record[off + 1],
            item.record[off + 2],
            item.record[off + 3],
        ]);
        if existing_chip == 0 {
            return Ok(Vec::new());
        }
        item.record[off..off + 4].copy_from_slice(&0i32.to_le_bytes());

        let new_bits = character.inventory_bits.saturating_sub(cost);
        character.inventory.bits = new_bits;
        self.repository
            .update_inventory(character_id, character.inventory)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_inventory_bits(character_id, new_bits).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            ItemSocketOutPacket {
                money: new_bits as i32,
            }
            .encode(),
        ])
    }

    async fn handle_item_socket_identify(
        &self,
        session: &GameSession,
        item_slot: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let idx = item_slot as usize;
        let cost = 100i64;
        if item_slot < 0
            || idx >= character.inventory.items.len()
            || character.inventory_bits < cost
        {
            return Ok(Vec::new());
        }
        let item = &mut character.inventory.items[idx];
        if item.item_id <= 0 || item.amount <= 0 {
            return Ok(Vec::new());
        }
        item.sync_record();
        if item.record.len() < 9 {
            item.record.resize(69, 0);
        }
        if item.record[6] == 0 {
            item.record[6] = 100;
        }
        let power = item.record[6];

        let new_bits = character.inventory_bits.saturating_sub(cost);
        character.inventory.bits = new_bits;
        self.repository
            .update_inventory(character_id, character.inventory)
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_inventory_bits(character_id, new_bits).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            ItemSocketIdentifyPacket {
                power,
                money: new_bits as i32,
            }
            .encode(),
        ])
    }

    async fn handle_item_return(
        &self,
        session: &GameSession,
        item_slot: i16,
        count: u16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        if item_slot < 0 || count == 0 {
            return Ok(Vec::new());
        }
        let idx = item_slot as usize;
        let Some(existing) = character.inventory.items.get(idx) else {
            return Ok(Vec::new());
        };
        if existing.item_id <= 0 || existing.amount < i32::from(count) {
            return Ok(Vec::new());
        }

        let item_assets = self
            .repository
            .item_assets().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let unit_price = resolve_sell_unit_price(None, &item_assets, existing.item_id, true);
        let Some((refund, _, _)) =
            apply_sell_delta(&mut character.inventory, None, idx, count, unit_price)
        else {
            return Ok(Vec::new());
        };

        let new_bits = effective_inventory_bits(&character).saturating_add(refund);
        sync_bits_and_inventory(&*self.repository, &mut character, new_bits).await?;

        Ok(vec![
            ItemReturnPacket {
                received_bits: refund.clamp(0, i32::MAX as i64) as i32,
                previous_bits: new_bits,
            }
            .encode(),
        ])
    }

    async fn handle_load_gift_storage(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        Ok(vec![
            ItemStoragePacket {
                opcode: odmo_protocol::opcode::game::LOAD_GIFT_STORAGE,
                items: character.gift_storage.clone(),
            }
            .encode(),
        ])
    }

    async fn handle_gift_storage_retrieve(
        &self,
        session: &GameSession,
        item_slot: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let idx = item_slot as usize;
        let mut gifts = character.gift_storage.clone();
        if item_slot < 0 || idx >= gifts.len() || gifts[idx].item_id <= 0 {
            return Ok(vec![GiftStorageRetrievePacket { result: 0 }.encode()]);
        }

        // Move the gift item into the regular inventory if there's room.
        let mut inventory = character.inventory.clone();
        let target_slot = inventory.items.iter().position(|i| i.item_id == 0);
        let Some(target_slot) = target_slot else {
            return Ok(vec![GiftStorageRetrievePacket { result: 0 }.encode()]);
        };

        let claimed = std::mem::replace(&mut gifts[idx], odmo_types::ItemRecord::new(0, 0));
        inventory.items[target_slot] = claimed;

        self.repository
            .update_inventory(character_id, inventory).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_gift_storage(character_id, gifts).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![GiftStorageRetrievePacket { result: 1 }.encode()])
    }

    async fn handle_load_reward_storage(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let reward_ids: Vec<u32> = character
            .reward_storage
            .iter()
            .filter(|item| item.item_id > 0)
            .map(|item| item.item_id as u32)
            .collect();
        let mut writer = odmo_protocol::writer::PacketWriter::new(
            odmo_protocol::opcode::game::LOAD_REWARD_STORAGE,
        );
        writer.write_u32(reward_ids.len() as u32);
        for id in reward_ids {
            writer.write_u32(id);
        }
        Ok(vec![writer.finalize()])
    }

    async fn handle_recompense_gain(
        &self,
        session: &GameSession,
        reward_id: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        // Find the reward by id (treated as the slot index for now since we don't
        // yet have a proper reward catalog).
        let mut rewards = character.reward_storage.clone();
        let idx = reward_id as usize;
        if reward_id < 0 || idx >= rewards.len() || rewards[idx].item_id <= 0 {
            return Ok(vec![RecompenseGainPacket { result: 0 }.encode()]);
        }

        // Move the reward into inventory if room.
        let mut inventory = character.inventory.clone();
        let target_slot = inventory.items.iter().position(|i| i.item_id == 0);
        let Some(target_slot) = target_slot else {
            return Ok(vec![RecompenseGainPacket { result: 0 }.encode()]);
        };

        let claimed = std::mem::replace(&mut rewards[idx], odmo_types::ItemRecord::new(0, 0));
        inventory.items[target_slot] = claimed;

        self.repository
            .update_inventory(character_id, inventory).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_reward_storage(character_id, rewards).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![RecompenseGainPacket { result: 1 }.encode()])
    }

    async fn handle_tamer_shop_buy(
        &self,
        session: &GameSession,
        item_id: i32,
        amount: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        if amount <= 0 {
            return Ok(Vec::new());
        }

        // Find the listing across all known characters.
        let mut bought_listing: Option<odmo_types::ConsignedShopListing> = None;
        let owners = self
            .repository
            .search_characters_by_name("", 1024).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let mut owner_id = 0u64;
        for owner in &owners {
            if owner.id == character_id {
                continue;
            }
            if let Some(listing) = owner
                .tamer_shop_listings
                .iter()
                .find(|l| l.item_id == item_id && l.amount >= amount)
            {
                bought_listing = Some(listing.clone());
                owner_id = owner.id;
                break;
            }
        }

        let Some(listing) = bought_listing else {
            let mut writer = odmo_protocol::writer::PacketWriter::new(
                odmo_protocol::opcode::game::TAMER_SHOP_BUY,
            );
            writer.write_u8(0);
            return Ok(vec![writer.finalize()]);
        };

        let Some(total_cost) = listing
            .price_per_unit
            .checked_mul(amount as i64)
            .filter(|&cost| listing.price_per_unit >= 0 && cost >= 0)
        else {
            let mut writer = odmo_protocol::writer::PacketWriter::new(
                odmo_protocol::opcode::game::TAMER_SHOP_BUY,
            );
            writer.write_u8(0);
            return Ok(vec![writer.finalize()]);
        };
        if character.inventory_bits < total_cost {
            let mut writer = odmo_protocol::writer::PacketWriter::new(
                odmo_protocol::opcode::game::TAMER_SHOP_BUY,
            );
            writer.write_u8(0);
            return Ok(vec![writer.finalize()]);
        }

        // Validate seller and reserve inventory space before debiting buyer bits.
        let new_bits = character.inventory_bits.saturating_sub(total_cost);
        let mut inventory = character.inventory.clone();
        let target_slot = inventory.items.iter().position(|i| i.item_id == 0);
        let Some(target_slot) = target_slot else {
            let mut writer = odmo_protocol::writer::PacketWriter::new(
                odmo_protocol::opcode::game::TAMER_SHOP_BUY,
            );
            writer.write_u8(0);
            return Ok(vec![writer.finalize()]);
        };
        let Some(seller) = self
            .repository
            .character_by_id(owner_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
        else {
            let mut writer = odmo_protocol::writer::PacketWriter::new(
                odmo_protocol::opcode::game::TAMER_SHOP_BUY,
            );
            writer.write_u8(0);
            return Ok(vec![writer.finalize()]);
        };
        if !seller
            .tamer_shop_listings
            .iter()
            .any(|l| l.item_id == item_id && l.amount >= amount)
        {
            let mut writer = odmo_protocol::writer::PacketWriter::new(
                odmo_protocol::opcode::game::TAMER_SHOP_BUY,
            );
            writer.write_u8(0);
            return Ok(vec![writer.finalize()]);
        }

        inventory.items[target_slot] = odmo_types::ItemRecord::new(item_id, amount as i32);

        self.repository
            .update_inventory(character_id, inventory).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_inventory_bits(character_id, new_bits).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        // Deduct from the seller's listing and credit them.
        let mut listings = seller.tamer_shop_listings.clone();
        if let Some(l) = listings.iter_mut().find(|l| l.item_id == item_id) {
            l.amount = (l.amount - amount).max(0);
        }
        listings.retain(|l| l.amount > 0);
        self.repository
            .update_tamer_shop(owner_id, listings).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_inventory_bits(owner_id, seller.inventory_bits.saturating_add(total_cost))
            .await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let mut writer =
            odmo_protocol::writer::PacketWriter::new(odmo_protocol::opcode::game::TAMER_SHOP_BUY);
        writer.write_u8(1);
        Ok(vec![writer.finalize()])
    }

    // ----- Hatch slice ----------------------------------------------------------------

    async fn handle_hatch_insert_egg(
        &self,
        session: &GameSession,
        inven_slot: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let encode_hatch_fail = |handler: u32, fail_type: u8| {
            let mut writer = odmo_protocol::writer::PacketWriter::new(
                odmo_protocol::opcode::game::HATCH_FAILURE,
            );
            writer.write_u32(handler);
            writer.write_u8(fail_type);
            writer.finalize()
        };

        let idx = inven_slot as usize;
        if idx >= character.inventory.items.len() {
            return Ok(vec![encode_hatch_fail(character.general_handler, 0)]);
        }
        let egg = character.inventory.items[idx].clone();
        if egg.item_id <= 0 || egg.amount <= 0 {
            return Ok(vec![encode_hatch_fail(character.general_handler, 0)]);
        }

        // Reject if an egg is already inserted.
        if character.hatch_state.egg_inserted {
            return Ok(vec![encode_hatch_fail(character.general_handler, 1)]);
        }

        // Consume one egg from inventory and store it in the incubator.
        if consume_inventory_item_at(&mut character.inventory, idx, 1).is_none() {
            return Ok(vec![encode_hatch_fail(character.general_handler, 0)]);
        }
        let inventory = character.inventory.clone();
        let mut hatch = character.hatch_state.clone();
        hatch.egg_inserted = true;
        hatch.egg_item_id = egg.item_id;
        hatch.increase_level = 0;
        hatch.backup_active = false;

        self.repository
            .update_inventory(character_id, inventory.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_hatch_state(character_id, hatch).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            LoadInventoryPacket {
                inventory,
                inventory_type: InventoryType::Inventory,
            }
            .encode(),
        ])
    }

    async fn handle_hatch_increase(
        &self,
        session: &GameSession,
        data_level: i8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        if !character.hatch_state.egg_inserted {
            let mut writer = odmo_protocol::writer::PacketWriter::new(
                odmo_protocol::opcode::game::HATCH_FAILURE,
            );
            writer.write_u32(character.general_handler);
            writer.write_u8(1);
            return Ok(vec![writer.finalize()]);
        }

        let mut hatch = character.hatch_state.clone();
        hatch.increase_level = hatch.increase_level.saturating_add(data_level.max(1)).min(5);

        self.repository
            .update_hatch_state(character_id, hatch.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let mut writer =
            odmo_protocol::writer::PacketWriter::new(odmo_protocol::opcode::game::HATCH_INCREASE);
        writer.write_u32(character.general_handler);
        writer.write_u8(hatch.increase_level.max(0) as u8);
        Ok(vec![writer.finalize()])
    }

    async fn handle_hatch_finish(
        &self,
        session: &GameSession,
        name: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        if !character.hatch_state.egg_inserted {
            let mut writer = odmo_protocol::writer::PacketWriter::new(
                odmo_protocol::opcode::game::HATCH_FAILURE,
            );
            writer.write_u32(character.general_handler);
            writer.write_u8(0);
            return Ok(vec![writer.finalize()]);
        }

        // Find an empty partner slot.
        let mut partner_slots = character.partner_slots.clone();
        let next_slot =
            (1..=character.digimon_slots).find(|s| !partner_slots.iter().any(|p| p.slot == *s));

        let Some(slot) = next_slot else {
            let mut writer = odmo_protocol::writer::PacketWriter::new(
                odmo_protocol::opcode::game::HATCH_FAILURE,
            );
            writer.write_u32(character.general_handler);
            writer.write_u8(1);
            return Ok(vec![writer.finalize()]);
        };

        let hatch_level = character.hatch_state.increase_level.clamp(1, 5) as u8;
        let digimon_type = match character.hatch_state.egg_item_id {
            7001 => 31_049,
            _ => odmo_types::DEFAULT_PARTNER_MODEL_ID,
        };
        let evolutions = self
            .repository
            .evolution_assets().await
            .ok()
            .and_then(|assets| assets.into_iter().find(|asset| asset.base_type == digimon_type))
            .map(|asset| {
                asset
                    .lines
                    .into_iter()
                    .enumerate()
                    .map(|(idx, line)| {
                        let base_unlocked = idx == 0
                            || (line.enabled != 0
                                && line.unlock_level <= 1
                                && line.unlock_quest_id == 0
                                && line.unlock_item_section == 0
                                && line.open_qualification == 0);
                        odmo_types::PartnerEvolutionSnapshot {
                            evolution_type: line.type_id,
                            unlocked: u8::from(base_unlocked),
                            skill_points: if idx == 0 { 5 } else { 0 },
                            skill_levels: if idx == 0 {
                                vec![1, 1, 1, 0, 0, 0, 0]
                            } else {
                                vec![0; 7]
                            },
                            max_skill_levels: if idx == 0 {
                                vec![15, 15, 15, 0, 0, 0, 0]
                            } else {
                                vec![0; 7]
                            },
                            ..odmo_types::PartnerEvolutionSnapshot::default()
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let new_partner = odmo_types::PartnerSlotSnapshot {
            slot,
            digimon_type,
            model: digimon_type,
            level: 1,
            name: name.clone(),
            hatch_grade: hatch_level,
            evolutions,
            ..odmo_types::PartnerSlotSnapshot::default()
        };
        partner_slots.push(new_partner.clone());

        // Clear the incubator and persist the new partner roster.
        let mut hatch = character.hatch_state.clone();
        hatch.egg_inserted = false;
        hatch.egg_item_id = 0;
        hatch.increase_level = 0;
        hatch.backup_active = false;

        self.repository
            .update_hatch_state(character_id, hatch).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_partner_roster(character_id, character.partner_current_slot, partner_slots).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let wire_slot =
            odmo_types::roster_slot_to_wire_tactics_slot(character.partner_current_slot, slot)
                .unwrap_or(slot);
        let mut writer =
            odmo_protocol::writer::PacketWriter::new(odmo_protocol::opcode::game::HATCH_FINISH);
        writer.write_u32(u32::from(wire_slot));
        writer.write_u32(0);
        writer.write_i32(new_partner.digimon_type);
        writer.write_modern_utf8_string(&new_partner.name);
        writer.write_i16(new_partner.size);
        writer.write_i64(0);
        writer.write_u64(0);
        writer.write_u16(new_partner.level as u16);
        // 18 x u64 (144B) stats block
        for stat in [
            new_partner.hp,
            new_partner.ds,
            new_partner.de,
            new_partner.at,
            new_partner.current_hp,
            new_partner.current_ds,
            new_partner.fs,
            0,
            new_partner.ev,
            new_partner.cc,
            new_partner.ms,
            new_partner.as_value,
            new_partner.ar,
            new_partner.ht,
            0,
            0,
            0,
            new_partner.bl,
        ] {
            writer.write_u64(stat.max(0) as u64);
        }
        writer.write_u8(new_partner.hatch_grade);
        writer.write_i32(new_partner.model);
        let evo_cnt = new_partner.evolutions.len().min(18);
        writer.write_u8(evo_cnt as u8);
        for evo in new_partner.evolutions.iter().take(evo_cnt) {
            writer.write_bytes(&odmo_protocol::encode_evo_unit_28(evo));
        }
        writer.write_u16(new_partner.clone_level);
        writer.write_bytes(&[0u8; 14]);
        writer.write_bytes(&[0u8; 14]);
        Ok(vec![writer.finalize()])
    }

    async fn handle_hatch_remove_egg(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut hatch = character.hatch_state.clone();
        hatch.egg_inserted = false;
        hatch.egg_item_id = 0;
        hatch.increase_level = 0;
        hatch.backup_active = false;
        self.repository
            .update_hatch_state(character_id, hatch).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        Ok(Vec::new())
    }

    async fn handle_hatch_backup_insert(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        if !character.hatch_state.egg_inserted {
            return Ok(Vec::new());
        }
        let mut hatch = character.hatch_state.clone();
        hatch.backup_active = true;
        self.repository
            .update_hatch_state(character_id, hatch).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        Ok(Vec::new())
    }

    async fn handle_hatch_backup_cancel(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut hatch = character.hatch_state.clone();
        hatch.backup_active = false;
        self.repository
            .update_hatch_state(character_id, hatch).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        Ok(Vec::new())
    }

    async fn handle_incubator_close(
        &self,
        _session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        // Pure UI close — no state changes required.
        Ok(Vec::new())
    }

    // ----- Digimon archive slice -----------------------------------------------------

    async fn handle_digimon_archive_move(
        &self,
        session: &GameSession,
        slot1: i32,
        slot2: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        fn resolve_archive_move_slots(slot1: i32, slot2: i32) -> Option<(u8, u8, i32, i32)> {
            if (1..=6).contains(&slot1) && slot2 >= 1000 {
                let archive = (slot2 - 1000).clamp(0, i32::from(u8::MAX)) as u8;
                Some((slot1 as u8, archive, slot1, slot2))
            } else if slot1 >= 1000 && (1..=6).contains(&slot2) {
                let archive = (slot1 - 1000).clamp(0, i32::from(u8::MAX)) as u8;
                Some((slot2 as u8, archive, slot2, slot1))
            } else if (1..=6).contains(&slot1) && slot2 < 0 {
                let archive = (-slot2).clamp(0, i32::from(u8::MAX)) as u8;
                Some((slot1 as u8, archive, slot1, slot2))
            } else if slot1 < 0 && (1..=6).contains(&slot2) {
                let archive = (-slot1).clamp(0, i32::from(u8::MAX)) as u8;
                Some((slot2 as u8, archive, slot1, slot2))
            } else {
                None
            }
        }

        let mut archive = character.digimon_archive.clone();
        let mut roster = character.partner_slots.clone();
        let (out_slot1, out_slot2) = match resolve_archive_move_slots(slot1, slot2) {
            Some((tactics_wire, archive_slot, out1, out2)) => {
                if let Some(roster_slot) = odmo_types::wire_tactics_slot_to_roster_slot(
                    character.partner_current_slot,
                    tactics_wire,
                ) {
                    let roster_pos = roster.iter().position(|p| p.slot == roster_slot);
                    let archive_pos = archive.iter().position(|e| e.archive_slot == archive_slot);
                    match (roster_pos, archive_pos) {
                        (Some(r_idx), Some(a_idx)) => {
                            let out_partner = roster.remove(r_idx);
                            let mut in_entry = archive.remove(a_idx);
                            in_entry.partner.slot = roster_slot;
                            roster.push(in_entry.partner);
                            archive.push(odmo_types::DigimonArchiveEntry {
                                archive_slot,
                                partner: out_partner,
                            });
                        }
                        (Some(r_idx), None) => {
                            let partner = roster.remove(r_idx);
                            archive.push(odmo_types::DigimonArchiveEntry {
                                archive_slot,
                                partner,
                            });
                        }
                        (None, Some(a_idx)) => {
                            let mut entry = archive.remove(a_idx);
                            entry.partner.slot = roster_slot;
                            roster.push(entry.partner);
                        }
                        (None, None) => {}
                    }
                }
                (out1, out2)
            }
            None => (slot1, slot2),
        };

        self.repository
            .update_digimon_archive(character_id, archive).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_partner_roster(character_id, character.partner_current_slot, roster).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let mut writer = odmo_protocol::writer::PacketWriter::new(
            odmo_protocol::opcode::game::DIGIMON_ARCHIVE_MOVE,
        );
        writer.write_i32(out_slot1);
        writer.write_i32(out_slot2);
        writer.write_u32(0);
        Ok(vec![writer.finalize()])
    }

    async fn handle_digimon_archive_list(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        Ok(vec![
            DigimonArchiveListPacket {
                archive_slots: character.archive_slots,
                entries: character.digimon_archive,
            }
            .encode(),
        ])
    }

    async fn handle_digimon_archive_swap(
        &self,
        session: &GameSession,
        src_arr: u8,
        dst_arr: u8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut archive = character.digimon_archive.clone();
        let src_idx = archive.iter().position(|e| e.archive_slot == src_arr);
        let dst_idx = archive.iter().position(|e| e.archive_slot == dst_arr);

        match (src_idx, dst_idx) {
            (Some(a), Some(b)) => {
                archive.swap(a, b);
                let (av, bv) = (archive[a].archive_slot, archive[b].archive_slot);
                archive[a].archive_slot = bv;
                archive[b].archive_slot = av;
            }
            (Some(a), None) => {
                archive[a].archive_slot = dst_arr;
            }
            _ => {}
        }

        self.repository
            .update_digimon_archive(character_id, archive).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let mut writer = odmo_protocol::writer::PacketWriter::new(
            odmo_protocol::opcode::game::DIGIMON_ARCHIVE_SWAP,
        );
        writer.write_u32(u32::from(src_arr));
        writer.write_u32(u32::from(dst_arr));
        Ok(vec![writer.finalize()])
    }

    // ----- Ride mode + partner rename ------------------------------------------------

    async fn handle_partner_evolution(
        &self,
        session: &GameSession,
        digimon_handler: u32,
        evolution_slot: u8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        if digimon_handler != character.partner_handler {
            return Ok(vec![DigimonEvolutionFailPacket.encode()]);
        }

        let assets = self
            .repository
            .evolution_assets().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let item_assets = self
            .repository
            .item_assets().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let digimon_assets = self
            .repository
            .digimon_assets().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let Some(active_slot_index) = character
            .partner_slots
            .iter()
            .position(|slot| slot.slot == character.partner_current_slot)
        else {
            return Ok(vec![DigimonEvolutionFailPacket.encode()]);
        };

        let active_slot_type = character.partner_slots[active_slot_index].digimon_type;
        let base_type = if character.partner_slots[active_slot_index].model > 0 {
            character.partner_slots[active_slot_index].model
        } else {
            character.partner_model
        };
        let Some(asset) = assets.iter().find(|asset| asset.base_type == base_type) else {
            return Ok(vec![DigimonEvolutionFailPacket.encode()]);
        };
        let Some(current_line) = asset
            .lines
            .iter()
            .find(|line| line.type_id == active_slot_type)
        else {
            return Ok(vec![DigimonEvolutionFailPacket.encode()]);
        };

        let Some(stage) = current_line
            .stages
            .iter()
            .find(|stage| (stage.value & 0xffff) as u8 == evolution_slot)
        else {
            return Ok(vec![DigimonEvolutionFailPacket.encode()]);
        };
        let target_type = stage.target_type;
        if target_type <= 0 {
            return Ok(vec![DigimonEvolutionFailPacket.encode()]);
        }
        let Some(target_line) = asset.lines.iter().find(|line| line.type_id == target_type) else {
            return Ok(vec![DigimonEvolutionFailPacket.encode()]);
        };
        let Some(target_snapshot) = character.partner_slots[active_slot_index]
            .evolutions
            .iter()
            .find(|evolution| evolution.evolution_type == target_type)
        else {
            return Ok(vec![DigimonEvolutionFailPacket.encode()]);
        };
        if target_line.enabled == 0 {
            return Ok(vec![DigimonEvolutionFailPacket.encode()]);
        }
        if evolution_requires_opened_slot(target_line) && (target_snapshot.unlocked & 0x01) == 0 {
            return Ok(vec![DigimonEvolutionFailPacket.encode()]);
        }
        if target_line.unlock_quest_id > 0
            && !quest_completed(&character.quest_progress, target_line.unlock_quest_id)
        {
            return Ok(vec![DigimonEvolutionFailPacket.encode()]);
        }
        if target_line.unlock_level > 0 && character.partner_level < target_line.unlock_level {
            return Ok(vec![DigimonEvolutionFailPacket.encode()]);
        }

        if target_line.open_qualification == 3 && character.xai.is_none() {
            return Ok(vec![DigimonEvolutionFailPacket.encode()]);
        }

        let mut digivice_dirty = false;
        if target_line.evolution_tree == 2 {
            let Some(lowest_partner_level) = resolve_jogress_partner_level(
                &character.partner_slots,
                character.partner_current_slot,
                target_line,
            ) else {
                return Ok(vec![DigimonEvolutionFailPacket.encode()]);
            };

            if i32::from(character.partner_level) > lowest_partner_level {
                return Ok(vec![DigimonEvolutionFailPacket.encode()]);
            }

            if !validate_and_consume_jogress_chipset(
                &item_assets,
                &mut character.digivice,
                target_line,
            ) {
                return Ok(vec![DigimonEvolutionFailPacket.encode()]);
            }
            digivice_dirty = target_line.jogress_consumable_chipset_type > 0;
        }

        let Some(cost) = evolution_resource_cost(
            &digimon_assets,
            active_slot_type,
            target_type,
            i32::from(character.partner_level),
            target_line.required_ds,
        ) else {
            return Ok(vec![DigimonEvolutionFailPacket.encode()]);
        };
        let mut resources_dirty = false;
        match cost {
            EvolutionResourceCost::Ds(required_ds) if required_ds > 0 => {
                if character.current_ds < required_ds {
                    return Ok(vec![DigimonEvolutionFailPacket.encode()]);
                }
                character.current_ds = character.current_ds.saturating_sub(required_ds);
                resources_dirty = true;
            }
            EvolutionResourceCost::XGauge(required_xgauge) if required_xgauge > 0 => {
                if character.current_xgauge < required_xgauge {
                    return Ok(vec![DigimonEvolutionFailPacket.encode()]);
                }
                character.current_xgauge -= required_xgauge;
                resources_dirty = true;
            }
            EvolutionResourceCost::Ds(_) | EvolutionResourceCost::XGauge(_) => {}
        }

        character.partner_slots[active_slot_index].digimon_type = target_type;
        character.partner_current_type = target_type;
        if resources_dirty {
            self.repository
                .update_tamer_resources(
                    character_id,
                    character.current_hp,
                    character.current_ds,
                    character.current_xgauge,
                ).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        }
        if digivice_dirty {
            self.repository
                .update_digivice(character_id, character.digivice.clone()).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        }
        self.repository
            .update_partner_roster(
                character_id,
                character.partner_current_slot,
                character.partner_slots.clone(),
            ).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let hp_rate = if character.partner_hp <= 0 {
            0
        } else {
            ((character.partner_current_hp.max(0) * 100) / character.partner_hp.max(1))
                .clamp(0, 100) as u8
        };
        let packet = DigimonEvolutionSuccessPacket {
            digimon_handler: character.partner_handler,
            tamer_handler: character.general_handler,
            new_type: target_type,
            evolution_slot,
            hp_rate,
            parts_type: 0,
        }
        .encode();
        if let Some(broadcast) = &self.broadcast {
            let _ = broadcast.send_to_visible(
                character.map_id,
                character.channel,
                character.id,
                &packet,
            );
        }
        Ok(vec![packet])
    }

    async fn handle_ride_mode_start(&self, session: &GameSession) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut writer =
            odmo_protocol::writer::PacketWriter::new(odmo_protocol::opcode::game::RIDE_MODE_START);
        writer.write_u32(character.partner_handler);
        writer.write_u32(character.general_handler);
        let packet = writer.finalize();
        if let Some(broadcast) = &self.broadcast {
            let _ = broadcast.send_to_visible(
                character.map_id,
                character.channel,
                character.id,
                &packet,
            );
        }
        Ok(vec![packet])
    }

    async fn handle_open_ride_mode(
        &self,
        session: &GameSession,
        evo_unit_idx: u32,
        item_type: i32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let Some(active_slot_index) = character
            .partner_slots
            .iter()
            .position(|slot| slot.slot == character.partner_current_slot)
        else {
            return Ok(Vec::new());
        };

        let evo_index = evo_unit_idx as usize;
        if evo_index >= character.partner_slots[active_slot_index].evolutions.len() {
            return Ok(Vec::new());
        }

        if (character.partner_slots[active_slot_index].evolutions[evo_index].unlocked & 0x08) != 0 {
            return Ok(Vec::new());
        }

        let item_assets = self
            .repository
            .item_assets().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let item_sections = item_section_index(&item_assets);
        let mut consumed_items = Vec::new();
        if !consume_items_by_section(
            &mut character.inventory,
            &item_sections,
            item_type,
            1,
            &mut consumed_items,
        ) {
            return Ok(Vec::new());
        }

        character.partner_slots[active_slot_index].evolutions[evo_index].unlocked |= 0x08;
        self.repository
            .update_inventory(character_id, character.inventory.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_partner_roster(
                character_id,
                character.partner_current_slot,
                character.partner_slots.clone(),
            ).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let mut writer =
            odmo_protocol::writer::PacketWriter::new(odmo_protocol::opcode::game::EVOLUTION_UNLOCK);
        writer.write_u16(0);
        writer.write_i32(evo_index as i32);
        writer.write_u32(1);
        Ok(vec![
            writer.finalize(),
            LoadInventoryPacket {
                inventory: character.inventory,
                inventory_type: InventoryType::Inventory,
            }
            .encode(),
        ])
    }

    async fn handle_evolution_unlock(
        &self,
        session: &GameSession,
        evolution_index: i32,
        requested_items: &[EvolutionUnlockItem],
        selected_inven_idx: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        if requested_items.is_empty() && selected_inven_idx >= 0 {
            let mut writer = odmo_protocol::writer::PacketWriter::new(
                odmo_protocol::opcode::game::CAPSULE_EVOLUTION_SLOT_RESULT,
            );
            writer.write_i16(2);
            return Ok(vec![writer.finalize()]);
        }

        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let Some(active_slot_index) = character
            .partner_slots
            .iter()
            .position(|slot| slot.slot == character.partner_current_slot)
        else {
            return Ok(Vec::new());
        };

        let evo_index = evolution_index as usize;
        if evo_index >= character.partner_slots[active_slot_index].evolutions.len() {
            return Ok(Vec::new());
        }

        if (character.partner_slots[active_slot_index].evolutions[evo_index].unlocked & 0x01) != 0 {
            return Ok(Vec::new());
        }

        let assets = self
            .repository
            .evolution_assets().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let item_assets = self
            .repository
            .item_assets().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let active_slot = &character.partner_slots[active_slot_index];
        let Some(evolution) = active_slot.evolutions.get(evo_index) else {
            return Ok(Vec::new());
        };
        let base_type = if active_slot.model > 0 {
            active_slot.model
        } else {
            character.partner_model
        };
        let Some(asset) = assets.iter().find(|asset| asset.base_type == base_type) else {
            return Ok(Vec::new());
        };
        let Some(target_line) = asset
            .lines
            .iter()
            .find(|line| line.type_id == evolution.evolution_type)
        else {
            return Ok(Vec::new());
        };

        if target_line.jogress_quest_check > 0
            && quest_in_progress(&character.quest_progress, target_line.jogress_quest_check)
        {
            return Ok(Vec::new());
        }

        if target_line.unlock_quest_id > 0
            && !quest_completed(&character.quest_progress, target_line.unlock_quest_id)
        {
            return Ok(Vec::new());
        }

        let original_inventory = character.inventory.clone();
        let mut consumed_items = Vec::new();
        if !requested_items.is_empty() {
            for requested in requested_items {
                if requested.item_id == 0 || requested.item_count == 0 {
                    character.inventory = original_inventory;
                    return Ok(Vec::new());
                }
                if !consume_items_by_type(
                    &mut character.inventory,
                    requested.item_id as i32,
                    requested.item_count as i32,
                    &mut consumed_items,
                ) {
                    character.inventory = original_inventory;
                    return Ok(Vec::new());
                }
            }
        } else {
            let required_section = target_line.unlock_item_section;
            let required_amount = target_line.unlock_item_section_amount.max(1);
            if required_section <= 0 || required_amount <= 0 {
                return Ok(Vec::new());
            }

            let item_sections = item_section_index(&item_assets);
            if !consume_items_by_section(
                &mut character.inventory,
                &item_sections,
                required_section,
                required_amount,
                &mut consumed_items,
            ) {
                return Ok(Vec::new());
            }
        }

        let updated_rows: Vec<(u16, odmo_types::ItemRecord)> = character
            .inventory
            .items
            .iter()
            .enumerate()
            .filter_map(|(idx, after)| {
                let before = original_inventory.items.get(idx)?;
                if before != after {
                    Some((idx as u16, after.clone()))
                } else {
                    None
                }
            })
            .collect();

        character.partner_slots[active_slot_index].evolutions[evo_index].unlocked |= 0x01;
        self.repository
            .update_inventory(character_id, character.inventory.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_partner_roster(
                character_id,
                character.partner_current_slot,
                character.partner_slots.clone(),
            ).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let mut writer =
            odmo_protocol::writer::PacketWriter::new(odmo_protocol::opcode::game::EVOLUTION_UNLOCK);
        writer.write_u16(updated_rows.len().min(u16::MAX as usize) as u16);
        for (slot_idx, record) in &updated_rows {
            SerializedItemRow::from_item_record(*slot_idx, record).encode_into(&mut writer);
        }
        writer.write_i32(evolution_index);
        writer.write_u32(1);
        Ok(vec![
            writer.finalize(),
            LoadInventoryPacket {
                inventory: character.inventory,
                inventory_type: InventoryType::Inventory,
            }
            .encode(),
        ])
    }

    async fn handle_ride_mode_stop(&self, session: &GameSession) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut writer =
            odmo_protocol::writer::PacketWriter::new(odmo_protocol::opcode::game::RIDE_MODE_STOP);
        writer.write_u32(character.partner_handler);
        writer.write_u32(character.general_handler);
        let packet = writer.finalize();
        if let Some(broadcast) = &self.broadcast {
            let _ = broadcast.send_to_visible(
                character.map_id,
                character.channel,
                character.id,
                &packet,
            );
        }
        Ok(vec![packet])
    }

    async fn handle_digimon_change_name(
        &self,
        session: &GameSession,
        new_name: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let trimmed = new_name.trim().to_string();
        if trimmed.is_empty() || trimmed.len() > 16 {
            return Ok(Vec::new());
        }

        self.repository
            .update_partner_name(character_id, &trimmed).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(Vec::new())
    }

    // ----- Trade slice -----------------------------------------------------------------

    async fn handle_trade_request(
        &self,
        session: &GameSession,
        target_handler: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let inviter_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let inviter = self
            .repository
            .character_by_id(inviter_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(inviter_id))?;

        // Resolve target by general_handler from the session view.
        let target_id = match session
            .viewed_characters
            .values()
            .find(|c| c.general_handler == target_handler)
        {
            Some(target) => target.id,
            None => {
                // Target not visible — emit "trade target not found" error (legacy code 1).
                return Ok(vec![TradeRequestErrorPacket { result: 1 }.encode()]);
            }
        };

        if target_id == inviter.id {
            return Ok(vec![TradeRequestErrorPacket { result: 1 }.encode()]);
        }

        // Reject if either side is already in a trade.
        {
            let runtime = self.trade_runtime.read().expect("trade runtime poisoned");
            if runtime.session_by_character.contains_key(&inviter_id)
                || runtime.session_by_character.contains_key(&target_id)
            {
                return Ok(vec![TradeRequestErrorPacket { result: 2 }.encode()]);
            }
        }

        let mut runtime = self.trade_runtime.write().expect("trade runtime poisoned");
        runtime.pending_requests.insert(inviter_id, target_id);
        drop(runtime);

        let outbound = TradeRequestSuccessPacket { target_handler }.encode();

        // Notify the target that they received a trade request.
        if let Some(broadcast) = &self.broadcast {
            let _ = broadcast.send_to(target_id, &outbound);
        }

        Ok(vec![outbound])
    }

    async fn handle_trade_accept(
        &self,
        session: &GameSession,
        accepter_handler: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let target_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let target = self
            .repository
            .character_by_id(target_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(target_id))?;

        // Find the inviter that targeted this character.
        let inviter_id = {
            let runtime = self.trade_runtime.read().expect("trade runtime poisoned");
            runtime
                .pending_requests
                .iter()
                .find(|(_, t)| **t == target_id)
                .map(|(&i, _)| i)
        };

        let Some(inviter_id) = inviter_id else {
            return Ok(vec![TradeRequestErrorPacket { result: 3 }.encode()]);
        };

        let inviter = self
            .repository
            .character_by_id(inviter_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(inviter_id))?;

        // Bootstrap the trade session.
        let session_id = {
            let mut runtime = self.trade_runtime.write().expect("trade runtime poisoned");
            runtime.pending_requests.remove(&inviter_id);
            runtime.next_session_id = runtime.next_session_id.saturating_add(1);
            let id = runtime.next_session_id;
            runtime.sessions.insert(
                id,
                TradeSession {
                    id,
                    side_a: TradeSideRuntime {
                        character_id: inviter.id,
                        handler: inviter.general_handler,
                        ..Default::default()
                    },
                    side_b: TradeSideRuntime {
                        character_id: target.id,
                        handler: target.general_handler,
                        ..Default::default()
                    },
                    confirmed_a: false,
                    confirmed_b: false,
                    final_a: false,
                    final_b: false,
                },
            );
            runtime.session_by_character.insert(inviter.id, id);
            runtime.session_by_character.insert(target.id, id);
            id
        };

        // Echo the accept packet to both sides so the trade window opens.
        let to_target = TradeAcceptPacket {
            target_handler: inviter.general_handler,
        }
        .encode();
        let to_inviter = TradeAcceptPacket {
            target_handler: target.general_handler,
        }
        .encode();
        if let Some(broadcast) = &self.broadcast {
            let _ = broadcast.send_to(inviter.id, &to_inviter);
        }
        let _ = accepter_handler;
        let _ = session_id;
        Ok(vec![to_target])
    }

    async fn handle_trade_cancel(&self, session: &GameSession) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let trade_session_id = {
            let runtime = self.trade_runtime.read().expect("trade runtime poisoned");
            runtime.session_by_character.get(&character_id).copied()
        };

        let Some(trade_session_id) = trade_session_id else {
            // Nothing to cancel; clear any pending request from this character.
            let mut runtime = self.trade_runtime.write().expect("trade runtime poisoned");
            runtime.pending_requests.remove(&character_id);
            return Ok(Vec::new());
        };

        // Tear down the session and notify the other side.
        let other_id = {
            let mut runtime = self.trade_runtime.write().expect("trade runtime poisoned");
            let other = runtime.sessions.get(&trade_session_id).map(|s| {
                if s.side_a.character_id == character_id {
                    (s.side_a.handler, s.side_b.character_id, s.side_b.handler)
                } else {
                    (s.side_b.handler, s.side_a.character_id, s.side_a.handler)
                }
            });
            runtime.sessions.remove(&trade_session_id);
            runtime.session_by_character.remove(&character_id);
            if let Some((_, other_id, _)) = other {
                runtime.session_by_character.remove(&other_id);
            }
            other.map(|(_, other_id, other_handler)| (other_id, other_handler))
        };

        if let Some((other_id, other_handler)) = other_id {
            let cancel = TradeCancelPacket {
                target_handler: other_handler,
            }
            .encode();
            if let Some(broadcast) = &self.broadcast {
                let _ = broadcast.send_to(other_id, &cancel);
            }
        }

        let mine = TradeCancelPacket { target_handler: 0 }.encode();
        Ok(vec![mine])
    }

    fn with_trade_session<F, R>(&self, character_id: u64, op: F) -> Option<R>
    where
        F: FnOnce(&mut TradeSession, bool) -> R,
    {
        let mut runtime = self.trade_runtime.write().expect("trade runtime poisoned");
        let session_id = *runtime.session_by_character.get(&character_id)?;
        let trade_session = runtime.sessions.get_mut(&session_id)?;
        let is_side_a = trade_session.side_a.character_id == character_id;
        Some(op(trade_session, is_side_a))
    }

    async fn handle_trade_add_item(
        &self,
        session: &GameSession,
        inven_pos: u16,
        amount: u16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        // Validate slot.
        let idx = inven_pos as usize;
        if idx >= character.inventory.items.len() {
            return Ok(Vec::new());
        }
        let item = character.inventory.items[idx].clone();
        if item.item_id <= 0 || item.amount <= 0 || amount == 0 || i32::from(amount) > item.amount {
            return Ok(Vec::new());
        }

        // The trade slot is implicit. We append to our side's items vec and use the
        // index as the trade_slot for the broadcast.
        let other_handler = self.with_trade_session(character_id, |sess, is_a| {
            let (mine, theirs) = if is_a {
                (&mut sess.side_a, &sess.side_b)
            } else {
                (&mut sess.side_b, &sess.side_a)
            };
            if mine.locked
                || mine
                    .items
                    .iter()
                    .any(|(_, _, _, pos)| *pos == inven_pos as i32)
            {
                return None;
            }
            let trade_slot = mine.items.len() as u8;
            mine.items
                .push((trade_slot, item.item_id, amount as i16, inven_pos as i32));
            sess.confirmed_a = false;
            sess.confirmed_b = false;
            Some((theirs.character_id, trade_slot))
        });

        let Some(Some((target_id, trade_slot))) = other_handler else {
            return Ok(Vec::new());
        };

        let other_character = self
            .repository
            .character_by_id(target_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(target_id))?;

        let mut item_record = item.record.clone();
        item_record.resize(69, 0);
        let packet = TradeAddItemPacket {
            target_handler: character.general_handler,
            item_bytes: item_record.clone(),
            trade_slot,
            inventory_slot: inven_pos,
        }
        .encode();
        let mine_packet = TradeAddItemPacket {
            target_handler: other_character.general_handler,
            item_bytes: item_record,
            trade_slot,
            inventory_slot: inven_pos,
        }
        .encode();

        if let Some(broadcast) = &self.broadcast {
            let _ = broadcast.send_to(target_id, &packet);
        }
        Ok(vec![mine_packet])
    }

    async fn handle_trade_remove_item(
        &self,
        session: &GameSession,
        trade_slot: i8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        if trade_slot < 0 {
            return Ok(Vec::new());
        }
        let trade_slot_u = trade_slot as u8;

        let result = self.with_trade_session(character_id, |sess, is_a| {
            let (mine, theirs) = if is_a {
                (&mut sess.side_a, &sess.side_b)
            } else {
                (&mut sess.side_b, &sess.side_a)
            };
            if mine.locked {
                return None;
            }
            mine.items.retain(|(slot, _, _, _)| *slot != trade_slot_u);
            sess.confirmed_a = false;
            sess.confirmed_b = false;
            Some(theirs.character_id)
        });

        let Some(Some(target_id)) = result else {
            return Ok(Vec::new());
        };

        let other_character = self
            .repository
            .character_by_id(target_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(target_id))?;

        let to_other = TradeRemoveItemPacket {
            target_handler: character.general_handler,
            trade_slot: trade_slot_u,
        }
        .encode();
        let mine = TradeRemoveItemPacket {
            target_handler: other_character.general_handler,
            trade_slot: trade_slot_u,
        }
        .encode();
        if let Some(broadcast) = &self.broadcast {
            let _ = broadcast.send_to(target_id, &to_other);
        }
        Ok(vec![mine])
    }

    async fn handle_trade_add_money(
        &self,
        session: &GameSession,
        amount: i64,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let available_bits = effective_inventory_bits(&character);
        if amount < 0 || amount > available_bits {
            return Ok(Vec::new());
        }

        let result = self.with_trade_session(character_id, |sess, is_a| {
            let (mine, theirs) = if is_a {
                (&mut sess.side_a, &sess.side_b)
            } else {
                (&mut sess.side_b, &sess.side_a)
            };
            if mine.locked {
                return None;
            }
            mine.money = amount.max(0);
            sess.confirmed_a = false;
            sess.confirmed_b = false;
            Some(theirs.character_id)
        });

        let Some(Some(target_id)) = result else {
            return Ok(Vec::new());
        };

        let other_character = self
            .repository
            .character_by_id(target_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(target_id))?;

        let money_i32 = amount.clamp(0, i32::MAX as i64) as i32;
        let to_other = TradeAddMoneyPacket {
            target_handler: character.general_handler,
            money: money_i32,
        }
        .encode();
        let mine = TradeAddMoneyPacket {
            target_handler: other_character.general_handler,
            money: money_i32,
        }
        .encode();
        if let Some(broadcast) = &self.broadcast {
            let _ = broadcast.send_to(target_id, &to_other);
        }
        Ok(vec![mine])
    }

    async fn handle_trade_confirm(&self, session: &GameSession) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let outcome = self.with_trade_session(character_id, |sess, is_a| {
            if is_a {
                sess.confirmed_a = true;
            } else {
                sess.confirmed_b = true;
            }
            let both_confirmed = sess.confirmed_a && sess.confirmed_b;
            let other_id = if is_a {
                sess.side_b.character_id
            } else {
                sess.side_a.character_id
            };
            let other_handler = if is_a {
                sess.side_b.handler
            } else {
                sess.side_a.handler
            };
            (both_confirmed, other_id, other_handler)
        });
        let Some((both_confirmed, other_id, other_handler)) = outcome else {
            return Ok(Vec::new());
        };

        let mine = TradeConfirmationPacket {
            target_handler: other_handler,
        }
        .encode();
        let to_other = TradeConfirmationPacket {
            target_handler: character.general_handler,
        }
        .encode();
        if let Some(broadcast) = &self.broadcast {
            let _ = broadcast.send_to(other_id, &to_other);
        }

        if both_confirmed {
            // Both sides confirmed — trigger the final-confirmation packets so the
            // client UI moves to the second-stage confirm screen.
            let final_mine = TradeFinalConfirmationPacket {
                target_handler: other_handler,
            }
            .encode();
            let final_other = TradeFinalConfirmationPacket {
                target_handler: character.general_handler,
            }
            .encode();
            if let Some(broadcast) = &self.broadcast {
                let _ = broadcast.send_to(other_id, &final_other);
            }

            // Apply the trade atomically and fail explicitly on storage error.
            self.commit_trade(character_id).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;

            return Ok(vec![mine, final_mine]);
        }

        Ok(vec![mine])
    }

    async fn handle_trade_lock(&self, session: &GameSession) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let other = self.with_trade_session(character_id, |sess, is_a| {
            if is_a {
                sess.side_a.locked = true;
            } else {
                sess.side_b.locked = true;
            }
            if is_a {
                (sess.side_b.character_id, sess.side_b.handler)
            } else {
                (sess.side_a.character_id, sess.side_a.handler)
            }
        });

        let Some((other_id, other_handler)) = other else {
            return Ok(Vec::new());
        };
        let _ = other_handler;

        let to_other = TradeInventoryLockPacket {
            target_handler: character.general_handler,
        }
        .encode();
        if let Some(broadcast) = &self.broadcast {
            let _ = broadcast.send_to(other_id, &to_other);
        }
        Ok(vec![
            TradeInventoryLockPacket { target_handler: 0 }.encode(),
        ])
    }

    async fn handle_trade_unlock(&self, session: &GameSession) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let other = self.with_trade_session(character_id, |sess, is_a| {
            if is_a {
                sess.side_a.locked = false;
                sess.confirmed_a = false;
            } else {
                sess.side_b.locked = false;
                sess.confirmed_b = false;
            }
            if is_a {
                (sess.side_b.character_id, sess.side_b.handler)
            } else {
                (sess.side_a.character_id, sess.side_a.handler)
            }
        });

        let Some((other_id, _)) = other else {
            return Ok(Vec::new());
        };

        let to_other = TradeInventoryUnlockPacket {
            target_handler: character.general_handler,
        }
        .encode();
        if let Some(broadcast) = &self.broadcast {
            let _ = broadcast.send_to(other_id, &to_other);
        }
        Ok(vec![
            TradeInventoryUnlockPacket { target_handler: 0 }.encode(),
        ])
    }

    /// Commit a confirmed trade: move items + bits between both sides atomically.
    /// Returns silently on any persistence error after rolling back the in-memory state.
    async fn commit_trade(&self, requesting_character_id: u64) -> anyhow::Result<()> {
        let trade_session = {
            let mut runtime = self.trade_runtime.write().expect("trade runtime poisoned");
            let Some(&id) = runtime.session_by_character.get(&requesting_character_id) else {
                return Ok(());
            };
            let Some(sess) = runtime.sessions.remove(&id) else {
                return Ok(());
            };
            runtime
                .session_by_character
                .remove(&sess.side_a.character_id);
            runtime
                .session_by_character
                .remove(&sess.side_b.character_id);
            sess
        };

        let mut a = self
            .repository
            .character_by_id(trade_session.side_a.character_id).await?
            .ok_or_else(|| anyhow::anyhow!("trade side a not found"))?;
        let mut b = self
            .repository
            .character_by_id(trade_session.side_b.character_id).await?
            .ok_or_else(|| anyhow::anyhow!("trade side b not found"))?;

        // Validate that both sides have enough bits and the inventory slots are valid.
        if a.inventory_bits < trade_session.side_a.money
            || b.inventory_bits < trade_session.side_b.money
        {
            return Ok(());
        }

        // Move items from a -> b.
        for (_, item_id, amount, src_slot) in &trade_session.side_a.items {
            let src_idx = *src_slot as usize;
            if src_idx >= a.inventory.items.len() {
                continue;
            }
            if a.inventory.items[src_idx].item_id != *item_id {
                continue;
            }
            // Remove from a.
            let removed = std::mem::replace(
                &mut a.inventory.items[src_idx],
                odmo_types::ItemRecord::new(0, 0),
            );
            // Insert into b preserving full item record metadata.
            if let Some(target_slot) = b.inventory.items.iter().position(|i| i.item_id == 0) {
                let mut moved = removed.clone();
                moved.amount = *amount as i32;
                if moved.record.len() < 69 {
                    moved.record.resize(69, 0);
                }
                moved.record[4..6].copy_from_slice(&(*amount as u16).to_le_bytes());
                b.inventory.items[target_slot] = moved;
            } else {
                // No room on b — drop the trade by re-inserting on a.
                a.inventory.items[src_idx] = removed;
                return Ok(());
            }
        }
        for (_, item_id, amount, src_slot) in &trade_session.side_b.items {
            let src_idx = *src_slot as usize;
            if src_idx >= b.inventory.items.len() {
                continue;
            }
            if b.inventory.items[src_idx].item_id != *item_id {
                continue;
            }
            let removed = std::mem::replace(
                &mut b.inventory.items[src_idx],
                odmo_types::ItemRecord::new(0, 0),
            );
            if let Some(target_slot) = a.inventory.items.iter().position(|i| i.item_id == 0) {
                let mut moved = removed.clone();
                moved.amount = *amount as i32;
                if moved.record.len() < 69 {
                    moved.record.resize(69, 0);
                }
                moved.record[4..6].copy_from_slice(&(*amount as u16).to_le_bytes());
                a.inventory.items[target_slot] = moved;
            } else {
                b.inventory.items[src_idx] = removed;
                return Ok(());
            }
        }

        // Settle bits.
        let new_a_bits = a.inventory_bits - trade_session.side_a.money + trade_session.side_b.money;
        let new_b_bits = b.inventory_bits - trade_session.side_b.money + trade_session.side_a.money;

        let inventory_a = a.inventory.clone();
        let inventory_b = b.inventory.clone();
        self.repository.update_inventory(a.id, inventory_a).await?;
        self.repository.update_inventory(b.id, inventory_b).await?;
        self.repository.update_inventory_bits(a.id, new_a_bits).await?;
        self.repository.update_inventory_bits(b.id, new_b_bits).await?;

        Ok(())
    }

    // ----- Seal slice -----------------------------------------------------------------

    async fn handle_seal_open(
        &self,
        session: &GameSession,
        seal_idx: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        if seal_idx <= 0 {
            return Ok(vec![
                SealUnsealPacket {
                    items: Vec::new(),
                    result_or_val: 1,
                }
                .encode(),
            ]);
        }
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut seal_list = character.seal_list.clone();
        let next_id = seal_list
            .seals
            .iter()
            .map(|s| s.sequential_id)
            .max()
            .unwrap_or(0)
            .saturating_add(1);

        if let Some(existing) = seal_list
            .seals
            .iter_mut()
            .find(|s| s.seal_id == seal_idx as i32)
        {
            existing.amount = existing.amount.saturating_add(1);
        } else {
            seal_list.seals.push(odmo_types::SealRecord {
                seal_id: seal_idx as i32,
                amount: 1,
                sequential_id: next_id,
                favorite: false,
            });
        }

        self.repository
            .update_seal_list(character_id, seal_list).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            SealUnsealPacket {
                items: Vec::new(),
                result_or_val: 0,
            }
            .encode(),
        ])
    }

    async fn handle_seal_close(
        &self,
        session: &GameSession,
        seal_idx: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        if seal_idx <= 0 {
            return Ok(Vec::new());
        }
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut seal_list = character.seal_list.clone();
        seal_list.seals.retain(|s| s.seal_id != seal_idx as i32);
        self.repository
            .update_seal_list(character_id, seal_list).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        // Same as 3971: the client never reads 3972 back.
        Ok(Vec::new())
    }

    async fn handle_seal_set_leader(
        &self,
        session: &GameSession,
        card_code: u16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut seal_list = character.seal_list.clone();
        let Ok(leader_id) = i16::try_from(card_code) else {
            return Ok(Vec::new());
        };
        if leader_id <= 0
            || !seal_list
                .seals
                .iter()
                .any(|s| s.seal_id == i32::from(leader_id) && s.amount > 0)
        {
            return Ok(Vec::new());
        }
        seal_list.seal_leader_id = leader_id;
        self.repository
            .update_seal_list(character_id, seal_list).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let mut writer =
            odmo_protocol::writer::PacketWriter::new(odmo_protocol::opcode::game::SEAL_SET_LEADER);
        writer.write_u32(character.general_handler);
        writer.write_u16(card_code);
        Ok(vec![writer.finalize()])
    }

    async fn handle_seal_remove_leader(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let prev_leader = character.seal_list.seal_leader_id.max(0) as u16;
        let mut seal_list = character.seal_list.clone();
        seal_list.seal_leader_id = 0;
        self.repository
            .update_seal_list(character_id, seal_list).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let mut writer = odmo_protocol::writer::PacketWriter::new(
            odmo_protocol::opcode::game::SEAL_REMOVE_LEADER,
        );
        writer.write_u32(character.general_handler);
        writer.write_u16(prev_leader);
        Ok(vec![writer.finalize()])
    }

    async fn handle_seal_set_favorite(
        &self,
        session: &GameSession,
        card_code: u16,
        bookmark: u8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut seal_list = character.seal_list.clone();
        if let Some(seal) = seal_list
            .seals
            .iter_mut()
            .find(|s| s.seal_id == card_code as i32)
        {
            seal.favorite = bookmark != 0;
        }
        self.repository
            .update_seal_list(character_id, seal_list).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let mut writer = odmo_protocol::writer::PacketWriter::new(
            odmo_protocol::opcode::game::SEAL_SET_FAVORITE,
        );
        writer.write_u16(card_code);
        writer.write_u8(bookmark);
        Ok(vec![writer.finalize()])
    }

    // ----- Encyclopedia slice ----------------------------------------------------------

    async fn handle_encyclopedia_load(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        Ok(vec![
            EncyclopediaLoadPacket {
                entries: character.encyclopedia.entries.clone(),
            }
            .encode(),
        ])
    }

    async fn handle_encyclopedia_get_reward(
        &self,
        session: &GameSession,
        digimon_id: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let mut encyclopedia = character.encyclopedia.clone();
        let target_id = digimon_id as i64;
        let entry = encyclopedia
            .entries
            .iter_mut()
            .find(|e| e.digimon_evolution_id == target_id);

        let Some(entry) = entry else {
            return Ok(Vec::new());
        };

        if !entry.reward_allowed || entry.reward_received {
            return Ok(Vec::new());
        }

        entry.reward_received = true;

        // Grant the encyclopedia completion reward into the character inventory
        // and persist both the inventory and updated encyclopedia state.
        let mut inventory = character.inventory.clone();
        if let Some(slot) = inventory.items.iter_mut().find(|item| item.item_id == 0) {
            *slot = ItemRecord::new(97_206, 10);
        } else {
            inventory.items.push(ItemRecord::new(97_206, 10));
        }
        self.repository
            .update_inventory(character_id, inventory).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_encyclopedia(character_id, encyclopedia).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            EncyclopediaReceiveRewardItemPacket {
                item_id: 97_206,
                amount: 10,
            }
            .encode(),
        ])
    }

    async fn handle_encyclopedia_deck_buff(
        &self,
        session: &GameSession,
        deck_idx: u16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        // Option 100 clears the active deck buff; valid option indices are 0..4.
        if deck_idx >= 4 && deck_idx != 100 {
            return Ok(Vec::new());
        }
        let new_buff = if deck_idx == 100 || character.active_deck_buff == deck_idx as i32 {
            0
        } else {
            deck_idx as i32
        };
        self.repository
            .update_deck_buff(character_id, new_buff).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        // The reply carries {u2 option_index; u4 value} and the client resolves it
        // through its deck-buff event. The deck-buff asset table that defines `value`
        // is not materialized server-side yet; the index is echoed from the request.
        Ok(vec![
            EncyclopediaDeckBuffUsePacket {
                option_index: deck_idx,
                value: 0,
            }
            .encode(),
        ])
    }

    async fn handle_other_tamer_detail_info(
        &self,
        session: &GameSession,
        target_handler: u32,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let target = match session
            .viewed_characters
            .values()
            .find(|character| matches_tamer_target_handler(character, target_handler))
            .cloned()
        {
            Some(found) => Some(found),
            None => match session.character_id {
                Some(character_id) => self
                    .repository
                    .character_by_id(character_id).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?
                    .filter(|character| matches_tamer_target_handler(character, target_handler)),
                None => None,
            },
        };

        let packet = if let Some(character) = target {
            let mut packet = OtherTamerDetailInfoPacket::empty(target_handler);
            packet.tamer_name = character.name.clone();
            packet.guild_name = character
                .guild
                .as_ref()
                .map(|guild| guild.name.clone())
                .unwrap_or_default();
            // Tamer scalar block: level, size, hp, ds, then the combat-stat group.
            packet.stats[0] = i32::from(character.level);
            packet.stats[1] = i32::from(character.size);
            packet.stats[2] = character.current_hp;
            packet.stats[3] = character.current_ds;
            packet.stats[4] = character.at;
            packet.stats[5] = character.de;
            packet.stats[6] = character.ms;
            packet.stats[7] = character.hp;
            packet.stats[8] = character.ds;
            packet.stats[9] = i32::from(character.current_title);
            packet.field_238 = character.model;
            let to_detail_items = |items: &[odmo_types::DigiviceItemSnapshot]| {
                items
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| item.item_id > 0 && item.amount > 0)
                    .map(|(idx, item)| odmo_protocol::game::DetailItemRecord {
                        item_id: item.item_id as u32,
                        slot: idx as u16,
                        stack: item.amount.clamp(1, u16::MAX as i32) as u16,
                        flags: [0; 4],
                        serial: 0,
                        bound: 0,
                        durability: 0,
                        grade: 0,
                        sockets: [0; 16],
                        enchant: [0; 16],
                        expire_low: 0,
                        expire_high: 0,
                        extra_a: 0,
                        extra_b: 0,
                        tag_a: 0,
                        tag_b: 0,
                    })
                    .collect::<Vec<_>>()
            };
            packet.equipment[0] = to_detail_items(&character.digivice.chipsets);
            packet.equipment[1] = to_detail_items(&character.digivice.tamer_skills);
            // Embedded partner block.
            packet.digimon.model = character.partner_model as u32;
            packet.digimon.name = character.partner_name.clone();
            packet.digimon.skills = other_tamer_detail_skills(&character);
            packet.digimon.enchants = other_tamer_detail_enchants(&character);
            packet.attributes[0] = i32::from(character.partner_level);
            packet.attributes[1] = character.partner_hp;
            packet.attributes[2] = character.partner_ds;
            packet.attributes[3] = character.partner_at;
            packet.attributes[4] = character.partner_de;
            packet.attributes[5] = i32::from(character.partner_size);
            packet
        } else {
            OtherTamerDetailInfoPacket::empty(target_handler)
        };

        Ok(vec![packet.encode()])
    }

    // ----- Arena slice -----------------------------------------------------------------

    fn handle_arena_daily_points(
        &self,
        _session: &GameSession,
        added_points: i16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        // The arena ranking table is not yet persisted. Echo the requested delta as
        // the current points total until the backing store is wired in.
        Ok(vec![
            ArenaRankingDailyUpdatePointsPacket {
                points: added_points.max(0) as i32,
            }
            .encode(),
        ])
    }

    fn handle_arena_daily_ranking(
        &self,
        _session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        // Without an arena ranking persistence layer we report 0 points and the
        // remaining minutes until midnight UTC (legacy daily reset boundary).
        let remaining = (seconds_until_next_day() as i64) / 60;
        Ok(vec![
            ArenaRankingDailyLoadPacket {
                remaining_minutes: remaining,
                points: 0,
            }
            .encode(),
        ])
    }

    async fn handle_arena_request_rank(
        &self,
        _session: &GameSession,
        ranking_type: u8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        // No ranking board is persisted yet, so the reply is a successful but
        // empty board. The status says the period has closed, which is the only
        // reading consistent with the zero renew/end timers.
        Ok(vec![
            ArenaRankingInfoPacket {
                ranking_type,
                result: 0,
                status: RANK_STATUS_END,
                point: 0,
                rank: 0,
                position_delta: 0,
                rank_position_kind: 0,
                rank_percent: 0,
                renew_sec: 0,
                end_sec: 0,
                entries: Vec::new(),
            }
            .encode(),
        ])
    }

    async fn handle_arena_request_old_rank(
        &self,
        _session: &GameSession,
        ranking_type: u8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        Ok(vec![
            ArenaOldRankingInfoPacket {
                ranking_type,
                result: 0,
                rank: 0,
                entries: Vec::new(),
            }
            .encode(),
        ])
    }

    async fn handle_arena_request_fame(
        &self,
        _session: &GameSession,
        season: u16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        // Hall-of-fame boards are archived per season; with no archive the
        // season is echoed back with an empty row list.
        Ok(vec![
            ArenaFameInfoPacket {
                season,
                result: 0,
                entries: Vec::new(),
            }
            .encode(),
        ])
    }

    async fn handle_arena_request_fame_list(
        &self,
        _session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        Ok(vec![ArenaFameSeasonListPacket::default().encode()])
    }

    async fn handle_dungeon_next_stage(
        &self,
        _session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        Ok(vec![
            DungeonArenaNextStagePacket {
                current_stage: 1,
                npc_id: 0,
                remain_time: 0,
            }
            .encode(),
        ])
    }

    async fn handle_extra_inventory_move(
        &self,
        session: &GameSession,
        extra_slot: u16,
        inventory_slot: u16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let ext_idx = extra_slot as usize;
        let inv_idx = inventory_slot as usize;

        if ext_idx >= character.extra_inventory.items.len()
            || inv_idx >= character.inventory.items.len()
        {
            return Ok(vec![
                LoadInventoryPacket {
                    inventory: character.extra_inventory,
                    inventory_type: InventoryType::ExtraInventory,
                }
                .encode(),
            ]);
        }

        let source_item = character.extra_inventory.items[ext_idx].clone();
        if source_item.item_id <= 0 || source_item.amount <= 0 {
            return Ok(vec![
                LoadInventoryPacket {
                    inventory: character.extra_inventory,
                    inventory_type: InventoryType::ExtraInventory,
                }
                .encode(),
            ]);
        }

        let dest_item = character.inventory.items[inv_idx].clone();
        if dest_item.item_id > 0 && dest_item.item_id == source_item.item_id {
            let mut merged = dest_item.clone();
            merged.amount = merged.amount.saturating_add(source_item.amount);
            merged.sync_record();
            character.inventory.items[inv_idx] = merged;
            character.extra_inventory.items[ext_idx] = ItemRecord::default();
        } else if dest_item.item_id > 0 {
            character.inventory.items[inv_idx] = source_item;
            character.extra_inventory.items[ext_idx] = dest_item;
        } else {
            character.inventory.items[inv_idx] = source_item;
            character.extra_inventory.items[ext_idx] = ItemRecord::default();
        }

        self.repository
            .update_extra_inventory(character_id, character.extra_inventory.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_inventory(character_id, character.inventory.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let updated = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        Ok(vec![
            LoadInventoryPacket {
                inventory: updated.inventory,
                inventory_type: InventoryType::Inventory,
            }
            .encode(),
            LoadInventoryPacket {
                inventory: updated.extra_inventory,
                inventory_type: InventoryType::ExtraInventory,
            }
            .encode(),
        ])
    }

    async fn handle_extra_inventory_batch_move(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        for i in 0..character.extra_inventory.items.len() {
            let item = character.extra_inventory.items[i].clone();
            if item.item_id <= 0 || item.amount <= 0 {
                continue;
            }

            let mut placed = false;
            for j in 0..character.inventory.items.len() {
                let existing = &character.inventory.items[j];
                if existing.item_id == item.item_id && existing.amount > 0 {
                    let mut merged = existing.clone();
                    merged.amount = merged.amount.saturating_add(item.amount);
                    merged.sync_record();
                    character.inventory.items[j] = merged;
                    character.extra_inventory.items[i] = ItemRecord::default();
                    placed = true;
                    break;
                }
            }

            if !placed {
                for j in 0..character.inventory.items.len() {
                    if character.inventory.items[j].item_id <= 0
                        || character.inventory.items[j].amount <= 0
                    {
                        character.inventory.items[j] = item;
                        character.extra_inventory.items[i] = ItemRecord::default();
                        break;
                    }
                }
            }
        }

        self.repository
            .update_extra_inventory(character_id, character.extra_inventory.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.repository
            .update_inventory(character_id, character.inventory.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let updated = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        Ok(vec![
            odmo_protocol::game::ExtraInventoryBatchMovePacket {
                value: 0,
                flag: 0,
                first: Vec::new(),
                second_flag: 0,
                second: Vec::new(),
            }
            .encode(),
            LoadInventoryPacket {
                inventory: updated.extra_inventory,
                inventory_type: InventoryType::ExtraInventory,
            }
            .encode(),
        ])
    }

    async fn handle_extra_inventory_sort(
        &self,
        session: &GameSession,
        category: u8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let items = match category {
            0 => {
                sort_snapshot_with_locks(&mut character.inventory, INVENTORY_MAX_SLOTS);
                self.repository
                    .update_inventory(character_id, character.inventory.clone()).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                snapshot_to_serialized_rows(&character.inventory, INVENTORY_MAX_SLOTS)
            }
            2 => {
                sort_snapshot_with_locks(&mut character.warehouse, WAREHOUSE_MAX_SLOTS);
                self.repository
                    .update_warehouse(character_id, character.warehouse.clone()).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                snapshot_to_serialized_rows(&character.warehouse, WAREHOUSE_MAX_SLOTS)
            }
            9 => match character.account_warehouse.as_mut() {
                Some(aw) => {
                    sort_snapshot_with_locks(aw, ACCOUNT_WAREHOUSE_MAX_SLOTS);
                    self.repository
                        .update_account_warehouse(character_id, aw.clone()).await
                        .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                    snapshot_to_serialized_rows(aw, ACCOUNT_WAREHOUSE_MAX_SLOTS)
                }
                None => {
                    return Ok(vec![
                        ExtraInventorySortPacket {
                            status: 1,
                            kind: category,
                            items: Vec::new(),
                        }
                        .encode(),
                    ]);
                }
            },
            11..=15 => {
                sort_snapshot_with_locks(&mut character.extra_inventory, usize::MAX);
                self.repository
                    .update_extra_inventory(character_id, character.extra_inventory.clone()).await
                    .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                snapshot_to_serialized_rows(&character.extra_inventory, usize::MAX)
            }
            _ => {
                return Ok(vec![
                    ExtraInventorySortPacket {
                        status: 1,
                        kind: category,
                        items: Vec::new(),
                    }
                    .encode(),
                ]);
            }
        };

        Ok(vec![
            ExtraInventorySortPacket {
                status: 0,
                kind: category,
                items,
            }
            .encode(),
        ])
    }

    async fn handle_inventory_sort_lock(
        &self,
        session: &GameSession,
        lock: bool,
        container: u8,
        slot: u16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let slot_idx = usize::from(slot);
        let updated = match container {
            0 => {
                ensure_container_capacity(&mut character.inventory, INVENTORY_MAX_SLOTS);
                if slot_idx < character.inventory.items.len().min(INVENTORY_MAX_SLOTS)
                    && character.inventory.items[slot_idx].item_id > 0
                {
                    set_item_sort_locked(&mut character.inventory.items[slot_idx], lock);
                    self.repository
                        .update_inventory(character_id, character.inventory).await
                        .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                    true
                } else {
                    false
                }
            }
            2 => {
                ensure_container_capacity(&mut character.warehouse, WAREHOUSE_MAX_SLOTS);
                if slot_idx < character.warehouse.items.len().min(WAREHOUSE_MAX_SLOTS)
                    && character.warehouse.items[slot_idx].item_id > 0
                {
                    set_item_sort_locked(&mut character.warehouse.items[slot_idx], lock);
                    self.repository
                        .update_warehouse(character_id, character.warehouse).await
                        .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                    true
                } else {
                    false
                }
            }
            9 => match character.account_warehouse.as_mut() {
                Some(aw) => {
                    ensure_container_capacity(aw, ACCOUNT_WAREHOUSE_MAX_SLOTS);
                    if slot_idx < aw.items.len().min(ACCOUNT_WAREHOUSE_MAX_SLOTS)
                        && aw.items[slot_idx].item_id > 0
                    {
                        set_item_sort_locked(&mut aw.items[slot_idx], lock);
                        let cloned = aw.clone();
                        self.repository
                            .update_account_warehouse(character_id, cloned).await
                            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
                        true
                    } else {
                        false
                    }
                }
                None => false,
            },
            _ => false,
        };

        Ok(vec![
            InventorySortLockResponsePacket {
                result: u32::from(!updated),
                container,
                slot,
            }
            .encode(),
        ])
    }

    async fn handle_item_cash_trade_timeout(
        &self,
        session: &GameSession,
        slot: u16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        ensure_container_capacity(&mut character.inventory, INVENTORY_MAX_SLOTS);
        let slot_idx = usize::from(slot);
        let inv_len = character.inventory.items.len().min(INVENTORY_MAX_SLOTS);
        if slot_idx >= inv_len {
            return Ok(vec![
                LoadInventoryPacket {
                    inventory: character.inventory,
                    inventory_type: InventoryType::Inventory,
                }
                .encode(),
            ]);
        }

        let item_id = character.inventory.items[slot_idx].item_id;
        let amount = character.inventory.items[slot_idx].amount;
        if item_id <= 0 || amount <= 0 {
            return Ok(vec![
                LoadInventoryPacket {
                    inventory: character.inventory,
                    inventory_type: InventoryType::Inventory,
                }
                .encode(),
            ]);
        }

        let assets = self
            .repository
            .item_assets().await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let duration_secs = assets
            .iter()
            .find(|asset| asset.item_id == item_id)
            .map(|asset| asset.usage_time_minutes)
            .filter(|&mins| mins > 0)
            .map(|mins| u32::try_from(mins).unwrap_or(u32::MAX).saturating_mul(60))
            .unwrap_or(86_400);
        let end_time = unix_timestamp().saturating_add(duration_secs);

        let item = &mut character.inventory.items[slot_idx];
        set_item_bound(item);
        if item.record.len() < ITEM_RECORD_LEN {
            item.record.resize(ITEM_RECORD_LEN, 0);
        }
        item.record[65..69].copy_from_slice(&end_time.to_le_bytes());

        self.repository
            .update_inventory(character_id, character.inventory.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        Ok(vec![
            CashTradeTimeoutPacket {
                trade: slot,
                first: item_id as u32,
                second: end_time,
            }
            .encode(),
        ])
    }

    async fn handle_extra_inventory_use(
        &self,
        session: &GameSession,
        extra_slot: u16,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let mut character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let ext_idx = extra_slot as usize;
        if ext_idx >= character.extra_inventory.items.len() {
            return Ok(vec![
                LoadInventoryPacket {
                    inventory: character.extra_inventory,
                    inventory_type: InventoryType::ExtraInventory,
                }
                .encode(),
            ]);
        }

        let item = &character.extra_inventory.items[ext_idx];
        if item.item_id <= 0 || item.amount <= 0 {
            return Ok(vec![
                LoadInventoryPacket {
                    inventory: character.extra_inventory,
                    inventory_type: InventoryType::ExtraInventory,
                }
                .encode(),
            ]);
        }

        let new_amount = item.amount - 1;
        if new_amount <= 0 {
            character.extra_inventory.items[ext_idx] = ItemRecord::default();
        } else {
            let mut updated = item.clone();
            updated.amount = new_amount;
            updated.sync_record();
            character.extra_inventory.items[ext_idx] = updated;
        }

        self.repository
            .update_extra_inventory(character_id, character.extra_inventory.clone()).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let updated = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        Ok(vec![
            odmo_protocol::game::ExtraInventoryBatchMovePacket {
                value: 0,
                flag: 0,
                first: Vec::new(),
                second_flag: 0,
                second: Vec::new(),
            }
            .encode(),
            LoadInventoryPacket {
                inventory: updated.extra_inventory,
                inventory_type: InventoryType::ExtraInventory,
            }
            .encode(),
        ])
    }

    async fn drain_social_notifications(&self, session: &GameSession) -> anyhow::Result<Vec<Vec<u8>>> {
        let Some(character_id) = session.character_id else {
            return Ok(Vec::new());
        };

        let notifications = self
            .portal_bridge
            .consume_social_notifications(character_id)
            .await?;
        Ok(notifications
            .into_iter()
            .map(|notification| match notification.kind {
                SocialNotificationKind::FriendConnect { name } => {
                    FriendConnectPacket { name }.encode()
                }
                SocialNotificationKind::MapTamerSpawn { .. }
                | SocialNotificationKind::MapTamerUnload { .. } => Vec::new(),
            })
            .filter(|packet| !packet.is_empty())
            .collect())
    }

    async fn announce_friend_connect(
        &self,
        character: &odmo_types::CharacterSummary,
    ) -> anyhow::Result<()> {
        for target_character_id in &character.friended_character_ids {
            self.portal_bridge
                .enqueue_social_notification(
                    *target_character_id,
                    SocialNotification {
                        kind: SocialNotificationKind::FriendConnect {
                            name: character.name.clone(),
                        },
                    },
                )
                .await?;
        }

        Ok(())
    }

    async fn register_map_presence(
        &self,
        session: &mut GameSession,
        character: &odmo_types::CharacterSummary,
    ) -> anyhow::Result<Vec<Vec<u8>>> {
        if session.registered_map_presence {
            return Ok(Vec::new());
        }

        let existing = self
            .portal_bridge
            .load_map_presence(character.map_id, character.channel)
            .await?;
        let mut responses = Vec::new();
        for occupant in existing
            .iter()
            .filter(|occupant| occupant.id != character.id)
            .filter(|occupant| can_see_each_other(character, occupant))
        {
            responses.push(
                LoadTamerPacket {
                    character: occupant.clone(),
                }
                .encode(),
            );
            responses.push(
                LoadBuffsPacket {
                    character: occupant.clone(),
                }
                .encode(),
            );
            session
                .viewed_characters
                .insert(occupant.id, occupant.clone());
        }

        self.portal_bridge.upsert_map_presence(character).await?;
        session.registered_map_presence = true;

        // Update broadcast sink with the character's map location
        if let Some(broadcast) = &self.broadcast {
            broadcast.update_location(character.id, character.map_id, character.channel);
        }

        Ok(responses)
    }

    async fn reconcile_map_visibility(&self, session: &mut GameSession) -> anyhow::Result<Vec<Vec<u8>>> {
        let Some(character_id) = session.character_id else {
            return Ok(Vec::new());
        };
        if !session.registered_map_presence {
            return Ok(Vec::new());
        }

        let character = self
            .repository
            .character_by_id(character_id).await?
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "character {character_id} not found during visibility reconciliation"
                )
            })?;
        let occupants = self
            .portal_bridge
            .load_map_presence(character.map_id, character.channel)
            .await?;

        let mut responses = Vec::new();
        let mut next_viewed_characters = HashMap::new();

        for occupant in occupants
            .iter()
            .filter(|occupant| occupant.id != character.id)
            .filter(|occupant| {
                map_distance(character.x, character.y, occupant.x, occupant.y)
                    <= START_TO_SEE_DISTANCE
            })
        {
            next_viewed_characters.insert(occupant.id, occupant.clone());
            if !session.viewed_characters.contains_key(&occupant.id) {
                responses.push(
                    LoadTamerPacket {
                        character: occupant.clone(),
                    }
                    .encode(),
                );
                responses.push(
                    LoadBuffsPacket {
                        character: occupant.clone(),
                    }
                    .encode(),
                );
            }
        }

        let previously_visible: Vec<u64> = session.viewed_characters.keys().copied().collect();
        for viewed_id in previously_visible {
            let should_hide = if let Some(occupant) =
                occupants.iter().find(|occupant| occupant.id == viewed_id)
            {
                map_distance(character.x, character.y, occupant.x, occupant.y)
                    >= STOP_SEEING_DISTANCE
            } else {
                true
            };

            if should_hide {
                let character_to_unload = session
                    .viewed_characters
                    .get(&viewed_id)
                    .cloned()
                    .or_else(|| {
                        occupants
                            .iter()
                            .find(|occupant| occupant.id == viewed_id)
                            .cloned()
                    })
                    .unwrap_or_else(|| {
                        let mut placeholder = odmo_types::CharacterSummary {
                            id: viewed_id,
                            ..odmo_types::CharacterSummary::default()
                        };
                        placeholder.general_handler = viewed_id.min(u32::MAX as u64) as u32;
                        placeholder.partner_handler =
                            viewed_id.saturating_add(10_000).min(u32::MAX as u64) as u32;
                        placeholder
                    });
                responses.push(
                    UnloadTamerPacket {
                        character: character_to_unload,
                    }
                    .encode(),
                );
            }
        }

        session.viewed_characters = next_viewed_characters;
        Ok(responses)
    }

    async fn reconcile_mob_visibility(&self, session: &mut GameSession) -> anyhow::Result<Vec<Vec<u8>>> {
        let Some(character_id) = session.character_id else {
            return Ok(Vec::new());
        };
        if !session.registered_map_presence {
            return Ok(Vec::new());
        }

        let _ = self
            .repository
            .character_by_id(character_id).await?
            .ok_or_else(|| {
                anyhow::anyhow!("character {character_id} not found during mob reconciliation")
            })?;

        let character = self
            .repository
            .character_by_id(character_id).await?
            .ok_or_else(|| {
                anyhow::anyhow!("character {character_id} not found during mob reconciliation")
            })?;
        let current = self
            .repository
            .mobs_by_map(character.map_id, character.channel).await?;
        let mut responses = Vec::new();
        let mut next_viewed_mobs = HashMap::new();

        for mob in current {
            if mob.current_hp <= 0 {
                continue;
            }
            if map_distance(character.x, character.y, mob.x, mob.y) > START_TO_SEE_DISTANCE {
                continue;
            }

            if !session.viewed_mobs.contains_key(&mob.id) {
                responses.push(LoadMobsPacket { mob: mob.clone() }.encode());
                if !mob.active_debuffs.is_empty() {
                    responses.push(LoadMobBuffsPacket { mob: mob.clone() }.encode());
                }
            }

            next_viewed_mobs.insert(mob.id, mob);
        }

        for mob in session.viewed_mobs.values() {
            if next_viewed_mobs.contains_key(&mob.id) {
                continue;
            }

            responses.push(UnloadMobsPacket { mob: mob.clone() }.encode());
        }

        session.viewed_mobs = next_viewed_mobs;
        Ok(responses)
    }

    async fn reconcile_drop_visibility(&self, session: &mut GameSession) -> anyhow::Result<Vec<Vec<u8>>> {
        let Some(character_id) = session.character_id else {
            return Ok(Vec::new());
        };
        if !session.registered_map_presence {
            return Ok(Vec::new());
        }

        let _ = self
            .repository
            .character_by_id(character_id).await?
            .ok_or_else(|| {
                anyhow::anyhow!("character {character_id} not found during drop reconciliation")
            })?;

        let character = self
            .repository
            .character_by_id(character_id).await?
            .ok_or_else(|| {
                anyhow::anyhow!("character {character_id} not found during drop reconciliation")
            })?;
        let current = self
            .repository
            .drops_by_map(character.map_id, character.channel).await?;
        let mut responses = Vec::new();
        let mut next_viewed_drops = HashMap::new();

        for drop in current {
            if map_distance(character.x, character.y, drop.x, drop.y) > START_TO_SEE_DISTANCE {
                continue;
            }

            if !session.viewed_drops.contains_key(&drop.id) {
                let viewer_handler = if character.general_handler == 0 {
                    character.id.min(u32::MAX as u64) as u32
                } else {
                    character.general_handler
                };
                responses.push(
                    LoadDropsPacket {
                        drop: drop.clone(),
                        viewer_handler,
                    }
                    .encode(),
                );
            }

            next_viewed_drops.insert(drop.id, drop);
        }

        for drop in session.viewed_drops.values() {
            if next_viewed_drops.contains_key(&drop.id) {
                continue;
            }

            responses.push(UnloadDropsPacket { drop: drop.clone() }.encode());
        }

        session.viewed_drops = next_viewed_drops;
        Ok(responses)
    }

    // ----- Guild slice -----------------------------------------------------------------

    async fn handle_guild_create(
        &self,
        session: &GameSession,
        guild_name: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let trimmed = guild_name.trim().to_string();
        if trimmed.is_empty() {
            return Ok(vec![
                GuildCreateFailPacket {
                    leader_name: character.name.clone(),
                    guild_name,
                }
                .encode(),
            ]);
        }

        let guild_id = {
            let mut runtime = self.guild_runtime.write().expect("guild runtime poisoned");

            // Reject if character is already in a guild or the name is taken.
            if runtime.guild_by_member.contains_key(&character.id) {
                return Ok(vec![
                    GuildCreateFailPacket {
                        leader_name: character.name.clone(),
                        guild_name: trimmed,
                    }
                    .encode(),
                ]);
            }
            if runtime
                .guilds
                .values()
                .any(|room| room.name.eq_ignore_ascii_case(&trimmed))
            {
                return Ok(vec![
                    GuildCreateFailPacket {
                        leader_name: character.name.clone(),
                        guild_name: trimmed,
                    }
                    .encode(),
                ]);
            }

            let guild_id = runtime.alloc_id();
            let creator_member = GuildRoomMember {
                character_id: character.id,
                authority: 1, // Master
                contribution: 0,
                name: character.name.clone(),
            };
            let historic_entry = odmo_types::GuildHistoricEntry {
                historic_type: 100, // Create
                date_utc_seconds: current_unix_timestamp() as u32,
                master_class: 1,
                master_name: character.name.clone(),
                member_class: 1,
                member_name: character.name.clone(),
            };
            let defaults = odmo_types::GuildSnapshot::default();
            runtime.guilds.insert(
                guild_id,
                GuildRoom {
                    id: guild_id,
                    name: trimmed.clone(),
                    level: defaults.level,
                    current_experience: defaults.current_experience,
                    notice: defaults.notice,
                    extra_slots: defaults.extra_slots,
                    rank_position: defaults.rank_position,
                    leader_id: character.id,
                    authorities: defaults.authorities,
                    members: vec![creator_member],
                    historic: vec![historic_entry],
                },
            );
            runtime.guild_by_member.insert(character.id, guild_id);
            guild_id
        };
        let guild_snapshot = self.snapshot_guild(guild_id).await;

        if let Some(ref guild) = guild_snapshot {
            self.repository
                .save_guild(guild).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        }

        let success = GuildCreateSuccessPacket {
            leader_name: character.name.clone(),
            item_slot: 0, // simplified: no item consumption yet
            guild_name: trimmed,
        }
        .encode();
        let info = guild_snapshot.as_ref().map(|guild| {
            GuildInformationPacket {
                guild: guild.clone(),
            }
            .encode()
        });
        let history = guild_snapshot.as_ref().map(|guild| {
            GuildHistoricPacket {
                entries: guild.historic.clone(),
            }
            .encode()
        });
        let rank = GuildRankPacket { position: 0 }.encode();

        let mut responses = vec![success];
        if let Some(packet) = info {
            responses.push(packet);
        }
        if let Some(packet) = history {
            responses.push(packet);
        }
        responses.push(rank);
        Ok(responses)
    }

    async fn handle_guild_delete(&self, session: &GameSession) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let (guild_id, guild_name, member_ids) = {
            let mut runtime = self.guild_runtime.write().expect("guild runtime poisoned");
            let Some(guild_id) = runtime.guild_by_member.get(&character_id).copied() else {
                return Ok(vec![]);
            };
            let Some(guild) = runtime.guilds.get(&guild_id).cloned() else {
                return Ok(vec![]);
            };
            // Only the leader can delete.
            if guild.leader_id != character_id {
                return Ok(vec![]);
            }
            runtime.guilds.remove(&guild_id);
            let member_ids: Vec<u64> = guild
                .members
                .iter()
                .map(|member| member.character_id)
                .collect();
            for member_id in &member_ids {
                runtime.guild_by_member.remove(member_id);
            }
            (guild_id, guild.name, member_ids)
        };

        self.repository
            .delete_guild(guild_id, &member_ids).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;

        let packet = GuildDeletePacket { guild_name }.encode();
        if let Some(broadcast) = &self.broadcast {
            for member_id in member_ids {
                if broadcast.is_online(member_id) {
                    let _ = broadcast.send_to(member_id, &packet);
                }
            }
        }
        Ok(vec![])
    }

    async fn handle_guild_invite(
        &self,
        session: &GameSession,
        target_name: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let inviter = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let trimmed = target_name.trim().to_string();
        if trimmed.is_empty() {
            return Ok(vec![
                GuildInviteFailPacket {
                    reason: 4, // invalid target
                    target_name,
                }
                .encode(),
            ]);
        }

        let target = match self
            .repository
            .character_by_name(&trimmed).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
        {
            Some(character) => character,
            None => {
                return Ok(vec![
                    GuildInviteFailPacket {
                        reason: 4,
                        target_name: trimmed,
                    }
                    .encode(),
                ]);
            }
        };

        let (guild_id, guild_name) = {
            let runtime = self.guild_runtime.read().expect("guild runtime poisoned");
            let Some(guild_id) = runtime.guild_by_member.get(&inviter.id).copied() else {
                return Ok(vec![
                    GuildInviteFailPacket {
                        reason: 4,
                        target_name: trimmed,
                    }
                    .encode(),
                ]);
            };
            let Some(guild) = runtime.guilds.get(&guild_id) else {
                return Ok(vec![
                    GuildInviteFailPacket {
                        reason: 4,
                        target_name: trimmed,
                    }
                    .encode(),
                ]);
            };
            // Inviter must have at least Member rank.
            if guild
                .members
                .iter()
                .find(|m| m.character_id == inviter.id)
                .map(|m| m.authority)
                .unwrap_or(5)
                > 4
            {
                return Ok(vec![
                    GuildInviteFailPacket {
                        reason: 4,
                        target_name: trimmed,
                    }
                    .encode(),
                ]);
            }
            if runtime.guild_by_member.contains_key(&target.id) {
                return Ok(vec![
                    GuildInviteFailPacket {
                        reason: 1, // already in a guild
                        target_name: trimmed,
                    }
                    .encode(),
                ]);
            }
            (guild_id, guild.name.clone())
        };

        if let Some(broadcast) = &self.broadcast
            && !broadcast.is_online(target.id)
        {
            return Ok(vec![
                GuildInviteFailPacket {
                    reason: 2, // offline
                    target_name: trimmed,
                }
                .encode(),
            ]);
        }

        // Stash the pending invite keyed by the invitee.
        {
            let mut runtime = self.guild_runtime.write().expect("guild runtime poisoned");
            runtime.pending_invites.insert(
                target.id,
                PendingGuildInvite {
                    inviter_id: inviter.id,
                    target_id: target.id,
                    guild_id,
                },
            );
        }

        // Notify the target client.
        if let Some(broadcast) = &self.broadcast {
            let invite = GuildInviteSuccessPacket {
                target_name: target.name.clone(),
                guild_id,
                guild_name: guild_name.clone(),
            }
            .encode();
            let _ = broadcast.send_to(target.id, &invite);
        }

        Ok(vec![
            GuildInviteSuccessPacket {
                target_name: target.name,
                guild_id,
                guild_name,
            }
            .encode(),
        ])
    }

    async fn handle_guild_invite_accept(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let (member_packets, target_guild_id, guild_name) = {
            let mut runtime = self.guild_runtime.write().expect("guild runtime poisoned");
            let Some(pending) = runtime.pending_invites.remove(&character.id) else {
                return Ok(vec![]);
            };
            let target_guild_id = pending.guild_id;
            let (guild_name, mem_packet, recipients) = {
                let Some(guild) = runtime.guilds.get_mut(&target_guild_id) else {
                    return Ok(vec![]);
                };
                if guild.members.len() >= 64 {
                    return Ok(vec![
                        GuildInviteFailPacket {
                            reason: 3, // capacity
                            target_name: character.name.clone(),
                        }
                        .encode(),
                    ]);
                }
                guild.members.push(GuildRoomMember {
                    character_id: character.id,
                    authority: 5, // NewMember
                    contribution: 0,
                    name: character.name.clone(),
                });
                let master_name = guild
                    .members
                    .iter()
                    .find(|m| m.character_id == guild.leader_id)
                    .map(|m| m.name.clone())
                    .unwrap_or_default();
                guild.historic.push(odmo_types::GuildHistoricEntry {
                    historic_type: 101, // Join
                    date_utc_seconds: current_unix_timestamp() as u32,
                    master_class: 1,
                    master_name,
                    member_class: 5,
                    member_name: character.name.clone(),
                });
                let mem_packet = GuildInviteAcceptPacket {
                    authority: 5,
                    member_model: (character.model.saturating_sub(80_000)).max(0) as u8,
                    character_name: character.name.clone(),
                    level: character.level,
                    map_id: character.map_id,
                    channel: character.channel,
                    guild_name: guild.name.clone(),
                }
                .encode();
                let recipients: Vec<u64> = guild
                    .members
                    .iter()
                    .map(|m| m.character_id)
                    .filter(|id| *id != character.id)
                    .collect();
                (guild.name.clone(), mem_packet, recipients)
            };
            runtime
                .guild_by_member
                .insert(character.id, target_guild_id);
            (
                recipients
                    .into_iter()
                    .map(|id| (id, mem_packet.clone()))
                    .collect::<Vec<_>>(),
                target_guild_id,
                guild_name,
            )
        };
        let guild_snapshot = self.snapshot_guild(target_guild_id).await;

        if let Some(ref guild) = guild_snapshot {
            self.repository
                .save_guild(guild).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        }

        if let Some(broadcast) = &self.broadcast {
            for (member_id, packet) in &member_packets {
                if broadcast.is_online(*member_id) {
                    let _ = broadcast.send_to(*member_id, packet);
                }
            }
            let tag_packet = GuildInviteAcceptPacket {
                authority: 0,
                member_model: 0,
                character_name: character.name.clone(),
                level: 0,
                map_id: 0,
                channel: 0,
                guild_name,
            }
            .encode();
            let _ = broadcast.send_to_visible(
                character.map_id,
                character.channel,
                character.id,
                &tag_packet,
            );
        }

        let mut responses = Vec::new();
        if let Some(guild) = guild_snapshot {
            responses.push(
                GuildInformationPacket {
                    guild: guild.clone(),
                }
                .encode(),
            );
            responses.push(
                GuildHistoricPacket {
                    entries: guild.historic,
                }
                .encode(),
            );
        }
        Ok(responses)
    }

    async fn handle_guild_invite_deny(
        &self,
        session: &GameSession,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let inviter_id = {
            let mut runtime = self.guild_runtime.write().expect("guild runtime poisoned");
            runtime
                .pending_invites
                .remove(&character.id)
                .map(|pending| pending.inviter_id)
        };

        if let (Some(inviter), Some(broadcast)) = (inviter_id, &self.broadcast)
            && broadcast.is_online(inviter)
        {
            let packet = GuildInviteDenyPacket {
                target_name: character.name.clone(),
            }
            .encode();
            let _ = broadcast.send_to(inviter, &packet);
        }
        Ok(vec![])
    }

    async fn handle_guild_kick(
        &self,
        session: &GameSession,
        target_name: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;

        let target = self
            .repository
            .character_by_name(&target_name).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let Some(target) = target else {
            return Ok(vec![]);
        };
        let target_id = target.id;

        let (target_name, member_ids, guild_name, guild_id) = {
            let mut runtime = self.guild_runtime.write().expect("guild runtime poisoned");
            let Some(guild_id) = runtime.guild_by_member.get(&character_id).copied() else {
                return Ok(vec![]);
            };
            let (target_name, member_ids, guild_name) = {
                let Some(guild) = runtime.guilds.get_mut(&guild_id) else {
                    return Ok(vec![]);
                };
                // Only the leader can kick, and cannot self-kick (must leave/disband).
                if guild.leader_id != character_id || target_id == character_id {
                    return Ok(vec![]);
                }
                let Some(idx) = guild
                    .members
                    .iter()
                    .position(|m| m.character_id == target_id)
                else {
                    return Ok(vec![]);
                };
                let master_name = guild
                    .members
                    .iter()
                    .find(|m| m.character_id == guild.leader_id)
                    .map(|m| m.name.clone())
                    .unwrap_or_default();
                let target_authority = guild.members[idx].authority;
                let target_name = guild.members[idx].name.clone();
                guild.members.remove(idx);
                guild.historic.push(odmo_types::GuildHistoricEntry {
                    historic_type: 103, // Kick
                    date_utc_seconds: current_unix_timestamp() as u32,
                    master_class: 1,
                    master_name,
                    member_class: target_authority,
                    member_name: target_name.clone(),
                });
                let member_ids: Vec<u64> = guild.members.iter().map(|m| m.character_id).collect();
                (target_name, member_ids, guild.name.clone())
            };
            runtime.guild_by_member.remove(&target_id);
            (target_name, member_ids, guild_name, guild_id)
        };
        let guild_snapshot = self.snapshot_guild(guild_id).await;

        if let Some(ref guild) = guild_snapshot {
            self.repository
                .save_guild(guild).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        }

        let packet = GuildMemberKickPacket {
            target_name: target_name.clone(),
        }
        .encode();
        if let Some(broadcast) = &self.broadcast {
            for member_id in member_ids {
                if broadcast.is_online(member_id) {
                    let _ = broadcast.send_to(member_id, &packet);
                }
            }
            if broadcast.is_online(target_id) {
                let _ = broadcast.send_to(
                    target_id,
                    &GuildDeletePacket {
                        guild_name: guild_name.clone(),
                    }
                    .encode(),
                );
            }
        }
        Ok(vec![packet])
    }

    async fn handle_guild_leave(&self, session: &GameSession) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let (guild_id, member_ids, guild_name, disbanded) = {
            let mut runtime = self.guild_runtime.write().expect("guild runtime poisoned");
            let Some(guild_id) = runtime.guild_by_member.get(&character_id).copied() else {
                return Ok(vec![]);
            };
            let (leftover, name) = {
                let Some(guild) = runtime.guilds.get_mut(&guild_id) else {
                    return Ok(vec![]);
                };
                if guild.leader_id == character_id && guild.members.len() > 1 {
                    // Leader cannot leave a non-empty guild without transferring authority.
                    return Ok(vec![]);
                }
                let member_authority = guild
                    .members
                    .iter()
                    .find(|m| m.character_id == character_id)
                    .map(|m| m.authority)
                    .unwrap_or(5);
                guild.historic.push(odmo_types::GuildHistoricEntry {
                    historic_type: 102, // Leave
                    date_utc_seconds: current_unix_timestamp() as u32,
                    master_class: member_authority,
                    master_name: character.name.clone(),
                    member_class: member_authority,
                    member_name: character.name.clone(),
                });
                guild.members.retain(|m| m.character_id != character_id);
                let leftover: Vec<u64> = guild.members.iter().map(|m| m.character_id).collect();
                (leftover, guild.name.clone())
            };
            runtime.guild_by_member.remove(&character_id);
            let disbanded = leftover.is_empty();
            if disbanded {
                runtime.guilds.remove(&guild_id);
            }
            (guild_id, leftover, name, disbanded)
        };
        let guild_snapshot = if disbanded {
            None
        } else {
            self.snapshot_guild(guild_id).await
        };

        if let Some(ref guild) = guild_snapshot {
            self.repository
                .save_guild(guild).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        } else {
            self.repository
                .delete_guild(guild_id, &[character_id]).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        }

        let packet = GuildMemberQuitPacket {
            target_name: character.name.clone(),
        }
        .encode();
        if let Some(broadcast) = &self.broadcast {
            for member_id in member_ids {
                if broadcast.is_online(member_id) {
                    let _ = broadcast.send_to(member_id, &packet);
                }
            }
        }
        Ok(vec![GuildDeletePacket { guild_name }.encode()])
    }

    async fn handle_guild_message(
        &self,
        session: &GameSession,
        message: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let character = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;

        let member_ids: Vec<u64> = {
            let runtime = self.guild_runtime.read().expect("guild runtime poisoned");
            let Some(guild_id) = runtime.guild_by_member.get(&character_id).copied() else {
                return Ok(vec![]);
            };
            runtime
                .guilds
                .get(&guild_id)
                .map(|guild| guild.members.iter().map(|m| m.character_id).collect())
                .unwrap_or_default()
        };

        let packet = GuildMessagePacket {
            sender_name: character.name.clone(),
            message,
        }
        .encode();
        if let Some(broadcast) = &self.broadcast {
            for member_id in member_ids {
                if member_id != character_id && broadcast.is_online(member_id) {
                    let _ = broadcast.send_to(member_id, &packet);
                }
            }
        }
        Ok(vec![packet])
    }

    async fn handle_guild_notice(
        &self,
        session: &GameSession,
        notice: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;

        let (member_ids, guild_id) = {
            let mut runtime = self.guild_runtime.write().expect("guild runtime poisoned");
            let Some(guild_id) = runtime.guild_by_member.get(&character_id).copied() else {
                return Ok(vec![]);
            };
            let allowed = {
                let Some(guild) = runtime.guilds.get_mut(&guild_id) else {
                    return Ok(vec![]);
                };
                // Only Master/SubMaster can change notice.
                let allowed = guild
                    .members
                    .iter()
                    .find(|m| m.character_id == character_id)
                    .map(|m| m.authority <= 2)
                    .unwrap_or(false);
                if allowed {
                    guild.notice = notice.clone();
                }
                allowed
            };
            if !allowed {
                return Ok(vec![]);
            }
            let member_ids: Vec<u64> = runtime
                .guilds
                .get(&guild_id)
                .map(|guild| guild.members.iter().map(|m| m.character_id).collect())
                .unwrap_or_default();
            (member_ids, guild_id)
        };
        let guild_snapshot = self.snapshot_guild(guild_id).await;

        if let Some(ref guild) = guild_snapshot {
            self.repository
                .save_guild(guild).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        }

        let packet = GuildNoticeUpdatePacket { notice }.encode();
        if let Some(broadcast) = &self.broadcast {
            for member_id in member_ids {
                if broadcast.is_online(member_id) {
                    let _ = broadcast.send_to(member_id, &packet);
                }
            }
        }
        Ok(vec![packet])
    }

    async fn handle_guild_history(&self, session: &GameSession) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        let entries = {
            let runtime = self.guild_runtime.read().expect("guild runtime poisoned");
            runtime
                .guild_by_member
                .get(&character_id)
                .copied()
                .and_then(|guild_id| runtime.guilds.get(&guild_id))
                .map(|guild| guild.historic.clone())
                .unwrap_or_default()
        };
        Ok(vec![GuildHistoricPacket { entries }.encode()])
    }

    async fn handle_guild_set_title(
        &self,
        session: &GameSession,
        authority_class: i32,
        title: String,
        duty: String,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        // Rank classes span 1 (Master) through 5 (NewMember).
        let authority_class =
            u8::try_from(authority_class).ok().filter(|class| (1..=5).contains(class));
        let Some(authority_class) = authority_class else {
            return Ok(vec![]);
        };
        let (member_ids, guild_id) = {
            let mut runtime = self.guild_runtime.write().expect("guild runtime poisoned");
            let Some(guild_id) = runtime.guild_by_member.get(&character_id).copied() else {
                return Ok(vec![]);
            };
            let member_ids = {
                let Some(guild) = runtime.guilds.get_mut(&guild_id) else {
                    return Ok(vec![]);
                };
                if guild.leader_id != character_id {
                    return Ok(vec![]);
                }
                if let Some(auth) = guild
                    .authorities
                    .iter_mut()
                    .find(|a| a.class == authority_class)
                {
                    auth.title = title.clone();
                    auth.duty = duty.clone();
                } else {
                    guild.authorities.push(odmo_types::GuildAuthoritySnapshot {
                        class: authority_class,
                        title: title.clone(),
                        duty: duty.clone(),
                    });
                }
                guild
                    .members
                    .iter()
                    .map(|m| m.character_id)
                    .collect::<Vec<_>>()
            };
            (member_ids, guild_id)
        };
        let guild_snapshot = self.snapshot_guild(guild_id).await;

        if let Some(ref guild) = guild_snapshot {
            self.repository
                .save_guild(guild).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        }

        let packet = GuildAuthorityUpdatePacket {
            authority_class,
            title,
            duty,
        }
        .encode();
        if let Some(broadcast) = &self.broadcast {
            for id in member_ids {
                if id != character_id && broadcast.is_online(id) {
                    let _ = broadcast.send_to(id, &packet);
                }
            }
        }
        Ok(vec![packet])
    }

    async fn handle_guild_authority(
        &self,
        session: &GameSession,
        target_name: String,
        new_authority: u8,
    ) -> Result<Vec<Vec<u8>>, GameFlowError> {
        let character_id = session.character_id.ok_or(GameFlowError::Unauthenticated)?;
        if !(1..=5).contains(&new_authority) {
            return Ok(vec![]);
        }

        let target = self
            .repository
            .character_by_name(&target_name).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        let Some(target) = target else {
            return Ok(vec![]);
        };
        let target_id = target.id;

        let (member_ids, member_name, opcode, guild_id) = {
            let mut runtime = self.guild_runtime.write().expect("guild runtime poisoned");
            let Some(guild_id) = runtime.guild_by_member.get(&character_id).copied() else {
                return Ok(vec![]);
            };
            let (member_ids, name, opcode) = {
                let Some(guild) = runtime.guilds.get_mut(&guild_id) else {
                    return Ok(vec![]);
                };
                // Only the leader can promote/demote, and cannot demote themselves.
                if guild.leader_id != character_id || target_id == character_id {
                    return Ok(vec![]);
                }
                if !guild.members.iter().any(|m| m.character_id == target_id) {
                    return Ok(vec![]);
                }
                let actor_name = guild
                    .members
                    .iter()
                    .find(|m| m.character_id == character_id)
                    .map(|m| m.name.clone())
                    .unwrap_or_default();
                if new_authority == 1 && target_id != character_id {
                    if let Some(old_leader) = guild
                        .members
                        .iter_mut()
                        .find(|m| m.character_id == character_id)
                    {
                        old_leader.authority = 2;
                    }
                    guild.leader_id = target_id;
                }
                let target_member = guild
                    .members
                    .iter_mut()
                    .find(|m| m.character_id == target_id)
                    .expect("target checked above");
                target_member.authority = new_authority;
                let name = target_member.name.clone();
                guild.historic.push(odmo_types::GuildHistoricEntry {
                    historic_type: new_authority,
                    date_utc_seconds: current_unix_timestamp() as u32,
                    master_class: 1,
                    master_name: actor_name,
                    member_class: new_authority,
                    member_name: name.clone(),
                });
                let opcode = match new_authority {
                    1 => odmo_protocol::opcode::game::GUILD_AUTHORITY_MASTER,
                    2 => odmo_protocol::opcode::game::GUILD_AUTHORITY_SUBMASTER,
                    3 => odmo_protocol::opcode::game::GUILD_AUTHORITY_DATS,
                    4 => odmo_protocol::opcode::game::GUILD_AUTHORITY_MEMBER,
                    _ => odmo_protocol::opcode::game::GUILD_AUTHORITY_NEW_MEMBER,
                };
                let member_ids: Vec<u64> = guild.members.iter().map(|m| m.character_id).collect();
                (member_ids, name, opcode)
            };
            (member_ids, name, opcode, guild_id)
        };
        let guild_snapshot = self.snapshot_guild(guild_id).await;

        if let Some(ref guild) = guild_snapshot {
            self.repository
                .save_guild(guild).await
                .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        }

        let packet = GuildPromotionDemotionPacket {
            opcode,
            member_name: member_name.clone(),
        }
        .encode();
        if let Some(broadcast) = &self.broadcast {
            for id in member_ids {
                if id != character_id && broadcast.is_online(id) {
                    let _ = broadcast.send_to(id, &packet);
                }
            }
        }
        Ok(vec![packet])
    }

    async fn snapshot_guild(
        &self,
        guild_id: u32,
    ) -> Option<odmo_types::GuildSnapshot> {
        let guild = {
            let runtime = self.guild_runtime.read().expect("guild runtime poisoned");
            runtime.guilds.get(&guild_id).cloned()
        }?;
        let mut members = Vec::with_capacity(guild.members.len());
        for member in &guild.members {
            let stored = self
                .repository
                .character_by_id(member.character_id)
                .await
                .ok()
                .flatten();
            let is_online = self
                .broadcast
                .as_ref()
                .is_some_and(|b| b.is_online(member.character_id));
            members.push(odmo_types::GuildMemberSnapshot {
                character_id: member.character_id,
                authority: member.authority,
                contribution: member.contribution,
                character_name: member.name.clone(),
                character_level: stored.as_ref().map_or(1, |c| c.level),
                character_model: stored
                    .as_ref()
                    .map_or(odmo_types::DEFAULT_TAMER_MODEL_ID, |c| c.model),
                map_id: stored
                    .as_ref()
                    .map_or(odmo_types::DEFAULT_START_MAP_ID, |c| c.map_id),
                channel: stored.as_ref().map_or(0, |c| c.channel),
                state: if is_online {
                    odmo_types::CharacterConnectionState::Ready
                } else {
                    odmo_types::CharacterConnectionState::Disconnected
                },
            });
        }
        Some(odmo_types::GuildSnapshot {
            id: guild.id,
            name: guild.name.clone(),
            level: guild.level,
            current_experience: guild.current_experience,
            notice: guild.notice.clone(),
            extra_slots: guild.extra_slots,
            authorities: guild.authorities.clone(),
            members,
            historic: guild.historic.clone(),
            rank_position: guild.rank_position,
        })
    }

    async fn sync_and_snapshot_guild(
        &self,
        persisted: &odmo_types::GuildSnapshot,
    ) -> odmo_types::GuildSnapshot {
        let guild = {
            let mut runtime = self.guild_runtime.write().expect("guild runtime poisoned");
            if persisted.id != 0 && !runtime.guilds.contains_key(&persisted.id) {
                runtime.insert_snapshot(persisted.clone());
            }
            runtime.guilds.get(&persisted.id).cloned()
        };
        let Some(guild) = guild else {
            return persisted.clone();
        };
        let mut members = Vec::with_capacity(guild.members.len());
        for member in &guild.members {
            let stored = self
                .repository
                .character_by_id(member.character_id)
                .await
                .ok()
                .flatten();
            let is_online = self
                .broadcast
                .as_ref()
                .is_some_and(|b| b.is_online(member.character_id));
            members.push(odmo_types::GuildMemberSnapshot {
                character_id: member.character_id,
                authority: member.authority,
                contribution: member.contribution,
                character_name: member.name.clone(),
                character_level: stored.as_ref().map_or(1, |c| c.level),
                character_model: stored
                    .as_ref()
                    .map_or(odmo_types::DEFAULT_TAMER_MODEL_ID, |c| c.model),
                map_id: stored
                    .as_ref()
                    .map_or(odmo_types::DEFAULT_START_MAP_ID, |c| c.map_id),
                channel: stored.as_ref().map_or(0, |c| c.channel),
                state: if is_online {
                    odmo_types::CharacterConnectionState::Ready
                } else {
                    odmo_types::CharacterConnectionState::Disconnected
                },
            });
        }
        odmo_types::GuildSnapshot {
            id: guild.id,
            name: guild.name,
            level: guild.level,
            current_experience: guild.current_experience,
            notice: guild.notice,
            extra_slots: guild.extra_slots,
            authorities: guild.authorities,
            members,
            historic: guild.historic,
            rank_position: guild.rank_position,
        }
    }
}

#[derive(Debug)]
pub struct GameSessionFactory {
    next_seed: AtomicI16,
}

impl Default for GameSessionFactory {
    fn default() -> Self {
        Self::new()
    }
}

impl GameSessionFactory {
    pub fn new() -> Self {
        Self {
            next_seed: AtomicI16::new(3_000),
        }
    }

    pub fn create(&self) -> GameSession {
        let seed = self.next_seed.fetch_add(1, Ordering::Relaxed);
        GameSession::new(seed)
    }
}

#[derive(Debug, Error)]
pub enum GameFlowError {
    #[error("channel {0} is unavailable")]
    ChannelUnavailable(u8),
    #[error("jump booster rejected with result code {0}")]
    JumpBoosterRejected(u32),
    #[error("missing game session ticket for account {0}")]
    MissingSessionTicket(AccountId),
    #[error("character {0} not found for bootstrap")]
    CharacterNotFound(u64),
    #[error("game request requires initialized session")]
    Unauthenticated,
    #[error("insufficient privilege: {0}")]
    InsufficientPrivilege(String),
    #[error("portal bridge error: {0}")]
    PortalBridge(String),
    #[error("storage error: {0}")]
    Storage(String),
}

const INVENTORY_MAX_SLOTS: usize = 200;
const WAREHOUSE_MAX_SLOTS: usize = 364;
const ACCOUNT_WAREHOUSE_MAX_SLOTS: usize = 364;
const TAMER_EQUIPMENT_SLOTS: usize = 16;
const ITEM_RECORD_LEN: usize = 69;

fn ensure_container_capacity(snapshot: &mut odmo_types::InventorySnapshot, max_slots: usize) {
    let cap = (snapshot.size as usize).min(max_slots);
    if snapshot.items.len() < cap {
        snapshot.items.resize_with(cap, ItemRecord::default);
    }
}

fn read_equipment_slot(equipment: &[u8], slot_idx: usize) -> ItemRecord {
    if slot_idx >= TAMER_EQUIPMENT_SLOTS {
        return ItemRecord::default();
    }
    let offset = slot_idx * ITEM_RECORD_LEN;
    if equipment.len() < offset + ITEM_RECORD_LEN {
        return ItemRecord::default();
    }
    let record = equipment[offset..offset + ITEM_RECORD_LEN].to_vec();
    let item_id = u32::from_le_bytes([record[0], record[1], record[2], record[3]]) as i32;
    if item_id <= 0 {
        return ItemRecord::default();
    }
    let amount = u16::from_le_bytes([record[4], record[5]]) as i32;
    let mut item = ItemRecord {
        item_id,
        amount: amount.max(1),
        record,
    };
    item.sync_record();
    item
}

fn write_equipment_slot(equipment: &mut Vec<u8>, slot_idx: usize, item: &ItemRecord) {
    if slot_idx >= TAMER_EQUIPMENT_SLOTS {
        return;
    }
    if equipment.len() < TAMER_EQUIPMENT_SLOTS * ITEM_RECORD_LEN {
        equipment.resize(TAMER_EQUIPMENT_SLOTS * ITEM_RECORD_LEN, 0);
    }
    let offset = slot_idx * ITEM_RECORD_LEN;
    if item.item_id <= 0 {
        equipment[offset..offset + ITEM_RECORD_LEN].fill(0);
        return;
    }
    let mut normalized = item.clone();
    normalized.sync_record();
    equipment[offset..offset + ITEM_RECORD_LEN]
        .copy_from_slice(&normalized.record[..ITEM_RECORD_LEN]);
}

fn is_item_bound(item: &ItemRecord) -> bool {
    item.item_id > 0 && item.record.get(8).copied().unwrap_or(0) != 0
}

/// Mark an equipped/inserted item record as bound if it was unbound.
fn set_item_bound(item: &mut ItemRecord) -> bool {
    if item.item_id <= 0 {
        return false;
    }
    if item.record.len() < ITEM_RECORD_LEN {
        item.record.resize(ITEM_RECORD_LEN, 0);
    }
    let was_unbound = item.record[8] == 0;
    item.record[8] = 1;
    was_unbound
}

fn item_sort_locked(item: &ItemRecord) -> bool {
    item.item_id > 0 && item.record.get(11).copied().unwrap_or(0) != 0
}

fn set_item_sort_locked(item: &mut ItemRecord, locked: bool) {
    if item.record.len() < ITEM_RECORD_LEN {
        item.record.resize(ITEM_RECORD_LEN, 0);
    }
    item.record[11] = u8::from(locked);
}

fn item_end_time(record: &[u8]) -> u32 {
    if record.len() >= ITEM_RECORD_LEN {
        u32::from_le_bytes(record[65..69].try_into().unwrap())
    } else {
        0
    }
}

fn can_equip_tamer_item(
    tamer_level: u8,
    equip_slot: usize,
    item: &ItemRecord,
    assets: &[odmo_types::ItemAsset],
) -> bool {
    if equip_slot >= TAMER_EQUIPMENT_SLOTS || item.item_id <= 0 {
        return false;
    }
    if let Some(asset) = assets.iter().find(|a| a.item_id == item.item_id) {
        // Equipment item types 21..=36 correspond directly to slots 0..=15.
        let expected_type = 21 + equip_slot as i32;
        if asset.item_type != expected_type {
            return false;
        }
        let level = i32::from(tamer_level);
        if level < i32::from(asset.tamer_min_level) {
            return false;
        }
        // Item tables encode "no upper cap" by setting max_level <= min_level (or <= 1).
        if asset.tamer_max_level > asset.tamer_min_level
            && asset.tamer_max_level > 1
            && level > i32::from(asset.tamer_max_level)
        {
            return false;
        }
    }
    true
}

fn build_tamer_equip_packet(
    character: &odmo_types::CharacterSummary,
    equip_slot: usize,
    item: Option<&ItemRecord>,
) -> Vec<u8> {
    let handler = if character.general_handler != 0 {
        character.general_handler as u16
    } else {
        character.id as u16
    };
    let (first, second) = match item {
        Some(item) if item.item_id > 0 => (item.item_id as u32, item_end_time(&item.record)),
        _ => (0, 0),
    };
    TamerEquipItemPacket {
        handler,
        kind: equip_slot as u8,
        first,
        second,
        third: 0,
        filler: 0,
        tail: 0,
    }
    .encode()
}

/// Sort all unlocked non-empty slots ascending by `item_id` while pinning
/// sort-locked slots (`record[11] != 0`) at their original indices.
fn sort_snapshot_with_locks(snapshot: &mut odmo_types::InventorySnapshot, max_slots: usize) {
    ensure_container_capacity(snapshot, max_slots);
    let len = snapshot.items.len().min(max_slots);
    let mut unlocked_indices = Vec::new();
    let mut unlocked_items = Vec::new();
    for (idx, item) in snapshot.items[..len].iter().enumerate() {
        if !item_sort_locked(item) {
            unlocked_indices.push(idx);
            if item.item_id > 0 && item.amount > 0 {
                unlocked_items.push(item.clone());
            }
        }
    }
    unlocked_items.sort_by_key(|item| item.item_id);
    for (pos, idx) in unlocked_indices.into_iter().enumerate() {
        snapshot.items[idx] = unlocked_items
            .get(pos)
            .cloned()
            .unwrap_or_else(ItemRecord::default);
    }
}

fn snapshot_to_serialized_rows(
    snapshot: &odmo_types::InventorySnapshot,
    max_slots: usize,
) -> Vec<SerializedItemRow> {
    snapshot
        .items
        .iter()
        .take(max_slots)
        .enumerate()
        .filter(|(_, item)| item.item_id > 0 && item.amount > 0)
        .map(|(slot, item)| SerializedItemRow::from_item_record(slot as u16, item))
        .collect()
}

fn unix_timestamp() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as u32
}

/// Compute the deterministic partner damage for a single hit/skill. The current formula
/// is intentionally simple — the legacy server's full damage pipeline (attack vs defense,
/// elemental tables, attribute effectiveness, crit/block tables, skill multipliers, gear,
/// chips, buffs, debuffs) is out of scope for this slice. The numbers below produce
/// believable damage proportional to partner level and at least scratch a higher-level
/// mob, so the kill flow is reachable.
fn compute_partner_damage(
    character: &odmo_types::CharacterSummary,
    mob: &odmo_types::MobSummary,
    skill_slot: Option<u8>,
) -> i32 {
    let partner_level = i32::from(character.partner_level.max(1));
    let mob_level = i32::from(mob.level.max(1));
    let base = partner_level * 50;
    let level_gap_penalty = (mob_level - partner_level).max(0) * 10;
    let raw = (base - level_gap_penalty).max(50);
    let multiplier = match skill_slot {
        Some(_) => 5,
        None => 1,
    };
    raw.saturating_mul(multiplier)
}

fn map_distance(xa: i32, ya: i32, xb: i32, yb: i32) -> i64 {
    let dx = (xb as i64 - xa as i64) as f64;
    let dy = (yb as i64 - ya as i64) as f64;
    dx.hypot(dy) as i64
}

fn can_see_each_other(
    left: &odmo_types::CharacterSummary,
    right: &odmo_types::CharacterSummary,
) -> bool {
    map_distance(left.x, left.y, right.x, right.y) <= START_TO_SEE_DISTANCE
}

#[allow(dead_code)]
fn current_unix_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Check the legacy completed-quest bitmap (1 bit per quest id, packed into i32 array).
fn quest_completed(progress: &odmo_types::QuestProgressSnapshot, quest_id: i32) -> bool {
    if quest_id <= 0 {
        return false;
    }
    let bit_index = (quest_id - 1) as usize;
    let array_index = bit_index / 32;
    let bit_position = bit_index % 32;
    if array_index >= progress.completed_data.len() {
        return false;
    }
    (progress.completed_data[array_index] & (1 << bit_position)) != 0
}

fn quest_in_progress(progress: &odmo_types::QuestProgressSnapshot, quest_id: i32) -> bool {
    if let Ok(quest_id) = i16::try_from(quest_id) {
        return progress
            .in_progress
            .iter()
            .any(|quest| quest.quest_id == quest_id);
    }
    false
}

/// Set the bit in the legacy completed-quest bitmap.
fn is_quest_completed(progress: &odmo_types::QuestProgressSnapshot, quest_id: i32) -> bool {
    if quest_id <= 0 {
        return false;
    }
    let bit_index = (quest_id - 1) as usize;
    let array_index = bit_index / 32;
    let bit_position = bit_index % 32;
    progress
        .completed_data
        .get(array_index)
        .is_some_and(|word| (word & (1 << bit_position)) != 0)
}

fn set_quest_completed(progress: &mut odmo_types::QuestProgressSnapshot, quest_id: i32) {
    if quest_id <= 0 {
        return;
    }
    let bit_index = (quest_id - 1) as usize;
    let array_index = bit_index / 32;
    let bit_position = bit_index % 32;
    if array_index >= progress.completed_data.len() {
        progress.completed_data.resize(array_index + 1, 0);
    }
    progress.completed_data[array_index] |= 1 << bit_position;
}

/// Seconds remaining until the next UTC midnight; used by the daily-reset packets.
fn seconds_until_next_day() -> i32 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let day_seconds: i64 = 24 * 60 * 60;
    let elapsed = now.rem_euclid(day_seconds);
    let remaining = day_seconds - elapsed;
    remaining.max(0).min(i32::MAX as i64) as i32
}

#[allow(dead_code)]
fn apply_runtime_drop_state(mut drop: odmo_types::DropSummary) -> odmo_types::DropSummary {
    let now = current_unix_timestamp();
    if drop.expires_at_unix > 0 && now >= drop.expires_at_unix {
        drop.collected = true;
    }
    if !drop.collected && drop.owner_expires_at_unix > 0 && now >= drop.owner_expires_at_unix {
        drop.no_owner = true;
    }
    drop
}

fn current_unix_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}

fn find_usable_digi_summon_ticket(
    inventory: &odmo_types::InventorySnapshot,
    product: &odmo_types::DigiSummonProduct,
    requested_slot: i32,
) -> Option<(usize, odmo_types::DigiSummonTicket)> {
    if requested_slot >= 0 {
        let requested_slot = requested_slot as usize;
        if let Some(slot_item) = inventory.items.get(requested_slot)
            && let Some(ticket) = product.tickets.iter().find(|ticket| {
                ticket.item_id == slot_item.item_id && slot_item.amount >= ticket.cost
            })
        {
            return Some((requested_slot, ticket.clone()));
        }
    }

    for ticket in &product.tickets {
        if let Some((index, _)) = inventory
            .items
            .iter()
            .enumerate()
            .find(|(_, item)| item.item_id == ticket.item_id && item.amount >= ticket.cost)
        {
            return Some((index, ticket.clone()));
        }
    }

    None
}

fn roll_digi_summon_rewards(
    product: &odmo_types::DigiSummonProduct,
) -> Vec<odmo_types::DigiSummonReward> {
    let rewards: Vec<_> = product
        .rewards
        .iter()
        .filter(|reward| reward.item_id > 0)
        .cloned()
        .collect();
    if rewards.is_empty() {
        return Vec::new();
    }

    let draw_count = product.draw_count.max(1) as usize;
    let mut results = Vec::with_capacity(draw_count);
    for draw_index in 0..draw_count {
        results.push(pick_weighted_digi_summon_reward(&rewards, draw_index));
    }
    results
}

/// Defensive server-side re-validation of the 11x4 Material_Grid.
///
/// Only filled cells travel on the wire, so the per-row grouping is not
/// separable from the flat node list. The valid shape is a multiple of 4
/// entries per filled row-group and never exceeds the full 11x4 grid.
fn combine_grid_is_valid(materials: &[CombineItemRef]) -> bool {
    materials.len() <= COMBINE_GRID_MAX_NODES
        && materials.len().is_multiple_of(COMBINE_GRID_ROW_CELLS)
}

/// Remove exactly the submitted material nodes from inventory. Returns false
/// (with the inventory restored) if any node is missing or insufficient.
fn consume_combine_materials(
    inventory: &mut odmo_types::InventorySnapshot,
    materials: &[CombineItemRef],
) -> bool {
    let original = inventory.clone();
    for material in materials {
        let count = i32::from(material.count);
        if count <= 0 {
            *inventory = original;
            return false;
        }
        let Some(slot_index) = inventory
            .items
            .iter()
            .position(|item| item.item_id == material.item_type as i32 && item.amount >= count)
        else {
            *inventory = original;
            return false;
        };
        if consume_inventory_item_at(inventory, slot_index, count).is_none() {
            *inventory = original;
            return false;
        }
    }
    true
}

/// Flatten every ceiling-group entry in the catalog into a single ceiling map.
fn combine_ceiling_all(catalog: &DigiCombineCatalog) -> Vec<CombineCeilingEntry> {
    catalog
        .ceil_groups
        .iter()
        .flat_map(|group| group.entries.iter().cloned())
        .collect()
}

/// Resolve the ceiling-map entries configured for one ceiling tier.
fn combine_ceiling_for_type(
    catalog: &DigiCombineCatalog,
    ceiling_type: u8,
) -> Vec<CombineCeilingEntry> {
    catalog
        .ceil_groups
        .iter()
        .filter(|group| group.ceiling_type == ceiling_type)
        .flat_map(|group| group.entries.iter().cloned())
        .collect()
}

/// Pick one reward from the random box pool by relative weight.
///
/// Returns `None` for an empty pool. A pool with only zero-weight entries falls
/// back to a uniform pick, and an entry with zero weight is never chosen while a
/// positive-weight entry remains.
fn pick_weighted_random_box_reward(rewards: &[RandomBoxReward]) -> Option<RandomBoxReward> {
    if rewards.is_empty() {
        return None;
    }
    let total_weight: u128 = rewards.iter().map(|reward| u128::from(reward.weight)).sum();
    if total_weight == 0 {
        let index = (current_unix_nanos() as usize) % rewards.len();
        return Some(rewards[index].clone());
    }

    let mut roll = (current_unix_nanos() % total_weight) + 1;
    for reward in rewards {
        let weight = u128::from(reward.weight);
        if roll <= weight {
            return Some(reward.clone());
        }
        roll -= weight;
    }
    rewards.last().cloned()
}

/// Pick one rank from the candidates by relative weight.
fn pick_weighted_combine_rank(
    ranks: &[odmo_types::DigiCombineRank],
) -> Option<odmo_types::DigiCombineRank> {
    if ranks.is_empty() {
        return None;
    }
    let total_weight: u128 = ranks.iter().map(|rank| u128::from(rank.weight)).sum();
    if total_weight == 0 {
        let index = (current_unix_nanos() as usize) % ranks.len();
        return Some(ranks[index].clone());
    }

    let mut roll = (current_unix_nanos() % total_weight) + 1;
    for rank in ranks {
        let weight = u128::from(rank.weight);
        if roll <= weight {
            return Some(rank.clone());
        }
        roll -= weight;
    }
    ranks.last().cloned()
}

fn pick_weighted_digi_summon_reward(
    rewards: &[odmo_types::DigiSummonReward],
    draw_index: usize,
) -> odmo_types::DigiSummonReward {
    let total_weight: i32 = rewards.iter().map(|reward| reward.weight.max(0)).sum();
    if total_weight <= 0 {
        let index = (current_unix_nanos() as usize).wrapping_add(draw_index) % rewards.len();
        return rewards[index].clone();
    }

    let mut roll = ((current_unix_nanos() + draw_index as u128) % total_weight as u128) as i32 + 1;
    for reward in rewards {
        roll -= reward.weight.max(0);
        if roll <= 0 {
            return reward.clone();
        }
    }

    rewards.last().cloned().unwrap_or_default()
}

fn consume_inventory_item_at(
    inventory: &mut odmo_types::InventorySnapshot,
    slot_index: usize,
    amount: i32,
) -> Option<odmo_types::ItemRecord> {
    if amount <= 0 {
        return None;
    }
    let item = inventory.items.get_mut(slot_index)?;
    if item.item_id <= 0 || item.amount < amount {
        return None;
    }

    let consumed = odmo_types::ItemRecord::new(item.item_id, amount);
    item.amount -= amount;
    if item.amount <= 0 {
        *item = odmo_types::ItemRecord::default();
    } else {
        item.sync_record();
    }
    Some(consumed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EvolutionResourceCost {
    Ds(i32),
    XGauge(i32),
}

fn resolve_jogress_partner_level(
    partner_slots: &[odmo_types::PartnerSlotSnapshot],
    active_slot: u8,
    target_line: &odmo_types::EvolutionLineAsset,
) -> Option<i32> {
    if target_line.jogress_need_digimon_types.is_empty() {
        return None;
    }

    let mut used_indices = Vec::new();
    let mut lowest_level: Option<i32> = None;

    for &required_base_type in &target_line.jogress_need_digimon_types {
        let mut match_index = None;
        let mut match_level = i32::MAX;
        for (index, slot) in partner_slots.iter().enumerate() {
            if slot.slot == active_slot || used_indices.contains(&index) {
                continue;
            }

            let slot_base_type = if slot.model > 0 {
                slot.model
            } else {
                slot.digimon_type
            };
            if slot_base_type != required_base_type {
                continue;
            }

            let has_open_target = slot
                .evolutions
                .iter()
                .find(|evolution| evolution.evolution_type == target_line.type_id)
                .is_some_and(|evolution| (evolution.unlocked & 0x01) != 0);
            if !has_open_target {
                continue;
            }

            let level = i32::from(slot.level);
            if level < match_level {
                match_level = level;
                match_index = Some(index);
            }
        }

        let index = match_index?;
        used_indices.push(index);
        lowest_level = Some(lowest_level.map_or(match_level, |current| current.min(match_level)));
    }

    lowest_level
}

fn evolution_requires_opened_slot(target_line: &odmo_types::EvolutionLineAsset) -> bool {
    target_line.unlock_item_section > 0
        || target_line.jogress_chipset_type > 0
        || target_line.evolution_tree == 2
}

fn validate_and_consume_jogress_chipset(
    item_assets: &[odmo_types::ItemAsset],
    digivice: &mut odmo_types::DigiviceSnapshot,
    target_line: &odmo_types::EvolutionLineAsset,
) -> bool {
    if target_line.jogress_chipset_type <= 0 {
        return true;
    }

    let mut has_any_jogress_chipset = false;
    for slot in &digivice.chipsets {
        if slot.item_id <= 0 {
            continue;
        }
        let Some(asset) = item_assets
            .iter()
            .find(|asset| asset.item_id == slot.item_id)
        else {
            continue;
        };
        if asset.item_type != target_line.jogress_chipset_type {
            continue;
        }
        if asset.section % 100 != 0 {
            has_any_jogress_chipset = true;
            break;
        }
    }
    if !has_any_jogress_chipset {
        return false;
    }

    if let Some(index) = digivice.chipsets.iter().position(|slot| {
        if slot.item_id <= 0 {
            return false;
        }
        item_assets
            .iter()
            .find(|asset| asset.item_id == slot.item_id)
            .is_some_and(|asset| {
                asset.item_type == target_line.jogress_chipset_type
                    && asset.section == target_line.jogress_period_chipset_type
            })
    }) {
        return digivice.chipsets[index].amount > 0;
    }

    let Some(index) = digivice.chipsets.iter().position(|slot| {
        if slot.item_id <= 0 {
            return false;
        }
        item_assets
            .iter()
            .find(|asset| asset.item_id == slot.item_id)
            .is_some_and(|asset| {
                asset.item_type == target_line.jogress_chipset_type
                    && asset.section == target_line.jogress_consumable_chipset_type
            })
    }) else {
        return false;
    };

    let required_amount = target_line.jogress_chipset_amount.max(1);
    if digivice.chipsets[index].amount < required_amount {
        return false;
    }

    digivice.chipsets[index].amount -= required_amount;
    digivice.chipsets[index].sync_record();
    if digivice.chipsets[index].amount == 0 {
        digivice.chipsets[index] = odmo_types::DigiviceItemSnapshot::default();
    }
    true
}

fn evolution_resource_cost(
    digimon_assets: &[odmo_types::DigimonAsset],
    current_type: i32,
    target_type: i32,
    source_level: i32,
    required_ds_override: i32,
) -> Option<EvolutionResourceCost> {
    if required_ds_override > 1 {
        return Some(EvolutionResourceCost::Ds(required_ds_override));
    }

    let source = digimon_assets
        .iter()
        .find(|asset| asset.digimon_id == current_type)?;
    let target = digimon_assets
        .iter()
        .find(|asset| asset.digimon_id == target_type)?;
    let next_step = target.evolution_type;
    let curr_step = source.evolution_type;

    if next_step == 9 {
        return Some(EvolutionResourceCost::Ds(
            (((5 * 5) - (curr_step * curr_step) - 5)
                * ((target.base_level - source_level + 110) / 5))
                + 20,
        ));
    }

    if (11..=16).contains(&next_step) {
        let step_delta = (next_step - curr_step).abs();
        let consume_xgauge = 20 + step_delta * ((30 + target.base_level) / 5);
        return Some(EvolutionResourceCost::XGauge(consume_xgauge));
    }

    if next_step == 8 {
        let step_value = (next_step * next_step - curr_step * curr_step).abs() - 5;
        return Some(EvolutionResourceCost::Ds(
            (step_value * (source_level / 5)) + 20,
        ));
    }

    if next_step == 10 && curr_step == 8 {
        return Some(EvolutionResourceCost::Ds(0));
    }

    if next_step == 17 {
        return Some(EvolutionResourceCost::XGauge(0));
    }

    let step_value = (next_step * next_step - curr_step * curr_step) - 5;
    Some(EvolutionResourceCost::Ds(
        (step_value * ((target.base_level - source_level + 110) / 5)) + 20,
    ))
}

fn add_stackable_inventory_item(
    inventory: &mut odmo_types::InventorySnapshot,
    item_id: i32,
    amount: i32,
) -> bool {
    if item_id <= 0 || amount <= 0 {
        return false;
    }

    if let Some(existing) = inventory
        .items
        .iter_mut()
        .find(|item| item.item_id == item_id && item.amount > 0)
    {
        existing.amount = existing.amount.saturating_add(amount);
        existing.sync_record();
        return true;
    }

    if let Some(empty_slot) = inventory
        .items
        .iter_mut()
        .find(|item| item.item_id <= 0 || item.amount <= 0)
    {
        *empty_slot = odmo_types::ItemRecord::new(item_id, amount);
        return true;
    }

    if inventory.items.len() >= inventory.size as usize {
        return false;
    }

    inventory
        .items
        .push(odmo_types::ItemRecord::new(item_id, amount));
    true
}

#[derive(Debug, Clone, Copy)]
struct CraftRecipeSpec {
    material_item_id: i32,
    material_amount: i32,
    output_item_id: i32,
    output_amount: i32,
    cost: i64,
}

#[derive(Debug, Clone, Copy)]
struct QuestRewardSpec {
    bits: i64,
    items: &'static [(i32, i32)],
}

fn effective_inventory_bits(character: &odmo_types::CharacterSummary) -> i64 {
    if character.inventory.bits > 0 || character.inventory_bits == 0 {
        character.inventory.bits
    } else {
        character.inventory_bits
    }
}

async fn sync_bits_and_inventory(
    repo: &dyn GameRepository,
    character: &mut odmo_types::CharacterSummary,
    new_bits: i64,
) -> Result<(), GameFlowError> {
    character.inventory.bits = new_bits;
    character.inventory_bits = new_bits;
    repo.update_inventory(character.id, character.inventory.clone()).await
        .map_err(|error| GameFlowError::Storage(error.to_string()))?;
    repo.update_inventory_bits(character.id, new_bits).await
        .map_err(|error| GameFlowError::Storage(error.to_string()))
}

fn max_overlap_for_item(item_assets: &[odmo_types::ItemAsset], item_id: i32) -> i32 {
    item_assets
        .iter()
        .find(|asset| asset.item_id == item_id && asset.overlap > 0)
        .map_or(999, |asset| i32::from(asset.overlap))
        .max(1)
}

fn record_has_custom_attrs(record: &ItemRecord) -> bool {
    record.record.get(6..).is_some_and(|tail| tail.iter().any(|&b| b != 0))
}

fn place_item_delta(
    inventory: &mut odmo_types::InventorySnapshot,
    item_id: i32,
    amount: i32,
    max_overlap: i32,
) -> Option<Vec<(usize, ItemRecord)>> {
    if item_id <= 0 || amount <= 0 {
        return None;
    }

    let original = inventory.clone();
    let cap = max_overlap.max(1);
    let max_slots = usize::from(inventory.size);
    if inventory.items.len() < max_slots {
        inventory.items.resize(max_slots, ItemRecord::default());
    }

    let mut remaining = amount;
    let mut changed = Vec::new();

    if cap > 1 {
        for (idx, slot) in inventory.items.iter_mut().take(max_slots).enumerate() {
            if remaining <= 0 {
                break;
            }
            if slot.item_id == item_id
                && slot.amount > 0
                && slot.amount < cap
                && !record_has_custom_attrs(slot)
            {
                let add = remaining.min(cap - slot.amount);
                slot.amount = slot.amount.saturating_add(add);
                slot.sync_record();
                remaining -= add;
                changed.push((idx, slot.clone()));
            }
        }
    }

    for (idx, slot) in inventory.items.iter_mut().take(max_slots).enumerate() {
        if remaining <= 0 {
            break;
        }
        if slot.item_id <= 0 || slot.amount <= 0 {
            let add = remaining.min(cap);
            *slot = ItemRecord::new(item_id, add);
            remaining -= add;
            changed.push((idx, slot.clone()));
        }
    }

    if remaining > 0 {
        *inventory = original;
        return None;
    }

    Some(changed)
}

fn place_exact_item_record(
    inventory: &mut odmo_types::InventorySnapshot,
    record: ItemRecord,
) -> Option<usize> {
    let max_slots = usize::from(inventory.size);
    if inventory.items.len() < max_slots {
        inventory.items.resize(max_slots, ItemRecord::default());
    }
    let idx = inventory
        .items
        .iter()
        .take(max_slots)
        .position(|slot| slot.item_id <= 0 || slot.amount <= 0)?;
    inventory.items[idx] = record;
    Some(idx)
}

fn mail_record_to_info_row(mail: &MailRecord) -> MailInfoRow {
    let has_attachments = !mail.has_withdrawn && (mail.bits > 0 || !mail.items.is_empty());
    let has_items = !mail.has_withdrawn && !mail.items.is_empty();
    MailInfoRow {
        mailbox: mail.id,
        first_word: mail.mail_type,
        first_flag: u8::from(mail.is_read),
        second_flag: u8::from(has_attachments),
        third_flag: u8::from(has_items),
        sender: mail.sender_name.clone(),
        title: mail.title.clone(),
        first_word_tail: mail.created_at_unix,
        second_word_tail: mail.expires_at_unix,
    }
}

fn resolve_mail_send_slot(
    inventory: &odmo_types::InventorySnapshot,
    expected_item_id: i32,
    arg_a: u16,
    arg_b: u16,
) -> Option<(usize, i32)> {
    let valid = |slot_idx: usize, count: i32| -> Option<(usize, i32)> {
        if count <= 0 {
            return None;
        }
        let slot = inventory.items.get(slot_idx)?;
        if slot.item_id == expected_item_id && slot.amount >= count {
            Some((slot_idx, count))
        } else {
            None
        }
    };
    valid(usize::from(arg_a), i32::from(arg_b))
        .or_else(|| valid(usize::from(arg_b), i32::from(arg_a)))
}

fn consume_item_across_inventory(
    inventory: &mut odmo_types::InventorySnapshot,
    item_id: i32,
    amount: i32,
) -> bool {
    consume_item_across_inventory_tracked(inventory, item_id, amount).is_some()
}

fn consume_item_across_inventory_tracked(
    inventory: &mut odmo_types::InventorySnapshot,
    item_id: i32,
    amount: i32,
) -> Option<Vec<(usize, ItemRecord)>> {
    if item_id <= 0 || amount <= 0 {
        return None;
    }
    let total_available: i64 = inventory
        .items
        .iter()
        .filter(|slot| slot.item_id == item_id && slot.amount > 0)
        .map(|slot| i64::from(slot.amount))
        .sum();
    if total_available < i64::from(amount) {
        return None;
    }

    let mut remaining = amount;
    let mut changed = Vec::new();
    for (idx, slot) in inventory.items.iter_mut().enumerate() {
        if remaining <= 0 {
            break;
        }
        if slot.item_id == item_id && slot.amount > 0 {
            let take = remaining.min(slot.amount);
            slot.amount -= take;
            remaining -= take;
            if slot.amount <= 0 {
                *slot = ItemRecord::default();
            } else {
                slot.sync_record();
            }
            changed.push((idx, slot.clone()));
        }
    }
    Some(changed)
}

fn resolve_shop_item(
    shop: &NpcShopDefinition,
    shop_slot: i32,
    item_index: Option<u16>,
) -> Option<&NpcShopItem> {
    if shop.shop_type == 14
        && let Some(index) = item_index
        && let Some(item) = shop.items.iter().find(|entry| entry.item_index == index)
    {
        return Some(item);
    }
    usize::try_from(shop_slot)
        .ok()
        .and_then(|idx| shop.items.get(idx))
}

fn resolve_sell_unit_price(
    shop: Option<&NpcShopDefinition>,
    item_assets: &[odmo_types::ItemAsset],
    item_id: i32,
    for_return: bool,
) -> i64 {
    if !for_return
        && let Some(shop) = shop
        && let Some(entry) = shop.items.iter().find(|entry| entry.item_id == item_id)
    {
        return i64::from(entry.sell_price.max(0));
    }
    if let Some(asset) = item_assets.iter().find(|asset| asset.item_id == item_id) {
        if for_return && asset.scan_price > 0 {
            return i64::from(asset.scan_price);
        }
        if asset.sell_price > 0 {
            return asset.sell_price;
        }
    }
    100
}

fn apply_sell_delta(
    inventory: &mut odmo_types::InventorySnapshot,
    repurchase_log: Option<&mut Vec<ItemRecord>>,
    slot_idx: usize,
    sell_amount: u16,
    unit_price: i64,
) -> Option<(i64, u32, u16)> {
    if sell_amount == 0 {
        return None;
    }
    let item = inventory.items.get_mut(slot_idx)?;
    let qty = i32::from(sell_amount);
    if item.item_id <= 0 || item.amount < qty {
        return None;
    }

    let mut sold_record = item.clone();
    sold_record.amount = qty;
    sold_record.sync_record();

    let remaining = item.amount - qty;
    let (rem_item_id, rem_stack) = if remaining <= 0 {
        *item = ItemRecord::default();
        (0u32, 0u16)
    } else {
        item.amount = remaining;
        item.sync_record();
        (
            item.item_id.max(0) as u32,
            remaining.clamp(0, u16::MAX as i32) as u16,
        )
    };

    if let Some(log) = repurchase_log {
        log.push(sold_record);
        if log.len() > 10 {
            let excess = log.len() - 10;
            log.drain(..excess);
        }
    }

    Some((unit_price.saturating_mul(i64::from(sell_amount)), rem_item_id, rem_stack))
}

fn craft_recipe(recipe_id: u32) -> Option<CraftRecipeSpec> {
    match recipe_id {
        4702..=4707 => Some(CraftRecipeSpec {
            material_item_id: 70261,
            material_amount: 1,
            output_item_id: (70262 + (recipe_id - 4702)) as i32,
            output_amount: 1,
            cost: 0,
        }),
        _ => None,
    }
}

fn quest_apply_items(quest_id: i16) -> &'static [(i32, i32)] {
    match quest_id {
        4021 => &[(70259, 1), (70260, 1)],
        4046 => &[(80907, 1)],
        _ => &[],
    }
}

fn quest_reward_spec(quest_id: i16) -> Option<QuestRewardSpec> {
    let spec = match quest_id {
        4020 | 4021 | 4054 | 4022 => QuestRewardSpec { bits: 0, items: &[] },
        4404 => QuestRewardSpec {
            bits: 0,
            items: &[(114240, 1), (98431, 25), (70272, 1), (41002, 50), (9003, 9)],
        },
        4405 => QuestRewardSpec {
            bits: 0,
            items: &[(114241, 1), (98421, 15), (70268, 1), (41002, 50), (9003, 9)],
        },
        4406 => QuestRewardSpec {
            bits: 0,
            items: &[(114242, 1), (98441, 25), (70270, 1), (41002, 50), (9003, 9)],
        },
        4407 => QuestRewardSpec {
            bits: 0,
            items: &[(114243, 1), (98401, 50), (70269, 1), (41002, 50), (9003, 11)],
        },
        4408 => QuestRewardSpec {
            bits: 0,
            items: &[(114244, 1), (98471, 25), (70271, 1), (41002, 50), (9003, 9)],
        },
        4409 => QuestRewardSpec {
            bits: 0,
            items: &[(114245, 1), (98401, 25), (70273, 1), (41002, 50), (9003, 9)],
        },
        4023 => QuestRewardSpec {
            bits: 0,
            items: &[
                (40001, 1),
                (9588, 1),
                (11035, 1),
                (9007, 20),
                (9008, 8),
                (70051, 1),
            ],
        },
        4024 => QuestRewardSpec {
            bits: 0,
            items: &[
                (129094, 30),
                (129096, 30),
                (154050, 1),
                (36001, 1),
                (36003, 2),
            ],
        },
        4034 => QuestRewardSpec {
            bits: 0,
            items: &[(47053, 1), (9919, 1)],
        },
        4036 => QuestRewardSpec {
            bits: 0,
            items: &[(129094, 30), (129096, 30)],
        },
        4046 => QuestRewardSpec {
            bits: 0,
            items: &[(9067, 3), (91306, 5)],
        },
        4047 => QuestRewardSpec {
            bits: 0,
            items: &[(47075, 1), (9919, 1)],
        },
        4050 => QuestRewardSpec {
            bits: 0,
            items: &[(129094, 20), (129096, 20)],
        },
        4051 => QuestRewardSpec {
            bits: 0,
            items: &[(129094, 50), (129096, 50)],
        },
        4052 => QuestRewardSpec {
            bits: 0,
            items: &[(9694, 1), (9003, 20)],
        },
        4053 => QuestRewardSpec {
            bits: 0,
            items: &[(9827, 5), (9066, 3)],
        },
        622 => QuestRewardSpec {
            bits: 100,
            items: &[(90101, 5)],
        },
        675 => QuestRewardSpec {
            bits: 478,
            items: &[(54007, 1)],
        },
        676 => QuestRewardSpec {
            bits: 478,
            items: &[(52507, 1)],
        },
        750 => QuestRewardSpec { bits: 200, items: &[] },
        876 => QuestRewardSpec {
            bits: 478,
            items: &[(53531, 1)],
        },
        1060 | 1063 => QuestRewardSpec {
            bits: 2_000,
            items: &[],
        },
        1061 | 1062 | 2823 => QuestRewardSpec {
            bits: 20_000,
            items: &[],
        },
        1228 => QuestRewardSpec {
            bits: 1_398,
            items: &[],
        },
        1229 | 1231 | 1232 => QuestRewardSpec { bits: 100, items: &[] },
        2837 => QuestRewardSpec {
            bits: 1_000,
            items: &[],
        },
        5601 | 5602 | 5794 => QuestRewardSpec {
            bits: 10_000,
            items: &[],
        },
        5793 | 5795 | 5815 | 5816 => QuestRewardSpec {
            bits: 5_000,
            items: &[],
        },
        _ => return None,
    };
    Some(spec)
}

fn consume_first_matching_material(
    inventory: &mut odmo_types::InventorySnapshot,
    materials: &[odmo_types::ExtraEvolutionMaterial],
    consumed_items: &mut Vec<odmo_types::ItemRecord>,
) -> bool {
    for material in materials {
        let Some(slot_index) = inventory.items.iter().position(|item| {
            item.item_id == material.material_id && item.amount >= material.amount
        }) else {
            continue;
        };

        let Some(consumed) =
            consume_inventory_item_at(inventory, slot_index, material.amount.max(1))
        else {
            continue;
        };
        consumed_items.push(consumed);
        return true;
    }

    false
}

fn consume_all_materials(
    inventory: &mut odmo_types::InventorySnapshot,
    materials: &[odmo_types::ExtraEvolutionMaterial],
    consumed_items: &mut Vec<odmo_types::ItemRecord>,
) -> bool {
    for material in materials {
        let Some(slot_index) = inventory.items.iter().position(|item| {
            item.item_id == material.material_id && item.amount >= material.amount
        }) else {
            return false;
        };

        let Some(consumed) =
            consume_inventory_item_at(inventory, slot_index, material.amount.max(1))
        else {
            return false;
        };
        consumed_items.push(consumed);
    }

    true
}

fn item_section_index(item_assets: &[odmo_types::ItemAsset]) -> HashMap<i32, i32> {
    item_assets
        .iter()
        .map(|asset| (asset.item_id, asset.section))
        .collect()
}

fn consume_items_by_section(
    inventory: &mut odmo_types::InventorySnapshot,
    item_sections: &HashMap<i32, i32>,
    target_section: i32,
    mut total_amount: i32,
    consumed_items: &mut Vec<odmo_types::ItemRecord>,
) -> bool {
    if target_section <= 0 || total_amount <= 0 {
        return false;
    }

    let mut slot_index = 0usize;
    while total_amount > 0 && slot_index < inventory.items.len() {
        let Some(item) = inventory.items.get(slot_index).cloned() else {
            break;
        };
        let matches_section = item.amount > 0
            && item_sections
                .get(&item.item_id)
                .copied()
                .unwrap_or_default()
                == target_section;
        if !matches_section {
            slot_index += 1;
            continue;
        }

        let consume_amount = item.amount.min(total_amount);
        let Some(consumed) = consume_inventory_item_at(inventory, slot_index, consume_amount)
        else {
            slot_index += 1;
            continue;
        };
        consumed_items.push(consumed);
        total_amount -= consume_amount;
        slot_index += 1;
    }

    total_amount == 0
}

fn consume_items_by_type(
    inventory: &mut odmo_types::InventorySnapshot,
    target_item_id: i32,
    mut total_amount: i32,
    consumed_items: &mut Vec<odmo_types::ItemRecord>,
) -> bool {
    if target_item_id <= 0 || total_amount <= 0 {
        return false;
    }

    let mut slot_index = 0usize;
    while total_amount > 0 && slot_index < inventory.items.len() {
        let Some(item) = inventory.items.get(slot_index).cloned() else {
            break;
        };
        let matches_item = item.amount > 0 && item.item_id == target_item_id;
        if !matches_item {
            slot_index += 1;
            continue;
        }

        let consume_amount = item.amount.min(total_amount);
        let Some(consumed) = consume_inventory_item_at(inventory, slot_index, consume_amount)
        else {
            slot_index += 1;
            continue;
        };
        consumed_items.push(consumed);
        total_amount -= consume_amount;
        slot_index += 1;
    }

    total_amount == 0
}

fn consume_item_material_groups(
    inventory: &mut odmo_types::InventorySnapshot,
    way_type: u16,
    main_materials: &[odmo_types::ExtraEvolutionMaterial],
    sub_materials: &[odmo_types::ExtraEvolutionMaterial],
    consumed_items: &mut Vec<odmo_types::ItemRecord>,
) -> bool {
    let original_inventory = inventory.clone();
    let original_consumed_len = consumed_items.len();
    let success = match way_type {
        EXTRA_EVOLUTION_NEED_ONE => {
            consume_first_matching_material(inventory, main_materials, consumed_items)
                && consume_first_matching_material(inventory, sub_materials, consumed_items)
        }
        EXTRA_EVOLUTION_NEED_ALL => {
            consume_all_materials(inventory, main_materials, consumed_items)
                && consume_all_materials(inventory, sub_materials, consumed_items)
        }
        _ => {
            consume_all_materials(inventory, main_materials, consumed_items)
                && consume_all_materials(inventory, sub_materials, consumed_items)
        }
    };
    if success {
        return true;
    }

    *inventory = original_inventory;
    consumed_items.truncate(original_consumed_len);
    false
}

fn default_partner_for_type(
    digimon_type: i32,
    slot: u8,
    name: String,
) -> odmo_types::PartnerSlotSnapshot {
    odmo_types::PartnerSlotSnapshot {
        slot,
        digimon_type,
        model: digimon_type,
        level: 1,
        name,
        ..odmo_types::PartnerSlotSnapshot::default()
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        path::PathBuf,
        sync::{Arc, RwLock},
    };

    use super::*;
    use crate::{
        character::{CharacterAccountRepository, CharacterRepository},
        portal::PortalBridge,
    };
    use odmo_protocol::PacketReader;
    use odmo_types::{
        AccessLevel, Account, ActiveBuffSnapshot, AttendanceStatus, CharacterConnectionState,
        CharacterSummary, DEFAULT_ALT_PARTNER_MODEL_ID, DEFAULT_ALT_TAMER_MODEL_ID,
        DEFAULT_GM_PARTNER_MODEL_ID, DEFAULT_GM_TAMER_MODEL_ID, DEFAULT_PARTNER_MODEL_ID,
        DEFAULT_START_MAP_ID, DEFAULT_START_X, DEFAULT_START_Y, DEFAULT_TAMER_MODEL_ID,
        DailyRewardStatus, DigimonAsset, DropSummary, EvolutionAsset, EvolutionLineAsset,
        EvolutionStageAsset, ExtraEvolutionNpc, GameSessionTicket, GuildHistoricEntry,
        GuildMemberSnapshot, GuildSnapshot, ItemAsset, MobSummary, RelationEntry, SealListSnapshot,
        SealRecord, XaiSnapshot,
    };

    #[derive(Debug)]
    struct InMemoryCharacterRepository {
        characters: RwLock<HashMap<u64, CharacterSummary>>,
        accounts: HashMap<u64, Account>,
        mobs_by_map: RwLock<HashMap<(i16, u8), Vec<MobSummary>>>,
        drops_by_map: RwLock<HashMap<(i16, u8), Vec<DropSummary>>>,
        digi_summon_products: Vec<odmo_types::DigiSummonProduct>,
        extra_evolution_npcs: Vec<ExtraEvolutionNpc>,
        item_assets: Vec<ItemAsset>,
        evolution_assets: Vec<EvolutionAsset>,
        digimon_assets: Vec<DigimonAsset>,
        digi_combine_catalog: odmo_types::DigiCombineCatalog,
        union_combine_catalog: odmo_types::UnionCombineCatalog,
        random_box_rewards: Vec<odmo_types::RandomBoxReward>,
        npc_shops: Vec<NpcShopDefinition>,
        mails: RwLock<Vec<MailRecord>>,
        next_mail_id: RwLock<u64>,
        guilds: RwLock<HashMap<u32, GuildSnapshot>>,
    }

    #[derive(Debug, Default)]
    struct RecordingBroadcast {
        online: RwLock<std::collections::HashSet<u64>>,
        packets: RwLock<HashMap<u64, Vec<Vec<u8>>>>,
        /// Scoped visible deliveries, recorded per call so tests can check the
        /// map, channel and exclusion without asserting on per-session queues.
        #[allow(clippy::type_complexity)]
        visible: RwLock<Vec<(i16, u8, u64, Vec<u8>)>>,
    }

    impl RecordingBroadcast {
        fn with_online(online: impl IntoIterator<Item = u64>) -> Self {
            Self {
                online: RwLock::new(online.into_iter().collect::<std::collections::HashSet<_>>()),
                packets: RwLock::new(HashMap::new()),
                visible: RwLock::new(Vec::new()),
            }
        }

        fn packets_for(&self, character_id: u64) -> Vec<Vec<u8>> {
            self.packets
                .read()
                .expect("broadcast poisoned")
                .get(&character_id)
                .cloned()
                .unwrap_or_default()
        }
    }

    impl crate::BroadcastSink for RecordingBroadcast {
        fn send_to(&self, character_id: u64, packet: &[u8]) -> anyhow::Result<()> {
            self.packets
                .write()
                .expect("broadcast poisoned")
                .entry(character_id)
                .or_default()
                .push(packet.to_vec());
            Ok(())
        }

        fn is_online(&self, character_id: u64) -> bool {
            self.online
                .read()
                .expect("broadcast poisoned")
                .contains(&character_id)
        }

        fn send_to_visible(
            &self,
            map_id: i16,
            channel: u8,
            exclude_character_id: u64,
            packet: &[u8],
        ) -> anyhow::Result<()> {
            self.visible
                .write()
                .expect("broadcast poisoned")
                .push((map_id, channel, exclude_character_id, packet.to_vec()));
            Ok(())
        }

        fn send_to_all_except(
            &self,
            exclude_character_id: u64,
            packet: &[u8],
        ) -> anyhow::Result<()> {
            let recipients: Vec<u64> = self
                .online
                .read()
                .expect("broadcast poisoned")
                .iter()
                .copied()
                .filter(|cid| *cid != exclude_character_id)
                .collect();
            for cid in recipients {
                self.send_to(cid, packet)?;
            }
            Ok(())
        }

        fn update_location(&self, _character_id: u64, _map_id: i16, _channel: u8) {}
    }

    const TEST_SECONDARY_PASSWORD: &str = "4321";
    const TEST_SUMMON_TICKET_ITEM_ID: i32 = 81_001;
    const TEST_RIDE_UNLOCK_ITEM_ID: i32 = 81_002;

    fn demo_combine_catalog() -> odmo_types::DigiCombineCatalog {
        odmo_types::DigiCombineCatalog {
            rank_rows: vec![odmo_types::DigiCombineRank {
                ceiling_type: 1,
                weight: 1,
                rewards: vec![odmo_types::DigiCombineReward {
                    item_id: 5201,
                    amount: 1,
                    grade: 1,
                }],
            }],
            item_list: vec![odmo_types::DigiCombineItem {
                item_id: TEST_SUMMON_TICKET_ITEM_ID,
                group_id: 1,
            }],
            item_groups: vec![odmo_types::DigiCombineGroup {
                group_id: 1,
                members: vec![TEST_SUMMON_TICKET_ITEM_ID],
            }],
            ceil_groups: vec![odmo_types::DigiCombineCeil {
                ceiling_type: 1,
                entries: vec![odmo_types::CombineCeilingEntry {
                    tier: 1,
                    value_a: 0,
                    value_b: 0,
                }],
            }],
        }
    }

    fn demo_random_box_rewards() -> Vec<odmo_types::RandomBoxReward> {
        vec![
            odmo_types::RandomBoxReward {
                item_id: 5301,
                amount: 1,
                weight: 1,
            },
            odmo_types::RandomBoxReward {
                item_id: 5302,
                amount: 2,
                weight: 3,
            },
        ]
    }

    fn demo_evolution_assets() -> Vec<EvolutionAsset> {
        vec![EvolutionAsset {
            base_type: DEFAULT_PARTNER_MODEL_ID,
            lines: vec![
                EvolutionLineAsset {
                    type_id: DEFAULT_PARTNER_MODEL_ID,
                    slot_level: 3,
                    enabled: 1,
                    stages: vec![
                        EvolutionStageAsset {
                            target_type: 31_011,
                            value: 4 | (1 << 16),
                        },
                        EvolutionStageAsset {
                            target_type: DEFAULT_PARTNER_MODEL_ID,
                            value: 8,
                        },
                    ],
                    ..EvolutionLineAsset::default()
                },
                EvolutionLineAsset {
                    type_id: 31_011,
                    slot_level: 4,
                    unlock_level: 1,
                    required_ds: 50,
                    enabled: 1,
                    stages: vec![EvolutionStageAsset {
                        target_type: DEFAULT_PARTNER_MODEL_ID,
                        value: 8,
                    }],
                    ..EvolutionLineAsset::default()
                },
            ],
        }]
    }

    fn demo_digimon_assets() -> Vec<DigimonAsset> {
        vec![
            DigimonAsset {
                digimon_id: DEFAULT_PARTNER_MODEL_ID,
                base_level: 1,
                evolution_type: 3,
            },
            DigimonAsset {
                digimon_id: 31_011,
                base_level: 11,
                evolution_type: 4,
            },
        ]
    }

    impl InMemoryCharacterRepository {
        fn demo() -> Self {
            Self {
                characters: RwLock::new(HashMap::from([
                    (
                        100,
                        CharacterSummary {
                            id: 100,
                            account_id: 1,
                            slot: 0,
                            name: "AdminTamer".to_string(),
                            inventory: odmo_types::InventorySnapshot {
                                bits: 0,
                                size: 30,
                                items: vec![
                                    odmo_types::ItemRecord::new(TEST_SUMMON_TICKET_ITEM_ID, 3),
                                    odmo_types::ItemRecord::new(TEST_RIDE_UNLOCK_ITEM_ID, 2),
                                    odmo_types::ItemRecord::default(),
                                ],
                            },
                            partner_name: "Agumon".to_string(),
                            general_handler: 11_000,
                            partner_handler: 21_000,
                            model: DEFAULT_TAMER_MODEL_ID,
                            partner_model: DEFAULT_PARTNER_MODEL_ID,
                            seal_list: SealListSnapshot {
                                seal_leader_id: 1,
                                seals: vec![SealRecord {
                                    seal_id: 5001,
                                    amount: 3,
                                    sequential_id: 9,
                                    favorite: true,
                                }],
                            },
                            daily_reward: DailyRewardStatus {
                                event_no: 2001,
                                remaining_seconds: 120,
                                total_seconds: 600,
                                week: 3,
                            },
                            attendance: AttendanceStatus {
                                event_no: 0xFF,
                                attendance_count: 0,
                                notify: false,
                            },
                            friends: vec![RelationEntry {
                                name: "Matt".to_string(),
                                connected: true,
                                annotation: "Party".to_string(),
                            }],
                            foes: vec![RelationEntry {
                                name: "Devimon".to_string(),
                                connected: false,
                                annotation: String::new(),
                            }],
                            friended_character_ids: vec![200],
                            guild: Some(GuildSnapshot {
                                id: 77,
                                name: "Tamers".to_string(),
                                level: 4,
                                current_experience: 12_345,
                                notice: "Digital world first.".to_string(),
                                extra_slots: 10,
                                members: vec![
                                    GuildMemberSnapshot {
                                        character_id: 100,
                                        authority: 1,
                                        contribution: 900,
                                        character_name: "AdminTamer".to_string(),
                                        character_level: 70,
                                        character_model: 80_001,
                                        map_id: DEFAULT_START_MAP_ID,
                                        channel: 1,
                                        state: CharacterConnectionState::Ready,
                                    },
                                    GuildMemberSnapshot {
                                        character_id: 200,
                                        authority: 5,
                                        contribution: 100,
                                        character_name: "Rookie".to_string(),
                                        character_level: 20,
                                        character_model: 80_002,
                                        map_id: 0,
                                        channel: 0,
                                        state: CharacterConnectionState::Disconnected,
                                    },
                                ],
                                historic: vec![GuildHistoricEntry {
                                    historic_type: 101,
                                    date_utc_seconds: 1_700_000_000,
                                    master_class: 1,
                                    master_name: "AdminTamer".to_string(),
                                    member_class: 5,
                                    member_name: "Rookie".to_string(),
                                }],
                                rank_position: 9,
                                ..GuildSnapshot::default()
                            }),
                            xai: Some(XaiSnapshot {
                                item_id: 131063,
                                max_xgauge: 2000,
                                max_xcrystals: 3,
                            }),
                            active_buffs: vec![ActiveBuffSnapshot {
                                buff_id: 500,
                                buff_class: 1,
                                skill_id: 8_001_001,
                                remaining_seconds: 120,
                            }],
                            current_xgauge: 500,
                            current_xcrystals: 2,
                            partner_current_slot: 1,
                            partner_slots: vec![
                                odmo_types::PartnerSlotSnapshot {
                                    slot: 1,
                                    digimon_type: DEFAULT_PARTNER_MODEL_ID,
                                    model: DEFAULT_PARTNER_MODEL_ID,
                                    name: "Agumon".to_string(),
                                    evolutions: vec![
                                        odmo_types::PartnerEvolutionSnapshot {
                                            evolution_type: DEFAULT_PARTNER_MODEL_ID,
                                            unlocked: 1,
                                            ..odmo_types::PartnerEvolutionSnapshot::default()
                                        },
                                        odmo_types::PartnerEvolutionSnapshot {
                                            evolution_type: 31_011,
                                            unlocked: 1,
                                            ..odmo_types::PartnerEvolutionSnapshot::default()
                                        },
                                    ],
                                    ..odmo_types::PartnerSlotSnapshot::default()
                                },
                                odmo_types::PartnerSlotSnapshot {
                                    slot: 2,
                                    digimon_type: 31_002,
                                    model: 31_002,
                                    level: 11,
                                    name: "Greymon".to_string(),
                                    size: 13_000,
                                    hatch_grade: 4,
                                    hp: 1_400,
                                    ds: 1_200,
                                    current_hp: 1_400,
                                    current_ds: 1_200,
                                    de: 120,
                                    at: 150,
                                    fs: 120,
                                    ev: 8,
                                    cc: 5,
                                    ms: 260,
                                    as_value: 950,
                                    ht: 3,
                                    ar: 1,
                                    bl: 2,
                                    clone_level: 3,
                                    clone_at_value: 1,
                                    clone_bl_value: 1,
                                    clone_hp_value: 1,
                                    clone_at_level: 1,
                                    clone_bl_level: 1,
                                    clone_hp_level: 1,
                                    ..odmo_types::PartnerSlotSnapshot::default()
                                },
                            ],
                            partner_active_buffs: vec![ActiveBuffSnapshot {
                                buff_id: 600,
                                buff_class: 1,
                                skill_id: 8_002_001,
                                remaining_seconds: 90,
                            }],
                            partner_active_debuffs: vec![ActiveBuffSnapshot {
                                buff_id: 700,
                                buff_class: 1,
                                skill_id: 8_003_001,
                                remaining_seconds: 30,
                            }],
                            ..CharacterSummary::default()
                        },
                    ),
                    (
                        200,
                        CharacterSummary {
                            id: 200,
                            account_id: 2,
                            slot: 0,
                            name: "Matt".to_string(),
                            inventory: odmo_types::InventorySnapshot {
                                bits: 0,
                                size: 30,
                                items: vec![odmo_types::ItemRecord::default()],
                            },
                            partner_name: "Gabumon".to_string(),
                            model: DEFAULT_GM_TAMER_MODEL_ID,
                            partner_model: DEFAULT_GM_PARTNER_MODEL_ID,
                            general_handler: 12_000,
                            partner_handler: 22_000,
                            ..CharacterSummary::default()
                        },
                    ),
                    (
                        300,
                        CharacterSummary {
                            id: 300,
                            account_id: 3,
                            slot: 0,
                            name: "FarAway".to_string(),
                            inventory: odmo_types::InventorySnapshot {
                                bits: 0,
                                size: 30,
                                items: vec![odmo_types::ItemRecord::default()],
                            },
                            partner_name: "Patamon".to_string(),
                            model: DEFAULT_ALT_TAMER_MODEL_ID,
                            partner_model: DEFAULT_ALT_PARTNER_MODEL_ID,
                            general_handler: 13_000,
                            partner_handler: 23_000,
                            x: 99_999,
                            y: 99_999,
                            partner_x: 99_999,
                            partner_y: 99_999,
                            ..CharacterSummary::default()
                        },
                    ),
                ])),
                accounts: HashMap::from([
                    (
                        1,
                        Account {
                            id: 1,
                            username: "admin".to_string(),
                            password_hash: "admin".to_string(),
                            email: "admin@odmo.local".to_string(),
                            access_level: AccessLevel::Administrator,
                            secondary_password: Some(TEST_SECONDARY_PASSWORD.to_string()),
                            suspension: None,
                        },
                    ),
                    (
                        2,
                        Account {
                            id: 2,
                            username: "gm".to_string(),
                            password_hash: "gm".to_string(),
                            email: "gm@odmo.local".to_string(),
                            access_level: AccessLevel::GameMaster,
                            secondary_password: Some(TEST_SECONDARY_PASSWORD.to_string()),
                            suspension: None,
                        },
                    ),
                    (
                        3,
                        Account {
                            id: 3,
                            username: "alt".to_string(),
                            password_hash: "alt".to_string(),
                            email: "alt@odmo.local".to_string(),
                            access_level: AccessLevel::Player,
                            secondary_password: Some(TEST_SECONDARY_PASSWORD.to_string()),
                            suspension: None,
                        },
                    ),
                ]),
                mobs_by_map: RwLock::new(HashMap::from([(
                    (DEFAULT_START_MAP_ID, 0),
                    vec![
                        MobSummary {
                            id: 400,
                            map_id: DEFAULT_START_MAP_ID,
                            channel: 0,
                            handler: 34_000,
                            type_id: 30_331,
                            model: 31_033,
                            name: "Goblimon".to_string(),
                            level: 18,
                            x: DEFAULT_START_X,
                            y: DEFAULT_START_Y,
                            previous_x: DEFAULT_START_X,
                            previous_y: DEFAULT_START_Y,
                            active_debuffs: vec![ActiveBuffSnapshot {
                                buff_id: 901,
                                buff_class: 1,
                                skill_id: 7_001_001,
                                remaining_seconds: 45,
                            }],
                            ..MobSummary::default()
                        },
                        MobSummary {
                            id: 401,
                            map_id: DEFAULT_START_MAP_ID,
                            channel: 0,
                            handler: 34_001,
                            type_id: 40_391,
                            model: 41_039,
                            name: "FarMob".to_string(),
                            level: 40,
                            x: 99_999,
                            y: 99_999,
                            previous_x: 99_950,
                            previous_y: 99_950,
                            ..MobSummary::default()
                        },
                    ],
                )])),
                drops_by_map: RwLock::new(HashMap::from([(
                    (DEFAULT_START_MAP_ID, 0),
                    vec![
                        DropSummary {
                            id: 500,
                            map_id: DEFAULT_START_MAP_ID,
                            channel: 0,
                            handler: 49_200,
                            owner_id: 100,
                            owner_handler: 11_000,
                            item_id: 90600,
                            amount: 123,
                            x: DEFAULT_START_X,
                            y: DEFAULT_START_Y,
                            owner_expires_at_unix: current_unix_timestamp() + 60,
                            expires_at_unix: current_unix_timestamp() + 90,
                            bits_drop: true,
                            ..DropSummary::default()
                        },
                        DropSummary {
                            id: 501,
                            map_id: DEFAULT_START_MAP_ID,
                            channel: 0,
                            handler: 49_201,
                            item_id: 5101,
                            amount: 1,
                            x: 99_999,
                            y: 99_999,
                            owner_expires_at_unix: current_unix_timestamp().saturating_sub(5),
                            expires_at_unix: current_unix_timestamp() + 30,
                            no_owner: true,
                            ..DropSummary::default()
                        },
                    ],
                )])),
                digi_summon_products: vec![odmo_types::DigiSummonProduct {
                    product_id: 9001,
                    string_id: 10001,
                    draw_count: 1,
                    rank: 1,
                    remaining_daily_limit: 0,
                    icon: "digi_summon/sample_box.tga".to_string(),
                    name: "Sample DigiSummon Box".to_string(),
                    description: "Demo DigiSummon product used by tests.".to_string(),
                    tickets: vec![odmo_types::DigiSummonTicket {
                        item_id: TEST_SUMMON_TICKET_ITEM_ID,
                        cost: 1,
                    }],
                    rewards: vec![odmo_types::DigiSummonReward {
                        item_list_id: 1,
                        item_id: 5101,
                        grade: 1,
                        amount: 1,
                        weight: 1,
                        group: 0,
                        group_code: 0,
                    }],
                }],
                extra_evolution_npcs: vec![ExtraEvolutionNpc {
                    npc_id: 91001,
                    recipes: vec![
                        odmo_types::ExtraEvolutionRecipe {
                            exchange_type: EXTRA_EVOLUTION_ITEM_TO_DIGIMON,
                            object_id: 31_004,
                            material_type: 2,
                            need_material_value: 0,
                            price: 500,
                            way_type: EXTRA_EVOLUTION_NEED_ALL,
                            main_materials: vec![odmo_types::ExtraEvolutionMaterial {
                                material_id: 81_001,
                                amount: 1,
                            }],
                            sub_materials: vec![odmo_types::ExtraEvolutionMaterial {
                                material_id: 81_002,
                                amount: 1,
                            }],
                        },
                        odmo_types::ExtraEvolutionRecipe {
                            exchange_type: EXTRA_EVOLUTION_DIGIMON_TO_ITEM,
                            object_id: 81_003,
                            material_type: 1,
                            need_material_value: 10,
                            price: 250,
                            way_type: EXTRA_EVOLUTION_NEED_ALL,
                            main_materials: vec![odmo_types::ExtraEvolutionMaterial {
                                material_id: 31_002,
                                amount: 1,
                            }],
                            sub_materials: vec![odmo_types::ExtraEvolutionMaterial {
                                material_id: 81_001,
                                amount: 1,
                            }],
                        },
                    ],
                }],
                item_assets: vec![
                    ItemAsset {
                        item_id: TEST_SUMMON_TICKET_ITEM_ID,
                        name: "Sample Burst Opener".to_string(),
                        item_type: 61,
                        section: 6100,
                        combined_section: 67100,
                        overlap: 99,
                        ..Default::default()
                    },
                    ItemAsset {
                        item_id: TEST_RIDE_UNLOCK_ITEM_ID,
                        name: "Sample Ride Opener".to_string(),
                        item_type: 62,
                        section: 6220,
                        combined_section: 68220,
                        overlap: 99,
                        ..Default::default()
                    },
                ],
                evolution_assets: demo_evolution_assets(),
                digimon_assets: demo_digimon_assets(),
                digi_combine_catalog: demo_combine_catalog(),
                union_combine_catalog: demo_combine_catalog(),
                random_box_rewards: demo_random_box_rewards(),
                npc_shops: Vec::new(),
                mails: RwLock::new(Vec::new()),
                next_mail_id: RwLock::new(1),
                guilds: RwLock::new(HashMap::new()),
            }
        }
    }

    #[async_trait::async_trait]
    impl CharacterRepository for InMemoryCharacterRepository {
        async fn list_characters_by_account(
            &self,
            _account_id: AccountId,
        ) -> anyhow::Result<Vec<CharacterSummary>> {
            unreachable!()
        }
        async fn character_by_slot(
            &self,
            _account_id: AccountId,
            _slot: u8,
        ) -> anyhow::Result<Option<CharacterSummary>> {
            unreachable!()
        }
        async fn character_by_id(&self, character_id: u64) -> anyhow::Result<Option<CharacterSummary>> {
            Ok(self
                .characters
                .read()
                .expect("repo poisoned")
                .get(&character_id)
                .cloned())
        }
        async fn character_by_name(&self, name: &str) -> anyhow::Result<Option<CharacterSummary>> {
            Ok(self
                .characters
                .read()
                .expect("repo poisoned")
                .values()
                .find(|character| character.name.eq_ignore_ascii_case(name))
                .cloned())
        }
        async fn is_name_available(&self, _name: &str) -> anyhow::Result<bool> {
            unreachable!()
        }
        async fn create_character(
            &self,
            _account_id: AccountId,
            _slot: u8,
            _tamer_name: String,
            _tamer_model: i32,
            _partner_name: String,
            _partner_model: i32,
        ) -> anyhow::Result<CharacterSummary> {
            unreachable!()
        }
        async fn delete_character(&self, _account_id: AccountId, _slot: u8) -> anyhow::Result<bool> {
            unreachable!()
        }
        async fn update_character_position(
            &self,
            character_id: u64,
            x: i32,
            y: i32,
            _z: f32,
        ) -> anyhow::Result<()> {
            let mut characters = self.characters.write().expect("repo poisoned");
            if let Some(character) = characters.get_mut(&character_id) {
                character.x = x;
                character.y = y;
            }
            Ok(())
        }
        async fn update_partner_position(
            &self,
            character_id: u64,
            x: i32,
            y: i32,
            _z: f32,
        ) -> anyhow::Result<()> {
            let mut characters = self.characters.write().expect("repo poisoned");
            if let Some(character) = characters.get_mut(&character_id) {
                character.partner_x = x;
                character.partner_y = y;
            }
            Ok(())
        }
        async fn update_character_map(
            &self,
            character_id: u64,
            map_id: i16,
            x: i32,
            y: i32,
        ) -> anyhow::Result<()> {
            let mut characters = self.characters.write().expect("repo poisoned");
            if let Some(character) = characters.get_mut(&character_id) {
                character.map_id = map_id;
                character.x = x;
                character.y = y;
            }
            Ok(())
        }
        async fn transition_character_map(
            &self,
            character_id: u64,
            map_id: i16,
            x: i32,
            y: i32,
        ) -> anyhow::Result<CharacterSummary> {
            let mut characters = self.characters.write().expect("repo poisoned");
            let character = characters
                .get_mut(&character_id)
                .ok_or_else(|| anyhow::anyhow!("character {character_id} not found"))?;
            character.map_id = map_id;
            character.x = x;
            character.y = y;
            character.partner_x = x;
            character.partner_y = y;
            character.partner_z = 0.0;
            Ok(character.clone())
        }
        async fn transition_character_channel(
            &self,
            character_id: u64,
            channel: u8,
        ) -> anyhow::Result<CharacterSummary> {
            let mut characters = self.characters.write().expect("repo poisoned");
            let character = characters
                .get_mut(&character_id)
                .ok_or_else(|| anyhow::anyhow!("character {character_id} not found"))?;
            crate::map_departure::apply_channel_change(character, channel)?;
            Ok(character.clone())
        }
        async fn transition_character_jump_booster(
            &self,
            character_id: u64,
            request: crate::map_departure::JumpBoosterRequest,
        ) -> anyhow::Result<crate::map_departure::JumpBoosterCommit> {
            let mut characters = self.characters.write().expect("repo poisoned");
            let character = characters
                .get_mut(&character_id)
                .ok_or_else(|| anyhow::anyhow!("character {character_id} not found"))?;
            let same_map = request.dest_map_id == character.map_id;
            let consumed_inventory =
                crate::map_departure::apply_jump_booster(character, request)?;
            Ok(crate::map_departure::JumpBoosterCommit {
                character: character.clone(),
                consumed_inventory,
                same_map,
            })
        }
        async fn union_hack_slots(
            &self,
            character_id: u64,
        ) -> anyhow::Result<Vec<odmo_types::UnionHackSlotRow>> {
            let characters = self.characters.read().expect("repo poisoned");
            Ok(characters
                .get(&character_id)
                .map(|ch| ch.union_hack_slots.clone())
                .unwrap_or_default())
        }
        async fn update_union_hack_slot(
            &self,
            character_id: u64,
            slot: u8,
            part_id: i32,
            grade: i16,
        ) -> anyhow::Result<bool> {
            let mut characters = self.characters.write().expect("repo poisoned");
            let Some(ch) = characters.get_mut(&character_id) else {
                return Ok(false);
            };
            let idx = usize::from(slot);
            if idx >= ch.union_hack_slots.len() {
                ch.union_hack_slots
                    .resize(idx + 1, odmo_types::UnionHackSlotRow::default());
            }
            if ch.union_hack_slots[idx].locked {
                return Ok(false);
            }
            ch.union_hack_slots[idx].part_id = part_id;
            ch.union_hack_slots[idx].grade = grade;
            Ok(true)
        }
        async fn switch_partner(
            &self,
            character_id: u64,
            slot: u8,
        ) -> anyhow::Result<Option<CharacterSummary>> {
            let mut characters = self.characters.write().expect("repo poisoned");
            let Some(character) = characters.get_mut(&character_id) else {
                return Ok(None);
            };
            let current_slot = character.partner_current_slot;
            if current_slot == slot {
                return Ok(None);
            }
            let Some(current_idx) = character
                .partner_slots
                .iter()
                .position(|partner| partner.slot == current_slot)
            else {
                return Ok(None);
            };
            let Some(target_idx) = character
                .partner_slots
                .iter()
                .position(|partner| partner.slot == slot)
            else {
                return Ok(None);
            };

            let mut previous = odmo_types::PartnerSlotSnapshot {
                slot,
                digimon_type: character.partner_current_type,
                model: character.partner_model,
                level: character.partner_level,
                name: character.partner_name.clone(),
                size: character.partner_size,
                hatch_grade: character.partner_hatch_grade,
                hp: character.partner_hp,
                ds: character.partner_ds,
                current_hp: character.partner_current_hp,
                current_ds: character.partner_current_ds,
                de: character.partner_de,
                at: character.partner_at,
                fs: character.partner_fs,
                ev: character.partner_ev,
                cc: character.partner_cc,
                ms: character.partner_ms,
                as_value: character.partner_as,
                ht: character.partner_ht,
                ar: character.partner_ar,
                bl: character.partner_bl,
                clone_level: character.partner_clone_level,
                clone_at_value: character.partner_clone_at_value,
                clone_bl_value: character.partner_clone_bl_value,
                clone_ct_value: character.partner_clone_ct_value,
                clone_ev_value: character.partner_clone_ev_value,
                clone_hp_value: character.partner_clone_hp_value,
                clone_at_level: character.partner_clone_at_level,
                clone_bl_level: character.partner_clone_bl_level,
                clone_ct_level: character.partner_clone_ct_level,
                clone_ev_level: character.partner_clone_ev_level,
                clone_hp_level: character.partner_clone_hp_level,
                active_buffs: character.partner_active_buffs.clone(),
                evolutions: character.partner_slots[current_idx].evolutions.clone(),
                ..character.partner_slots[current_idx].clone()
            };
            previous.slot = slot;

            let mut target = character.partner_slots[target_idx].clone();
            target.slot = current_slot;

            character.partner_slots[current_idx] = target.clone();
            character.partner_slots[target_idx] = previous;
            character.partner_current_slot = current_slot;
            character.partner_current_type = target.digimon_type;
            character.partner_model = target.model;
            character.partner_name = target.name;
            character.partner_level = target.level;
            character.partner_size = target.size;
            character.partner_hatch_grade = target.hatch_grade;
            character.partner_hp = target.hp;
            character.partner_ds = target.ds;
            character.partner_current_hp = target.current_hp;
            character.partner_current_ds = target.current_ds;
            character.partner_de = target.de;
            character.partner_at = target.at;
            character.partner_fs = target.fs;
            character.partner_ev = target.ev;
            character.partner_cc = target.cc;
            character.partner_ms = target.ms;
            character.partner_as = target.as_value;
            character.partner_ht = target.ht;
            character.partner_ar = target.ar;
            character.partner_bl = target.bl;
            character.partner_clone_level = target.clone_level;
            character.partner_clone_at_value = target.clone_at_value;
            character.partner_clone_bl_value = target.clone_bl_value;
            character.partner_clone_ct_value = target.clone_ct_value;
            character.partner_clone_ev_value = target.clone_ev_value;
            character.partner_clone_hp_value = target.clone_hp_value;
            character.partner_clone_at_level = target.clone_at_level;
            character.partner_clone_bl_level = target.clone_bl_level;
            character.partner_clone_ct_level = target.clone_ct_level;
            character.partner_clone_ev_level = target.clone_ev_level;
            character.partner_clone_hp_level = target.clone_hp_level;
            character.partner_active_buffs = target.active_buffs;
            Ok(Some(character.clone()))
        }
        async fn update_inventory(
            &self,
            character_id: u64,
            inventory: odmo_types::InventorySnapshot,
        ) -> anyhow::Result<()> {
            let mut characters = self.characters.write().expect("repo poisoned");
            if let Some(character) = characters.get_mut(&character_id) {
                character.inventory = inventory;
            }
            Ok(())
        }
        async fn update_equipment(&self, character_id: u64, equipment: Vec<u8>) -> anyhow::Result<()> {
            let mut characters = self.characters.write().expect("repo poisoned");
            if let Some(character) = characters.get_mut(&character_id) {
                character.equipment = equipment;
            }
            Ok(())
        }
        async fn update_digivice(
            &self,
            character_id: u64,
            digivice: odmo_types::DigiviceSnapshot,
        ) -> anyhow::Result<()> {
            let mut digivice = digivice;
            digivice.normalize();
            let mut characters = self.characters.write().expect("repo poisoned");
            if let Some(character) = characters.get_mut(&character_id) {
                character.digivice = digivice;
            }
            Ok(())
        }
        async fn update_extra_inventory(
            &self,
            character_id: u64,
            extra_inventory: odmo_types::InventorySnapshot,
        ) -> anyhow::Result<()> {
            let mut characters = self.characters.write().expect("repo poisoned");
            if let Some(character) = characters.get_mut(&character_id) {
                character.extra_inventory = extra_inventory;
            }
            Ok(())
        }
        async fn update_warehouse(
            &self,
            character_id: u64,
            warehouse: odmo_types::InventorySnapshot,
        ) -> anyhow::Result<()> {
            let mut characters = self.characters.write().expect("repo poisoned");
            if let Some(character) = characters.get_mut(&character_id) {
                character.warehouse = warehouse;
            }
            Ok(())
        }
        async fn update_account_warehouse(
            &self,
            character_id: u64,
            account_warehouse: odmo_types::InventorySnapshot,
        ) -> anyhow::Result<()> {
            let mut characters = self.characters.write().expect("repo poisoned");
            if let Some(character) = characters.get_mut(&character_id) {
                character.account_warehouse = Some(account_warehouse);
            }
            Ok(())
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
            let mut characters = self.characters.write().expect("repo poisoned");
            if let Some(character) = characters.get_mut(&character_id) {
                if character.map_region.len() < 319 {
                    character.map_region.resize(319, 0);
                }
                if let (Ok(idx), true) = (usize::try_from(map_id), region_idx < 8)
                    && idx < character.map_region.len()
                {
                    if unlocked {
                        character.map_region[idx] |= 1 << region_idx;
                    } else {
                        character.map_region[idx] &= !(1 << region_idx);
                    }
                }
            }
            Ok(())
        }
        async fn update_character_channel(&self, character_id: u64, channel: u8) -> anyhow::Result<()> {
            let mut characters = self.characters.write().expect("repo poisoned");
            if let Some(character) = characters.get_mut(&character_id) {
                character.channel = channel;
            }
            Ok(())
        }
        async fn update_user_settings(
            &self,
            character_id: u64,
            settings: Vec<odmo_types::UserSettingEntry>,
        ) -> anyhow::Result<()> {
            let mut characters = self.characters.write().expect("repo poisoned");
            if let Some(character) = characters.get_mut(&character_id) {
                character.user_settings = settings;
            }
            Ok(())
        }
        async fn update_character_state(&self, _character_id: u64, _state: u8) -> anyhow::Result<()> {
            Ok(())
        }
        async fn update_welcome_flag(&self, _account_id: u64, _welcome: bool) -> anyhow::Result<()> {
            Ok(())
        }
        async fn update_partner_type(&self, _character_id: u64, _new_type: i32) -> anyhow::Result<()> {
            Ok(())
        }
        async fn update_tamer_resources(
            &self,
            character_id: u64,
            current_hp: i32,
            current_ds: i32,
            current_xgauge: i32,
        ) -> anyhow::Result<()> {
            let mut guard = self.characters.write().expect("repo poisoned");
            let character = guard
                .get_mut(&character_id)
                .expect("character should exist for resource update");
            character.current_hp = current_hp.clamp(0, character.hp);
            character.current_ds = current_ds.clamp(0, character.ds);
            character.current_xgauge = current_xgauge.max(0);
            Ok(())
        }
        async fn update_inventory_bits(&self, character_id: u64, bits: i64) -> anyhow::Result<()> {
            let mut guard = self.characters.write().expect("repo poisoned");
            let character = guard
                .get_mut(&character_id)
                .expect("character should exist for bits update");
            character.inventory_bits = bits.max(0);
            character.inventory.bits = character.inventory_bits;
            Ok(())
        }
        async fn update_quest_progress(
            &self,
            character_id: u64,
            quest_progress: odmo_types::QuestProgressSnapshot,
        ) -> anyhow::Result<()> {
            let mut guard = self.characters.write().expect("repo poisoned");
            if let Some(character) = guard.get_mut(&character_id) {
                character.quest_progress = quest_progress;
            }
            Ok(())
        }
        async fn update_npc_repurchase_log(
            &self,
            character_id: u64,
            log: Vec<ItemRecord>,
        ) -> anyhow::Result<()> {
            let mut guard = self.characters.write().expect("repo poisoned");
            if let Some(character) = guard.get_mut(&character_id) {
                character.npc_repurchase_log = log;
            }
            Ok(())
        }
        async fn update_partner_roster(
            &self,
            character_id: u64,
            partner_current_slot: u8,
            partner_slots: Vec<odmo_types::PartnerSlotSnapshot>,
        ) -> anyhow::Result<()> {
            let mut guard = self.characters.write().expect("repo poisoned");
            let character = guard
                .get_mut(&character_id)
                .expect("character should exist for roster update");
            character.partner_current_slot = partner_current_slot;
            character.partner_slots = partner_slots;
            if let Some(active_partner) = character
                .partner_slots
                .iter()
                .find(|partner| partner.slot == character.partner_current_slot)
                .cloned()
            {
                character.partner_current_type = active_partner.digimon_type;
                character.partner_model = active_partner.model;
                character.partner_level = active_partner.level;
                character.partner_name = active_partner.name;
                character.partner_size = active_partner.size;
                character.partner_hatch_grade = active_partner.hatch_grade;
                character.partner_hp = active_partner.hp;
                character.partner_ds = active_partner.ds;
                character.partner_current_hp = active_partner.current_hp;
                character.partner_current_ds = active_partner.current_ds;
                character.partner_de = active_partner.de;
                character.partner_at = active_partner.at;
                character.partner_fs = active_partner.fs;
                character.partner_ev = active_partner.ev;
                character.partner_cc = active_partner.cc;
                character.partner_ms = active_partner.ms;
                character.partner_as = active_partner.as_value;
                character.partner_ht = active_partner.ht;
                character.partner_ar = active_partner.ar;
                character.partner_bl = active_partner.bl;
                character.partner_clone_level = active_partner.clone_level;
                character.partner_clone_at_value = active_partner.clone_at_value;
                character.partner_clone_bl_value = active_partner.clone_bl_value;
                character.partner_clone_ct_value = active_partner.clone_ct_value;
                character.partner_clone_ev_value = active_partner.clone_ev_value;
                character.partner_clone_hp_value = active_partner.clone_hp_value;
                character.partner_clone_at_level = active_partner.clone_at_level;
                character.partner_clone_bl_level = active_partner.clone_bl_level;
                character.partner_clone_ct_level = active_partner.clone_ct_level;
                character.partner_clone_ev_level = active_partner.clone_ev_level;
                character.partner_clone_hp_level = active_partner.clone_hp_level;
                character.partner_active_buffs = active_partner.active_buffs;
            }
            Ok(())
        }
        async fn update_partner_resources(
            &self,
            character_id: u64,
            current_hp: i32,
            current_ds: i32,
        ) -> anyhow::Result<()> {
            let mut guard = self.characters.write().expect("repo poisoned");
            if let Some(character) = guard.get_mut(&character_id) {
                character.partner_current_hp = current_hp.clamp(0, character.partner_hp);
                character.partner_current_ds = current_ds.clamp(0, character.partner_ds);
            }
            Ok(())
        }
        async fn update_partner_memory_skills(
            &self,
            character_id: u64,
            skills: [i32; 4],
        ) -> anyhow::Result<()> {
            let mut guard = self.characters.write().expect("repo poisoned");
            if let Some(character) = guard.get_mut(&character_id) {
                character.partner_memory_skills = skills;
            }
            Ok(())
        }
        async fn update_digimon_archive(
            &self,
            character_id: u64,
            archive: Vec<odmo_types::DigimonArchiveEntry>,
        ) -> anyhow::Result<()> {
            let mut guard = self.characters.write().expect("repo poisoned");
            if let Some(character) = guard.get_mut(&character_id) {
                character.digimon_archive = archive;
            }
            Ok(())
        }
        async fn update_hatch_state(
            &self,
            character_id: u64,
            state: odmo_types::HatchState,
        ) -> anyhow::Result<()> {
            let mut guard = self.characters.write().expect("repo poisoned");
            if let Some(character) = guard.get_mut(&character_id) {
                character.hatch_state = state;
            }
            Ok(())
        }
        async fn update_partner_name(&self, character_id: u64, new_name: &str) -> anyhow::Result<()> {
            let mut guard = self.characters.write().expect("repo poisoned");
            if let Some(character) = guard.get_mut(&character_id) {
                character.partner_name = new_name.to_string();
                let active_slot = character.partner_current_slot;
                if let Some(slot) = character
                    .partner_slots
                    .iter_mut()
                    .find(|p| p.slot == active_slot)
                {
                    slot.name = new_name.to_string();
                }
            }
            Ok(())
        }
        async fn update_character_experience(
            &self,
            character_id: u64,
            tamer_level: u8,
            tamer_exp: i64,
            partner_level: u8,
            partner_exp: i64,
        ) -> anyhow::Result<()> {
            let mut guard = self.characters.write().expect("repo poisoned");
            if let Some(character) = guard.get_mut(&character_id) {
                character.level = tamer_level.max(1);
                character.current_experience = tamer_exp.max(0);
                character.partner_level = partner_level.max(1);
                character.partner_current_experience = partner_exp.max(0);
                if let Some(slot) = character
                    .partner_slots
                    .iter_mut()
                    .find(|p| p.slot == character.partner_current_slot)
                {
                    slot.level = character.partner_level;
                }
            }
            Ok(())
        }

        async fn update_seal_list(
            &self,
            character_id: u64,
            seal_list: odmo_types::SealListSnapshot,
        ) -> anyhow::Result<()> {
            let mut characters = self.characters.write().expect("repo poisoned");
            if let Some(character) = characters.get_mut(&character_id) {
                character.seal_list = seal_list;
            }
            Ok(())
        }

        async fn update_active_buffs(
            &self,
            character_id: u64,
            buffs: Vec<odmo_types::ActiveBuffSnapshot>,
        ) -> anyhow::Result<()> {
            let mut characters = self.characters.write().expect("repo poisoned");
            if let Some(character) = characters.get_mut(&character_id) {
                character.active_buffs = buffs;
            }
            Ok(())
        }
    }

    #[async_trait::async_trait]
    impl CharacterAccountRepository for InMemoryCharacterRepository {
        async fn account_by_id(&self, account_id: u64) -> anyhow::Result<Option<Account>> {
            Ok(self.accounts.get(&account_id).cloned())
        }
    }

    #[async_trait::async_trait]
    impl PortalRepository for InMemoryCharacterRepository {
        async fn portal_by_id(&self, portal_id: i32) -> anyhow::Result<Option<PortalDefinition>> {
            Ok(match portal_id {
                3004 => Some(PortalDefinition {
                    id: 3004,
                    is_local: false,
                    destination_map_id: 105,
                    destination_x: 46_521,
                    destination_y: 3_374,
                }),
                4001 => Some(PortalDefinition {
                    id: 4001,
                    is_local: false,
                    destination_map_id: 105,
                    destination_x: 39_375,
                    destination_y: 30_935,
                }),
                10001 => Some(PortalDefinition {
                    id: 10001,
                    is_local: false,
                    destination_map_id: 102,
                    destination_x: 32_615,
                    destination_y: 14_930,
                }),
                10002 => Some(PortalDefinition {
                    id: 10002,
                    is_local: false,
                    destination_map_id: 3,
                    destination_x: 18_086,
                    destination_y: 18_874,
                }),
                20001 => Some(PortalDefinition {
                    id: 20001,
                    is_local: false,
                    destination_map_id: 1303,
                    destination_x: 68_321,
                    destination_y: 39_426,
                }),
                20002 => Some(PortalDefinition {
                    id: 20002,
                    is_local: false,
                    destination_map_id: 1303,
                    destination_x: 68_321,
                    destination_y: 39_426,
                }),
                105001 => Some(PortalDefinition {
                    id: 105001,
                    is_local: false,
                    destination_map_id: 3,
                    destination_x: 19_981,
                    destination_y: 14_501,
                }),
                105002 => Some(PortalDefinition {
                    id: 105002,
                    is_local: false,
                    destination_map_id: 110,
                    destination_x: 8_802,
                    destination_y: 20_706,
                }),
                110001 => Some(PortalDefinition {
                    id: 110001,
                    is_local: false,
                    destination_map_id: 105,
                    destination_x: 20_241,
                    destination_y: 35_120,
                }),
                200002 => Some(PortalDefinition {
                    id: 200002,
                    is_local: false,
                    destination_map_id: 105,
                    destination_x: 14_776,
                    destination_y: 9_719,
                }),
                _ => None,
            })
        }
    }

    #[async_trait::async_trait]
    impl NpcShopRepository for InMemoryCharacterRepository {
        async fn shop_by_npc(
            &self,
            npc_id: i32,
            map_id: i16,
        ) -> anyhow::Result<Option<NpcShopDefinition>> {
            Ok(self
                .npc_shops
                .iter()
                .find(|shop| shop.npc_id == npc_id && shop.map_id == map_id)
                .cloned())
        }
    }

    #[async_trait::async_trait]
    impl DigiSummonRepository for InMemoryCharacterRepository {
        async fn digi_summon_products(&self) -> anyhow::Result<Vec<odmo_types::DigiSummonProduct>> {
            Ok(self.digi_summon_products.clone())
        }
    }

    #[async_trait::async_trait]
    impl ExtraEvolutionRepository for InMemoryCharacterRepository {
        async fn extra_evolution_npcs(&self) -> anyhow::Result<Vec<ExtraEvolutionNpc>> {
            Ok(self.extra_evolution_npcs.clone())
        }
    }

    #[async_trait::async_trait]
    impl EvolutionAssetRepository for InMemoryCharacterRepository {
        async fn evolution_assets(&self) -> anyhow::Result<Vec<EvolutionAsset>> {
            Ok(self.evolution_assets.clone())
        }
    }

    #[async_trait::async_trait]
    impl ItemAssetRepository for InMemoryCharacterRepository {
        async fn item_assets(&self) -> anyhow::Result<Vec<ItemAsset>> {
            Ok(self.item_assets.clone())
        }
    }

    #[async_trait::async_trait]
    impl DigimonAssetRepository for InMemoryCharacterRepository {
        async fn digimon_assets(&self) -> anyhow::Result<Vec<DigimonAsset>> {
            Ok(self.digimon_assets.clone())
        }
    }

    #[async_trait::async_trait]
    impl DigiCombineRepository for InMemoryCharacterRepository {
        async fn digi_combine_catalog(&self) -> anyhow::Result<odmo_types::DigiCombineCatalog> {
            Ok(self.digi_combine_catalog.clone())
        }
    }

    #[async_trait::async_trait]
    impl UnionCombineRepository for InMemoryCharacterRepository {
        async fn union_combine_catalog(&self) -> anyhow::Result<odmo_types::UnionCombineCatalog> {
            Ok(self.union_combine_catalog.clone())
        }
    }

    #[async_trait::async_trait]
    impl RandomBoxRepository for InMemoryCharacterRepository {
        async fn random_box_rewards(&self) -> anyhow::Result<Vec<odmo_types::RandomBoxReward>> {
            Ok(self.random_box_rewards.clone())
        }
    }

    #[async_trait::async_trait]
    impl MapMobRepository for InMemoryCharacterRepository {
        async fn mobs_by_map(&self, map_id: i16, channel: u8) -> anyhow::Result<Vec<MobSummary>> {
            Ok(self
                .mobs_by_map
                .read()
                .expect("repo poisoned")
                .get(&(map_id, channel))
                .cloned()
                .unwrap_or_default())
        }

        async fn update_mob_hp(
            &self,
            map_id: i16,
            channel: u8,
            handler: u32,
            current_hp: i32,
        ) -> anyhow::Result<()> {
            let mut mobs = self.mobs_by_map.write().expect("repo poisoned");
            if let Some(entries) = mobs.get_mut(&(map_id, channel))
                && let Some(mob) = entries.iter_mut().find(|mob| mob.handler == handler)
            {
                mob.current_hp = current_hp.max(0);
            }
            Ok(())
        }
    }

    #[async_trait::async_trait]
    impl MapDropRepository for InMemoryCharacterRepository {
        async fn drops_by_map(&self, map_id: i16, channel: u8) -> anyhow::Result<Vec<DropSummary>> {
            Ok(self
                .drops_by_map
                .read()
                .expect("repo poisoned")
                .get(&(map_id, channel))
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(apply_runtime_drop_state)
                .filter(|drop| !drop.collected)
                .collect())
        }

        async fn collect_drop(
            &self,
            character_id: u64,
            map_id: i16,
            channel: u8,
            drop_handler: u32,
        ) -> anyhow::Result<DropCollectionResult> {
            let mut characters = self.characters.write().expect("repo poisoned");
            let Some(character) = characters.get_mut(&character_id) else {
                return Ok(DropCollectionResult::Missing);
            };

            let mut drops = self.drops_by_map.write().expect("repo poisoned");
            let Some(entries) = drops.get_mut(&(map_id, channel)) else {
                return Ok(DropCollectionResult::Missing);
            };
            let kind = drop_handler >> 16;
            let Some(index) = entries.iter().position(|drop| {
                drop.handler == drop_handler
                    || ((kind == 3 || kind == 0)
                        && (drop.handler & 0xFFFF) == (drop_handler & 0xFFFF))
            }) else {
                return Ok(DropCollectionResult::Missing);
            };
            let drop = apply_runtime_drop_state(entries[index].clone());

            if drop.collected {
                entries.remove(index);
                return Ok(DropCollectionResult::Missing);
            }
            if map_distance(character.x, character.y, drop.x, drop.y) >= STOP_SEEING_DISTANCE {
                return Ok(DropCollectionResult::TooFarAway);
            }
            if drop.owner_id != 0 && drop.owner_id != character_id && !drop.no_owner {
                return Ok(DropCollectionResult::NotTheOwner);
            }

            if drop.bits_drop {
                let drop_bits = i64::from(drop.amount.max(0));
                character.inventory.bits = character.inventory.bits.saturating_add(drop_bits);
                character.inventory_bits = character.inventory_bits.saturating_add(drop_bits);
                entries.remove(index);
                return Ok(DropCollectionResult::BitsCollected {
                    drop: drop.clone(),
                    amount: drop.amount,
                    character: character.clone(),
                });
            }

            if !test_add_inventory_item(
                &mut character.inventory.items,
                character.inventory.size,
                &drop,
            ) {
                return Ok(DropCollectionResult::InventoryFull);
            }

            entries.remove(index);
            Ok(DropCollectionResult::ItemCollected {
                drop: drop.clone(),
                item_id: drop.item_id,
                amount: drop.amount.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                character: character.clone(),
            })
        }

        async fn spawn_drop(&self, mut drop: DropSummary) -> anyhow::Result<DropSummary> {
            let mut drops = self.drops_by_map.write().expect("repo poisoned");
            let next_id = drops
                .values()
                .flatten()
                .map(|existing| existing.id)
                .max()
                .unwrap_or(500)
                .saturating_add(1);
            let entries = drops.entry((drop.map_id, drop.channel)).or_default();
            let next_handler = entries
                .iter()
                .map(|existing| existing.handler & 0xFFFF)
                .max()
                .map_or(49_200, |h| h.saturating_add(1).max(49_200));
            drop.id = next_id;
            drop.handler = next_handler;
            entries.push(drop.clone());
            Ok(drop)
        }
    }

    #[async_trait::async_trait]
    impl MailRepository for InMemoryCharacterRepository {
        async fn list_mails_by_character(&self, character_id: u64) -> anyhow::Result<Vec<MailRecord>> {
            let mut result: Vec<MailRecord> = self
                .mails
                .read()
                .expect("mail repo poisoned")
                .iter()
                .filter(|m| m.recipient_character_id == character_id)
                .cloned()
                .collect();
            result.sort_by(|a, b| b.created_at_unix.cmp(&a.created_at_unix).then_with(|| b.id.cmp(&a.id)));
            Ok(result)
        }

        async fn mail_by_id(&self, character_id: u64, mail_id: u64) -> anyhow::Result<Option<MailRecord>> {
            Ok(self
                .mails
                .read()
                .expect("mail repo poisoned")
                .iter()
                .find(|m| m.id == mail_id && m.recipient_character_id == character_id)
                .cloned())
        }

        async fn create_mail(&self, mut mail: MailRecord) -> anyhow::Result<MailRecord> {
            let mut next = self.next_mail_id.write().expect("mail seq poisoned");
            if *next == 0 {
                *next = 1;
            }
            mail.id = *next;
            *next = next.saturating_add(1);
            self.mails.write().expect("mail repo poisoned").push(mail.clone());
            Ok(mail)
        }

        async fn mark_mail_read(&self, character_id: u64, mail_id: u64) -> anyhow::Result<Option<MailRecord>> {
            let mut guard = self.mails.write().expect("mail repo poisoned");
            if let Some(mail) = guard
                .iter_mut()
                .find(|m| m.id == mail_id && m.recipient_character_id == character_id)
            {
                mail.is_read = true;
                return Ok(Some(mail.clone()));
            }
            Ok(None)
        }

        async fn withdraw_mail_attachments(
            &self,
            character_id: u64,
            mail_id: u64,
        ) -> anyhow::Result<Option<MailRecord>> {
            let mut guard = self.mails.write().expect("mail repo poisoned");
            let Some(mail) = guard
                .iter_mut()
                .find(|m| m.id == mail_id && m.recipient_character_id == character_id)
            else {
                return Ok(None);
            };
            if mail.has_withdrawn || (mail.bits == 0 && mail.items.is_empty()) {
                return Ok(None);
            }
            let pre = mail.clone();
            mail.has_withdrawn = true;
            mail.bits = 0;
            mail.items.clear();
            Ok(Some(pre))
        }

        async fn delete_mails(
            &self,
            character_id: u64,
            mail_ids: &[u64],
        ) -> anyhow::Result<(Vec<u64>, Vec<u64>)> {
            let mut guard = self.mails.write().expect("mail repo poisoned");
            let mut removed = Vec::new();
            let mut failed = Vec::new();
            for &mail_id in mail_ids {
                if let Some(pos) = guard
                    .iter()
                    .position(|m| m.id == mail_id && m.recipient_character_id == character_id)
                {
                    let rec = &guard[pos];
                    if !rec.has_withdrawn && (rec.bits > 0 || !rec.items.is_empty()) {
                        failed.push(mail_id);
                    } else {
                        guard.remove(pos);
                        removed.push(mail_id);
                    }
                } else {
                    failed.push(mail_id);
                }
            }
            Ok((removed, failed))
        }

        async fn purge_expired_mails(&self, character_id: u64, now_unix: u32) -> anyhow::Result<Vec<u64>> {
            let mut guard = self.mails.write().expect("mail repo poisoned");
            let mut expired = Vec::new();
            guard.retain(|m| {
                let drop = m.recipient_character_id == character_id
                    && m.expires_at_unix > 0
                    && m.expires_at_unix <= now_unix;
                if drop {
                    expired.push(m.id);
                }
                !drop
            });
            Ok(expired)
        }
    }

    #[async_trait::async_trait]
    impl Feature14Repository for InMemoryCharacterRepository {
        async fn upsert_damage_skin(
            &self,
            _character_id: u64,
            _skin_type: i16,
            _skin_id: i32,
            _equipped_slot: Option<i16>,
        ) -> anyhow::Result<()> {
            Ok(())
        }

        async fn claim_recompense(&self, _character_id: u64, _reward_id: i32) -> anyhow::Result<bool> {
            Ok(true)
        }

        async fn list_presets(&self, _character_id: u64) -> anyhow::Result<Vec<(i16, bool, String, i32)>> {
            Ok(Vec::new())
        }

        async fn upsert_circuit_module(
            &self,
            _character_id: u64,
            _module_index: i32,
            _flag: i16,
            _item_record: &[u8],
            _equipped_slot: Option<i16>,
        ) -> anyhow::Result<()> {
            Ok(())
        }

        async fn upsert_explore_slot(
            &self,
            _character_id: u64,
            _slot_key: i32,
            _unlocked: bool,
            _digimon_type: i32,
            _flag: i16,
            _started_at_unix: i64,
            _duration_secs: i32,
        ) -> anyhow::Result<()> {
            Ok(())
        }

        async fn upsert_breakthrough(
            &self,
            _character_id: u64,
            _partner_slot: i16,
            _level: i32,
            _exp: i32,
        ) -> anyhow::Result<()> {
            Ok(())
        }

        async fn increment_make_limit(
            &self,
            _character_id: u64,
            _limit_key: i32,
            _reset_key: &str,
        ) -> anyhow::Result<i32> {
            Ok(1)
        }
    }

    #[async_trait::async_trait]
    impl GuildRepository for InMemoryCharacterRepository {
        async fn load_guilds(&self) -> anyhow::Result<Vec<GuildSnapshot>> {
            let mut guilds: Vec<GuildSnapshot> = self
                .guilds
                .read()
                .expect("guild repo poisoned")
                .values()
                .cloned()
                .collect();
            guilds.sort_by_key(|g| g.id);
            Ok(guilds)
        }

        async fn save_guild(&self, guild: &GuildSnapshot) -> anyhow::Result<()> {
            self.guilds
                .write()
                .expect("guild repo poisoned")
                .insert(guild.id, guild.clone());
            let member_ids: std::collections::HashSet<u64> =
                guild.members.iter().map(|m| m.character_id).collect();
            let mut characters = self.characters.write().expect("repo poisoned");
            for character in characters.values_mut() {
                if member_ids.contains(&character.id) {
                    character.guild = Some(guild.clone());
                } else if character.guild.as_ref().is_some_and(|g| g.id == guild.id) {
                    character.guild = None;
                }
            }
            Ok(())
        }

        async fn delete_guild(&self, guild_id: u32, member_ids: &[u64]) -> anyhow::Result<()> {
            self.guilds
                .write()
                .expect("guild repo poisoned")
                .remove(&guild_id);
            let mut characters = self.characters.write().expect("repo poisoned");
            for character in characters.values_mut() {
                if character.guild.as_ref().is_some_and(|g| g.id == guild_id)
                    || member_ids.contains(&character.id)
                {
                    character.guild = None;
                }
            }
            Ok(())
        }
    }

    fn unique_test_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("odmo-game-{name}-{}", uuid::Uuid::new_v4()))
    }

    async fn establish_party(
        app: &GameApplication,
        inviter_id: u64,
        invitee_id: u64,
        invitee_name: &str,
        inviter_name: &str,
    ) {
        let mut inviter_session = GameSession::new(1);
        inviter_session.character_id = Some(inviter_id);
        app.handle_request(
            &mut inviter_session,
            GameRequest::PartyInvite {
                target_name: invitee_name.to_string(),
            },
        ).await
        .expect("invite should be delivered");

        let mut invitee_session = GameSession::new(2);
        invitee_session.character_id = Some(invitee_id);
        app.handle_request(
            &mut invitee_session,
            GameRequest::PartyInviteResponse {
                result_type: PARTY_INVITE_ACCEPTED,
                inviter_name: inviter_name.to_string(),
            },
        ).await
        .expect("accept should create party");
    }

    fn test_add_inventory_item(
        items: &mut Vec<odmo_types::ItemRecord>,
        size: u16,
        drop: &DropSummary,
    ) -> bool {
        let limit = usize::from(size);
        let safe_amount = drop.amount.max(1);
        if let Some(existing) = items
            .iter_mut()
            .take(limit)
            .find(|item| item.item_id == drop.item_id && item.amount > 0)
        {
            existing.amount = existing.amount.saturating_add(safe_amount);
            existing.record.resize(69, 0);
            existing.record[0..4].copy_from_slice(&existing.item_id.to_le_bytes());
            existing.record[4..8].copy_from_slice(&existing.amount.to_le_bytes());
            return true;
        }

        if let Some(empty) = items
            .iter_mut()
            .take(limit)
            .find(|item| item.item_id <= 0 || item.amount <= 0)
        {
            let mut record = odmo_types::ItemRecord {
                item_id: drop.item_id,
                amount: safe_amount,
                ..odmo_types::ItemRecord::default()
            };
            record.record[0..4].copy_from_slice(&record.item_id.to_le_bytes());
            record.record[4..8].copy_from_slice(&record.amount.to_le_bytes());
            *empty = record;
            return true;
        }

        if items.len() >= limit {
            return false;
        }

        let mut record = odmo_types::ItemRecord {
            item_id: drop.item_id,
            amount: safe_amount,
            ..odmo_types::ItemRecord::default()
        };
        record.record[0..4].copy_from_slice(&record.item_id.to_le_bytes());
        record.record[4..8].copy_from_slice(&record.amount.to_le_bytes());
        items.push(record);
        true
    }

    #[tokio::test]
    async fn initial_information_requires_ticket() {
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("missing-ticket"),
            },
            Arc::new(InMemoryCharacterRepository::demo()),
        ).await;
        let mut session = GameSession::new(1);
        let error = app
            .handle_request(
                &mut session,
                GameRequest::InitialInformation {
                    account_id: 1,
                    access_code: 0,
                },
            ).await
            .expect_err("ticket should be required");
        assert!(matches!(error, GameFlowError::MissingSessionTicket(1)));
    }

    #[tokio::test]
    async fn initial_information_returns_bootstrap_packet() {
        let portal_state_dir = unique_test_dir("with-ticket");
        let bridge = PortalBridge::from_json(portal_state_dir.clone()).expect("bridge");
        bridge
            .store_game_session_ticket(&GameSessionTicket {
                token: "0".to_string(),
                account_id: 1,
                character_id: 100,
            }).await
            .expect("store ticket");

        let app = GameApplication::new(
            GameServiceConfig { portal_state_dir },
            Arc::new(InMemoryCharacterRepository::demo()),
        ).await;
        let mut session = GameSession::new(1);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::InitialInformation {
                    account_id: 1,
                    access_code: 0,
                },
            ).await
            .expect("bootstrap should succeed");
        assert_eq!(responses.len(), 2);
        let first_raw = PacketReader::from_frame(&responses[0]).expect("initial info frame");
        assert_eq!(
            first_raw.packet_type,
            odmo_protocol::opcode::game::INITIAL_INFO_RESPONSE
        );
        let union_raw = PacketReader::from_frame(&responses[1]).expect("union init frame");
        assert_eq!(
            union_raw.packet_type,
            odmo_protocol::opcode::game::NTF_INIT_UNION_DATA
        );
        assert_ne!(
            union_raw.packet_type,
            odmo_protocol::opcode::game::UNION_INIT_DATA
        );
        assert_eq!(union_raw.payload, [0, 0, 0, 0]);
    }

    #[tokio::test]
    async fn initial_information_requires_the_ticket_access_code() {
        let portal_state_dir = unique_test_dir("wrong-access-code");
        let bridge = PortalBridge::from_json(portal_state_dir.clone()).expect("bridge");
        bridge
            .store_game_session_ticket(&GameSessionTicket {
                token: "777".to_string(),
                account_id: 1,
                character_id: 100,
            }).await
            .expect("store ticket");
        let app = GameApplication::new(
            GameServiceConfig { portal_state_dir },
            Arc::new(InMemoryCharacterRepository::demo()),
        ).await;

        // Knowing the account id is not enough.
        for access_code in [0, 1, 776] {
            let mut session = GameSession::new(1);
            assert!(
                app.handle_request(
                    &mut session,
                    GameRequest::InitialInformation {
                        account_id: 1,
                        access_code,
                    },
                ).await
                .is_err(),
                "access code {access_code}"
            );
            assert_eq!(session.character_id, None);
        }

        // The client holding the code gets in, and again on a reconnect.
        for seed in [2, 3] {
            let mut session = GameSession::new(seed);
            app.handle_request(
                &mut session,
                GameRequest::InitialInformation {
                    account_id: 1,
                    access_code: 777,
                },
            ).await
            .expect("matching access code");
            assert_eq!(session.character_id, Some(100));
        }
    }

    #[tokio::test]
    async fn initial_information_allows_reconnect_with_same_ticket() {
        let portal_state_dir = unique_test_dir("reconnect-ticket");
        let bridge = PortalBridge::from_json(portal_state_dir.clone()).expect("bridge");
        bridge
            .store_game_session_ticket(&GameSessionTicket {
                token: "0".to_string(),
                account_id: 1,
                character_id: 100,
            }).await
            .expect("store ticket");

        let app = GameApplication::new(
            GameServiceConfig { portal_state_dir },
            Arc::new(InMemoryCharacterRepository::demo()),
        ).await;

        let mut first_session = GameSession::new(1);
        let first = app
            .handle_request(
                &mut first_session,
                GameRequest::InitialInformation {
                    account_id: 1,
                    access_code: 0,
                },
            ).await
            .expect("first bootstrap should succeed");
        assert_eq!(first.len(), 2);

        let mut reconnect_session = GameSession::new(2);
        let reconnect = app
            .handle_request(
                &mut reconnect_session,
                GameRequest::InitialInformation {
                    account_id: 1,
                    access_code: 0,
                },
            ).await
            .expect("reconnect bootstrap should also succeed");
        assert_eq!(reconnect.len(), 2);
        assert_eq!(reconnect_session.character_id, Some(100));
    }

    #[tokio::test]
    async fn complementar_information_returns_follow_up_packets() {
        let portal_state_dir = unique_test_dir("complementary");
        let bridge = PortalBridge::from_json(portal_state_dir.clone()).expect("bridge");
        bridge
            .store_game_session_ticket(&GameSessionTicket {
                token: "0".to_string(),
                account_id: 1,
                character_id: 100,
            }).await
            .expect("store ticket");
        bridge
            .store_game_session_ticket(&GameSessionTicket {
                token: "0".to_string(),
                account_id: 2,
                character_id: 200,
            }).await
            .expect("store friend ticket");

        let app = GameApplication::new(
            GameServiceConfig { portal_state_dir },
            Arc::new(InMemoryCharacterRepository::demo()),
        ).await;
        let mut existing_session = GameSession::new(2);
        app.handle_request(
            &mut existing_session,
            GameRequest::InitialInformation {
                account_id: 2,
                access_code: 0,
            },
        ).await
        .expect("existing occupant bootstrap should succeed");
        app.handle_request(&mut existing_session, GameRequest::ComplementarInformation).await
            .expect("existing occupant should register map presence");

        let mut session = GameSession::new(1);
        app.handle_request(
            &mut session,
            GameRequest::InitialInformation {
                account_id: 1,
                access_code: 0,
            },
        ).await
        .expect("bootstrap should succeed");

        let responses = app
            .handle_request(&mut session, GameRequest::ComplementarInformation).await
            .expect("follow-up should succeed");
        let packet_types: Vec<i16> = responses
            .iter()
            .map(|frame| {
                PacketReader::from_frame(frame)
                    .expect("frame should decode")
                    .packet_type
            })
            .collect();

        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::SEALS),
            "complementary flow should include seals",
        );
        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::TIME_REWARD),
            "complementary flow should include daily time reward",
        );
        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::AVAILABLE_RELATIONS),
            "complementary flow should include tamer relations",
        );
        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::TAMER_ATTENDANCE),
            "complementary flow should include attendance",
        );
        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::GUILD_INFORMATION),
            "complementary flow should include guild information",
        );
        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::LOAD_UNLOAD_ENTITY),
            "complementary flow should include load/unload spawn packets for existing occupants",
        );
        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::LOAD_BUFFS),
            "map visibility should include load-buffs packets",
        );
        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::XAI_INFO),
            "complementary flow should include xai info when equipped",
        );
        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::TAMER_XAI_RESOURCES),
            "complementary flow should include tamer xai resources when equipped",
        );
        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::GUILD_HISTORIC),
            "complementary flow should include guild historic",
        );
        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::GUILD_RANK),
            "complementary flow should include guild rank when present",
        );
        assert!(
            !packet_types.contains(&odmo_protocol::opcode::game::MEMBERSHIP),
            "complementary flow should not push unsolicited membership state",
        );
        assert!(
            responses.len() >= 18,
            "complementary flow should emit the expanded legacy-like follow-up set",
        );
    }

    #[tokio::test]
    async fn membership_request_returns_unix_expiration_status() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("membership-status"),
            },
            repo.clone(),
        ).await;
        let mut session = GameSession::new(1);
        session.character_id = Some(100);

        let inactive = app
            .handle_request(&mut session, GameRequest::Membership).await
            .expect("inactive membership request succeeds");
        assert_eq!(inactive.len(), 1);
        let inactive_raw = PacketReader::from_frame(&inactive[0]).expect("inactive frame decodes");
        assert_eq!(
            inactive_raw.packet_type,
            odmo_protocol::opcode::game::MEMBERSHIP
        );
        assert_eq!(inactive_raw.payload, [0, 0, 0, 0, 0]);

        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .expect("character")
            .membership_seconds = 3_600;

        let before = unix_timestamp();
        let active = app
            .handle_request(&mut session, GameRequest::Membership).await
            .expect("active membership request succeeds");
        let after = unix_timestamp();
        assert_eq!(active.len(), 1);
        let active_raw = PacketReader::from_frame(&active[0]).expect("active frame decodes");
        assert_eq!(
            active_raw.packet_type,
            odmo_protocol::opcode::game::MEMBERSHIP
        );
        assert_eq!(active_raw.payload.len(), 5);
        assert_eq!(active_raw.payload[0], 1);
        let expire_ts = u32::from_le_bytes(active_raw.payload[1..5].try_into().unwrap());
        assert!(
            expire_ts >= before.saturating_add(3_600) && expire_ts <= after.saturating_add(3_600),
            "expected expiration timestamp in [{}, {}], got {expire_ts}",
            before.saturating_add(3_600),
            after.saturating_add(3_600)
        );
    }

    #[tokio::test]
    async fn emoticon_request_consumes_option_payload_without_response() {
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("emoticon-oneway"),
            },
            Arc::new(InMemoryCharacterRepository::demo()),
        ).await;
        let mut session = GameSession::new(1);
        session.character_id = Some(100);

        let responses = app
            .handle_request(
                &mut session,
                GameRequest::Emoticon {
                    emoticon_type: 0,
                    value: -1,
                },
            ).await
            .expect("one-way option payload succeeds");
        assert!(responses.is_empty());
    }

    #[tokio::test]
    async fn complementar_information_enqueues_friend_connect_for_friended_characters() {
        let portal_state_dir = unique_test_dir("friend-connect");
        let bridge = PortalBridge::from_json(portal_state_dir.clone()).expect("bridge");
        bridge
            .store_game_session_ticket(&GameSessionTicket {
                token: "0".to_string(),
                account_id: 1,
                character_id: 100,
            }).await
            .expect("store ticket");
        bridge
            .store_game_session_ticket(&GameSessionTicket {
                token: "0".to_string(),
                account_id: 2,
                character_id: 200,
            }).await
            .expect("store friend ticket");

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: portal_state_dir.clone(),
            },
            Arc::new(InMemoryCharacterRepository::demo()),
        ).await;

        let mut friend_session = GameSession::new(2);
        app.handle_request(
            &mut friend_session,
            GameRequest::InitialInformation {
                account_id: 2,
                access_code: 0,
            },
        ).await
        .expect("friend bootstrap should succeed");
        app.handle_request(&mut friend_session, GameRequest::ComplementarInformation).await
            .expect("friend follow-up should register map presence");

        let mut announcer_session = GameSession::new(1);
        app.handle_request(
            &mut announcer_session,
            GameRequest::InitialInformation {
                account_id: 1,
                access_code: 0,
            },
        ).await
        .expect("bootstrap should succeed");
        app.handle_request(&mut announcer_session, GameRequest::ComplementarInformation).await
            .expect("follow-up should succeed");

        let responses = app
            .handle_request(&mut friend_session, GameRequest::KeepConnection).await
            .expect("friend keep-connection should flush notifications");
        let packet_types: Vec<i16> = responses
            .iter()
            .map(|frame| {
                PacketReader::from_frame(frame)
                    .expect("frame should decode")
                    .packet_type
            })
            .collect();

        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::FRIEND_CONNECT),
            "friend should receive friend-connect notification after announcer login",
        );
        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::LOAD_UNLOAD_ENTITY),
            "friend should receive map spawn notification after announcer login",
        );
        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::LOAD_BUFFS),
            "friend visibility should include load-buffs packets",
        );
    }

    #[tokio::test]
    async fn disconnect_enqueues_unload_for_remaining_map_occupants() {
        let portal_state_dir = unique_test_dir("map-unload");
        let bridge = PortalBridge::from_json(portal_state_dir.clone()).expect("bridge");
        bridge
            .store_game_session_ticket(&GameSessionTicket {
                token: "0".to_string(),
                account_id: 1,
                character_id: 100,
            }).await
            .expect("store ticket");
        bridge
            .store_game_session_ticket(&GameSessionTicket {
                token: "0".to_string(),
                account_id: 2,
                character_id: 200,
            }).await
            .expect("store friend ticket");

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: portal_state_dir.clone(),
            },
            Arc::new(InMemoryCharacterRepository::demo()),
        ).await;

        let mut occupant_session = GameSession::new(1);
        app.handle_request(
            &mut occupant_session,
            GameRequest::InitialInformation {
                account_id: 1,
                access_code: 0,
            },
        ).await
        .expect("occupant bootstrap should succeed");
        app.handle_request(&mut occupant_session, GameRequest::ComplementarInformation).await
            .expect("occupant should register map presence");

        let mut leaving_session = GameSession::new(2);
        app.handle_request(
            &mut leaving_session,
            GameRequest::InitialInformation {
                account_id: 2,
                access_code: 0,
            },
        ).await
        .expect("leaving bootstrap should succeed");
        app.handle_request(&mut leaving_session, GameRequest::ComplementarInformation).await
            .expect("leaving should register map presence");

        app.handle_request(&mut occupant_session, GameRequest::KeepConnection).await
            .expect("occupant should first observe the leaving tamer");

        app.handle_disconnect(&leaving_session).await
            .expect("disconnect cleanup should succeed");

        let responses = app
            .handle_request(&mut occupant_session, GameRequest::KeepConnection).await
            .expect("occupant keep-connection should flush unload");
        let packet_types: Vec<i16> = responses
            .iter()
            .map(|frame| {
                PacketReader::from_frame(frame)
                    .expect("frame should decode")
                    .packet_type
            })
            .collect();

        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::LOAD_UNLOAD_ENTITY),
            "remaining occupant should receive unload notification after disconnect",
        );
    }

    #[tokio::test]
    async fn keep_connection_unloads_tamers_that_moved_out_of_visibility_range() {
        let portal_state_dir = unique_test_dir("distance-hide");
        let bridge = PortalBridge::from_json(portal_state_dir.clone()).expect("bridge");
        bridge
            .upsert_map_presence(&CharacterSummary {
                id: 300,
                account_id: 3,
                name: "FarAway".to_string(),
                partner_name: "Patamon".to_string(),
                general_handler: 13_000,
                partner_handler: 23_000,
                x: 99_999,
                y: 99_999,
                partner_x: 99_999,
                partner_y: 99_999,
                ..CharacterSummary::default()
            }).await
            .expect("store far occupant");

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: portal_state_dir.clone(),
            },
            Arc::new(InMemoryCharacterRepository::demo()),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        session.registered_map_presence = true;
        session.viewed_characters.insert(
            300,
            CharacterSummary {
                id: 300,
                account_id: 3,
                name: "FarAway".to_string(),
                partner_name: "Patamon".to_string(),
                general_handler: 13_000,
                partner_handler: 23_000,
                x: 99_999,
                y: 99_999,
                partner_x: 99_999,
                partner_y: 99_999,
                ..CharacterSummary::default()
            },
        );

        let responses = app
            .handle_request(&mut session, GameRequest::KeepConnection).await
            .expect("visibility reconciliation should succeed");
        let packet_types: Vec<i16> = responses
            .iter()
            .map(|frame| {
                PacketReader::from_frame(frame)
                    .expect("frame should decode")
                    .packet_type
            })
            .collect();

        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::LOAD_UNLOAD_ENTITY),
            "keep-connection should unload tamers outside visibility range",
        );
    }

    #[tokio::test]
    async fn complementar_information_loads_visible_mobs() {
        let portal_state_dir = unique_test_dir("mob-load");
        let bridge = PortalBridge::from_json(portal_state_dir.clone()).expect("bridge");
        bridge
            .store_game_session_ticket(&GameSessionTicket {
                token: "0".to_string(),
                account_id: 1,
                character_id: 100,
            }).await
            .expect("store ticket");

        let app = GameApplication::new(
            GameServiceConfig { portal_state_dir },
            Arc::new(InMemoryCharacterRepository::demo()),
        ).await;

        let mut session = GameSession::new(1);
        app.handle_request(
            &mut session,
            GameRequest::InitialInformation {
                account_id: 1,
                access_code: 0,
            },
        ).await
        .expect("bootstrap should succeed");

        // ComplementarInformation handler internally calls register_map_presence then reconcile.
        let responses = app
            .handle_request(&mut session, GameRequest::ComplementarInformation).await
            .expect("follow-up should succeed");
        let load_unload_payloads: Vec<Vec<u8>> = responses
            .iter()
            .filter_map(|frame| {
                let raw = PacketReader::from_frame(frame).ok()?;
                (raw.packet_type == odmo_protocol::opcode::game::LOAD_UNLOAD_ENTITY)
                    .then_some(raw.payload)
            })
            .collect();
        let load_buffs_payloads: Vec<Vec<u8>> = responses
            .iter()
            .filter_map(|frame| {
                let raw = PacketReader::from_frame(frame).ok()?;
                (raw.packet_type == odmo_protocol::opcode::game::LOAD_BUFFS).then_some(raw.payload)
            })
            .collect();

        assert!(
            load_unload_payloads
                .iter()
                .any(|payload| payload.first() == Some(&3)),
            "complementary flow should include a load-mob entity packet",
        );
        assert!(
            load_buffs_payloads
                .iter()
                .any(|payload| payload.first() == Some(&16)),
            "complementary flow should include a load-mob buffs packet",
        );
    }

    #[tokio::test]
    async fn keep_connection_unloads_mobs_that_moved_out_of_visibility_range() {
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("mob-distance-hide"),
            },
            Arc::new(InMemoryCharacterRepository::demo()),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        session.registered_map_presence = true;
        session.viewed_mobs.insert(
            401,
            MobSummary {
                id: 401,
                map_id: DEFAULT_START_MAP_ID,
                channel: 0,
                handler: 34_001,
                type_id: 51_002,
                x: 99_999,
                y: 99_999,
                previous_x: 99_950,
                previous_y: 99_950,
                ..MobSummary::default()
            },
        );

        let responses = app
            .handle_request(&mut session, GameRequest::KeepConnection).await
            .expect("mob visibility reconciliation should succeed");
        let unload_payloads: Vec<Vec<u8>> = responses
            .iter()
            .filter_map(|frame| {
                let raw = PacketReader::from_frame(frame).ok()?;
                (raw.packet_type == odmo_protocol::opcode::game::LOAD_UNLOAD_ENTITY
                    && raw.payload.first() == Some(&4))
                .then_some(raw.payload)
            })
            .collect();

        assert!(
            !unload_payloads.is_empty(),
            "keep-connection should unload mobs outside visibility range",
        );
    }

    #[tokio::test]
    async fn complementar_information_loads_visible_drops() {
        let portal_state_dir = unique_test_dir("drop-load");
        let bridge = PortalBridge::from_json(portal_state_dir.clone()).expect("bridge");
        bridge
            .store_game_session_ticket(&GameSessionTicket {
                token: "0".to_string(),
                account_id: 1,
                character_id: 100,
            }).await
            .expect("store ticket");

        let app = GameApplication::new(
            GameServiceConfig { portal_state_dir },
            Arc::new(InMemoryCharacterRepository::demo()),
        ).await;

        let mut session = GameSession::new(1);
        app.handle_request(
            &mut session,
            GameRequest::InitialInformation {
                account_id: 1,
                access_code: 0,
            },
        ).await
        .expect("bootstrap should succeed");

        // ComplementarInformation handler internally calls register_map_presence then reconcile.
        let responses = app
            .handle_request(&mut session, GameRequest::ComplementarInformation).await
            .expect("follow-up should succeed");
        let load_unload_payloads: Vec<Vec<u8>> = responses
            .iter()
            .filter_map(|frame| {
                let raw = PacketReader::from_frame(frame).ok()?;
                (raw.packet_type == odmo_protocol::opcode::game::LOAD_UNLOAD_ENTITY)
                    .then_some(raw.payload)
            })
            .collect();

        assert!(
            load_unload_payloads
                .iter()
                .any(|payload| payload.first() == Some(&3)),
            "complementary flow should include a load-drop entity packet",
        );
    }

    #[tokio::test]
    async fn keep_connection_unloads_drops_that_moved_out_of_visibility_range() {
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("drop-distance-hide"),
            },
            Arc::new(InMemoryCharacterRepository::demo()),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        session.registered_map_presence = true;
        session.viewed_drops.insert(
            501,
            DropSummary {
                id: 501,
                map_id: DEFAULT_START_MAP_ID,
                channel: 0,
                handler: 49_201,
                item_id: 5101,
                amount: 1,
                x: 99_999,
                y: 99_999,
                no_owner: true,
                ..DropSummary::default()
            },
        );

        let responses = app
            .handle_request(&mut session, GameRequest::KeepConnection).await
            .expect("drop visibility reconciliation should succeed");
        let unload_payloads: Vec<Vec<u8>> = responses
            .iter()
            .filter_map(|frame| {
                let raw = PacketReader::from_frame(frame).ok()?;
                (raw.packet_type == odmo_protocol::opcode::game::LOAD_UNLOAD_ENTITY
                    && raw.payload.first() == Some(&4))
                .then_some(raw.payload)
            })
            .collect();

        assert!(
            !unload_payloads.is_empty(),
            "keep-connection should unload drops outside visibility range",
        );
    }

    #[tokio::test]
    async fn loot_item_collects_bits_drop_and_reloads_inventory() {
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("loot-bits"),
            },
            Arc::new(InMemoryCharacterRepository::demo()),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        session.registered_map_presence = true;

        let responses = app
            .handle_request(
                &mut session,
                GameRequest::LootItem {
                    drop_handler: 49_200,
                },
            ).await
            .expect("bits loot should succeed");
        let packet_types: Vec<i16> = responses
            .iter()
            .map(|frame| {
                PacketReader::from_frame(frame)
                    .expect("frame should decode")
                    .packet_type
            })
            .collect();

        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::PICK_BITS),
            "bits loot should emit pick-bits packet",
        );
        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::LOAD_UNLOAD_ENTITY),
            "bits loot should unload the collected drop",
        );
        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::LOAD_INVENTORY),
            "bits loot should reload inventory after updating bits",
        );
    }

    #[tokio::test]
    async fn loot_item_collects_item_drop_when_owner_is_lost() {
        let repo = InMemoryCharacterRepository::demo();
        repo.drops_by_map
            .write()
            .expect("repo poisoned")
            .entry((DEFAULT_START_MAP_ID, 0))
            .or_default()
            .push(DropSummary {
                id: 502,
                map_id: DEFAULT_START_MAP_ID,
                channel: 0,
                handler: 49_202,
                owner_id: 0,
                owner_handler: 0,
                item_id: 6001,
                amount: 2,
                x: DEFAULT_START_X,
                y: DEFAULT_START_Y,
                owner_expires_at_unix: current_unix_timestamp().saturating_sub(2),
                expires_at_unix: current_unix_timestamp() + 30,
                no_owner: true,
                ..DropSummary::default()
            });

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("loot-item"),
            },
            Arc::new(repo),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        session.registered_map_presence = true;

        let responses = app
            .handle_request(
                &mut session,
                GameRequest::LootItem {
                    drop_handler: 49_202,
                },
            ).await
            .expect("item loot should succeed");
        let packet_types: Vec<i16> = responses
            .iter()
            .map(|frame| {
                PacketReader::from_frame(frame)
                    .expect("frame should decode")
                    .packet_type
            })
            .collect();

        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::LOOT_ITEM),
            "item loot should emit pick-item packet",
        );
        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::LOAD_INVENTORY),
            "item loot should reload inventory after pickup",
        );
    }

    #[tokio::test]
    async fn loot_item_fails_for_foreign_owned_drop() {
        let repo = InMemoryCharacterRepository::demo();
        repo.drops_by_map
            .write()
            .expect("repo poisoned")
            .entry((DEFAULT_START_MAP_ID, 0))
            .or_default()
            .push(DropSummary {
                id: 503,
                map_id: DEFAULT_START_MAP_ID,
                channel: 0,
                handler: 49_203,
                owner_id: 200,
                owner_handler: 12_000,
                item_id: 7001,
                amount: 1,
                x: 14_925,
                y: 9_965,
                owner_expires_at_unix: current_unix_timestamp() + 60,
                expires_at_unix: current_unix_timestamp() + 90,
                ..DropSummary::default()
            });

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("loot-owner-fail"),
            },
            Arc::new(repo),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        session.registered_map_presence = true;

        let responses = app
            .handle_request(
                &mut session,
                GameRequest::LootItem {
                    drop_handler: 49_203,
                },
            ).await
            .expect("owner failure should still respond cleanly");
        let packet_types: Vec<i16> = responses
            .iter()
            .map(|frame| {
                PacketReader::from_frame(frame)
                    .expect("frame should decode")
                    .packet_type
            })
            .collect();

        assert!(
            packet_types.contains(&odmo_protocol::opcode::game::PICK_ITEM_FAIL),
            "foreign owned drop should return pick-item-fail",
        );
    }

    #[tokio::test]
    async fn party_invite_accept_bootstraps_party_contract() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("party-accept"),
            },
            repo,
        ).await
        .with_broadcast(broadcast.clone());

        let mut inviter_session = GameSession::new(1);
        inviter_session.character_id = Some(100);

        let invite_responses = app
            .handle_request(
                &mut inviter_session,
                GameRequest::PartyInvite {
                    target_name: "Matt".to_string(),
                },
            ).await
            .expect("invite should be accepted for online target");
        assert!(
            invite_responses.is_empty(),
            "invite sender should not receive immediate local packets on success",
        );

        let invite_packets = broadcast.packets_for(200);
        assert_eq!(
            invite_packets.len(),
            1,
            "target should receive one invite packet"
        );
        assert_eq!(
            PacketReader::from_frame(&invite_packets[0])
                .expect("invite frame should decode")
                .packet_type,
            odmo_protocol::opcode::game::PARTY_INVITE,
        );

        let mut target_session = GameSession::new(2);
        target_session.character_id = Some(200);

        let responses = app
            .handle_request(
                &mut target_session,
                GameRequest::PartyInviteResponse {
                    result_type: PARTY_INVITE_ACCEPTED,
                    inviter_name: "AdminTamer".to_string(),
                },
            ).await
            .expect("accept should create party");
        assert_eq!(
            responses.len(),
            1,
            "invitee should receive party member list"
        );
        assert_eq!(
            PacketReader::from_frame(&responses[0])
                .expect("member-list frame should decode")
                .packet_type,
            odmo_protocol::opcode::game::PARTY_MEMBER_LIST,
        );

        let inviter_packets = broadcast.packets_for(100);
        let inviter_types: Vec<i16> = inviter_packets
            .iter()
            .map(|frame| {
                PacketReader::from_frame(frame)
                    .expect("leader frame should decode")
                    .packet_type
            })
            .collect();
        assert!(
            inviter_types.contains(&odmo_protocol::opcode::game::PARTY_CREATED),
            "leader should receive party-created packet",
        );
        assert!(
            inviter_types.contains(&odmo_protocol::opcode::game::PARTY_INVITE_RESPONSE),
            "leader should receive invite-result packet",
        );
        assert!(
            inviter_types.contains(&odmo_protocol::opcode::game::PARTY_JOIN),
            "leader should receive join packet for the new member",
        );
    }

    #[tokio::test]
    async fn party_invite_reject_notifies_inviter() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("party-reject"),
            },
            repo,
        ).await
        .with_broadcast(broadcast.clone());

        let mut inviter_session = GameSession::new(1);
        inviter_session.character_id = Some(100);
        app.handle_request(
            &mut inviter_session,
            GameRequest::PartyInvite {
                target_name: "Matt".to_string(),
            },
        ).await
        .expect("invite should be delivered");

        let mut target_session = GameSession::new(2);
        target_session.character_id = Some(200);
        let responses = app
            .handle_request(
                &mut target_session,
                GameRequest::PartyInviteResponse {
                    result_type: PARTY_INVITE_REJECTED,
                    inviter_name: "AdminTamer".to_string(),
                },
            ).await
            .expect("reject should notify inviter");
        assert!(
            responses.is_empty(),
            "reject should not send local packets to invitee"
        );

        let inviter_packets = broadcast.packets_for(100);
        let inviter_types: Vec<i16> = inviter_packets
            .iter()
            .map(|frame| {
                PacketReader::from_frame(frame)
                    .expect("leader frame should decode")
                    .packet_type
            })
            .collect();
        assert!(
            inviter_types.contains(&odmo_protocol::opcode::game::PARTY_INVITE_RESPONSE),
            "inviter should receive reject result packet",
        );
    }

    #[tokio::test]
    async fn party_leave_notifies_members() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("party-leave"),
            },
            repo,
        ).await
        .with_broadcast(broadcast.clone());

        establish_party(&app, 100, 200, "Matt", "AdminTamer").await;

        let mut invitee_session = GameSession::new(2);
        invitee_session.character_id = Some(200);
        app.handle_request(&mut invitee_session, GameRequest::PartyLeave).await
            .expect("leave should succeed");

        let inviter_types: Vec<i16> = broadcast
            .packets_for(100)
            .iter()
            .map(|frame| PacketReader::from_frame(frame).expect("frame").packet_type)
            .collect();
        assert!(
            inviter_types.contains(&odmo_protocol::opcode::game::PARTY_LEAVE),
            "remaining member should receive leave packet",
        );
    }

    #[tokio::test]
    async fn party_kick_notifies_target_and_members() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("party-kick"),
            },
            repo,
        ).await
        .with_broadcast(broadcast.clone());

        establish_party(&app, 100, 200, "Matt", "AdminTamer").await;

        let mut leader_session = GameSession::new(1);
        leader_session.character_id = Some(100);
        app.handle_request(
            &mut leader_session,
            GameRequest::PartyKick {
                target_name: "Matt".to_string(),
            },
        ).await
        .expect("kick should succeed");

        let target_types: Vec<i16> = broadcast
            .packets_for(200)
            .iter()
            .map(|frame| PacketReader::from_frame(frame).expect("frame").packet_type)
            .collect();
        assert!(
            target_types.contains(&odmo_protocol::opcode::game::PARTY_KICK),
            "kicked member should receive kick packet",
        );
    }

    #[tokio::test]
    async fn general_chat_reaches_the_speaker_and_nearby_tamers() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("chat-general"),
            },
            repo,
        ).await
        .with_broadcast(broadcast.clone());

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::ChatMessage {
                    message: "hello".to_string(),
                },
            ).await
            .expect("chat should succeed");

        let speaker = PacketReader::from_frame(&responses[0]).expect("frame should decode");
        assert_eq!(
            speaker.packet_type,
            odmo_protocol::opcode::game::CHAT_MESSAGE_RESPONSE
        );
        assert_eq!(&speaker.payload[..2], &[7, 1], "record 7 carrying one line");
        let packed_handler = u32::from_le_bytes(speaker.payload[2..6].try_into().expect("u32 handler"));
        assert_eq!(packed_handler >> 16, 2, "tamer class bit must be packed in HIWORD");

        let visible = broadcast.visible.read().expect("visible poisoned");
        assert_eq!(visible.len(), 1, "one scoped delivery for nearby tamers");
        let (_, _, excluded, frame) = &visible[0];
        assert_eq!(*excluded, 100, "the speaker keeps its own copy");
        assert_eq!(frame, &responses[0], "nearby tamers get the same record");
    }

    #[tokio::test]
    async fn shout_reaches_every_connected_tamer() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200, 300]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("chat-shout"),
            },
            repo,
        ).await
        .with_broadcast(broadcast.clone());

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::ShoutMessage {
                    message: "gather".to_string(),
                },
            ).await
            .expect("shout should succeed");

        let speaker = PacketReader::from_frame(&responses[0]).expect("frame should decode");
        assert_eq!(&speaker.payload[..2], &[11, 1], "record 11 carrying one line");

        for listener in [200, 300] {
            let frames = broadcast.packets_for(listener);
            assert_eq!(frames.len(), 1, "tamer {listener} should hear the shout");
            let decoded = PacketReader::from_frame(&frames[0]).expect("frame should decode");
            assert_eq!(
                decoded.payload, speaker.payload,
                "tamer {listener} should read the same record as the speaker",
            );
        }

        assert!(
            broadcast.packets_for(100).is_empty(),
            "the speaker is served by the returned packet, not the sink",
        );
    }

    #[tokio::test]
    async fn whisper_reports_delivery_by_result_code() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("chat-whisper"),
            },
            repo,
        ).await
        .with_broadcast(broadcast.clone());

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::WhisperMessage {
                    target_name: "Matt".to_string(),
                    message: "over here".to_string(),
                },
            ).await
            .expect("whisper should succeed");

        let speaker = PacketReader::from_frame(&responses[0]).expect("frame should decode");
        assert_eq!(&speaker.payload[..3], &[8, 1, 3], "result 3 means delivered");

        let target_frames = broadcast.packets_for(200);
        assert_eq!(target_frames.len(), 1, "the target receives the whisper");
        let target = PacketReader::from_frame(&target_frames[0]).expect("frame should decode");
        assert_eq!(
            target.payload, speaker.payload,
            "both peers read the same record",
        );

        // An offline tamer and an unknown name must not be reported as delivered.
        let offline_app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("chat-whisper-offline"),
            },
            Arc::new(InMemoryCharacterRepository::demo()),
        ).await
        .with_broadcast(Arc::new(RecordingBroadcast::with_online([100])));

        for (target_name, expected_result) in [("Matt", 0_u8), ("Nobody", 2)] {
            let mut offline_session = GameSession::new(1);
            offline_session.character_id = Some(100);
            let responses = offline_app
                .handle_request(
                    &mut offline_session,
                    GameRequest::WhisperMessage {
                        target_name: target_name.to_string(),
                        message: "still here".to_string(),
                    },
                ).await
                .expect("whisper should succeed");
            let frame = PacketReader::from_frame(&responses[0]).expect("frame should decode");
            assert_eq!(
                &frame.payload[..3],
                &[8, 1, expected_result],
                "{target_name} should report result {expected_result}",
            );
        }
    }

    fn frames_of_type(
        broadcast: &RecordingBroadcast,
        character_id: u64,
        packet_type: i16,
    ) -> Vec<Vec<u8>> {
        broadcast
            .packets_for(character_id)
            .into_iter()
            .filter(|frame| {
                PacketReader::from_frame(frame)
                    .map(|raw| raw.packet_type == packet_type)
                    .unwrap_or(false)
            })
            .collect()
    }

    #[tokio::test]
    async fn party_chat_reaches_the_other_members() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("party-chat"),
            },
            repo,
        ).await
        .with_broadcast(broadcast.clone());

        let mut leader = GameSession::new(1);
        leader.character_id = Some(100);
        app.handle_request(
            &mut leader,
            GameRequest::PartyInvite {
                target_name: "Matt".to_string(),
            },
        ).await
        .expect("invite should reach the online target");

        let mut invitee = GameSession::new(2);
        invitee.character_id = Some(200);
        app.handle_request(
            &mut invitee,
            GameRequest::PartyInviteResponse {
                result_type: PARTY_INVITE_ACCEPTED,
                inviter_name: "AdminTamer".to_string(),
            },
        ).await
        .expect("accept should form the party");

        let responses = app
            .handle_request(
                &mut leader,
                GameRequest::PartyChat {
                    message: "on my way".to_string(),
                },
            ).await
            .expect("party chat should succeed");
        assert!(
            responses.is_empty(),
            "the speaker is not sent its own party line back",
        );

        let delivered = frames_of_type(&broadcast, 200, odmo_protocol::opcode::game::PARTY_CHAT);
        assert_eq!(delivered.len(), 1, "the other member receives the line");
        let frame = PacketReader::from_frame(&delivered[0]).expect("frame should decode");
        assert_eq!(
            frame.payload,
            [
                &[10, 0],
                b"AdminTamer".as_slice(),
                &[9, 0],
                b"on my way".as_slice()
            ]
            .concat(),
            "party chat carries the sender then the line as modern text",
        );
    }

    #[tokio::test]
    async fn guild_chat_reaches_the_online_members() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("guild-chat"),
            },
            repo,
        ).await
        .with_broadcast(broadcast.clone());

        let mut master = GameSession::new(1);
        master.character_id = Some(100);
        app.handle_request(
            &mut master,
            GameRequest::GuildCreate {
                guild_name: "Sentinels".to_string(),
                inven_slot: 0,
                npc_id: 0,
            },
        ).await
        .expect("guild should be created");

        app.handle_request(
            &mut master,
            GameRequest::GuildInvite {
                target_name: "Matt".to_string(),
            },
        ).await
        .expect("invite should be queued");

        let mut recruit = GameSession::new(2);
        recruit.character_id = Some(200);
        app.handle_request(
            &mut recruit,
            GameRequest::GuildInviteAccept {
                certified_code: 0,
                target_name: String::new(),
            },
        ).await
        .expect("accept should join the guild");

        let responses = app
            .handle_request(
                &mut master,
                GameRequest::GuildMessage {
                    message: "rally".to_string(),
                },
            ).await
            .expect("guild chat should succeed");
        assert_eq!(responses.len(), 1, "the speaker gets its own line back");

        let delivered = frames_of_type(&broadcast, 200, odmo_protocol::opcode::game::GUILD_MESSAGE);
        assert_eq!(delivered.len(), 1, "the online member receives the line");
        assert_eq!(
            delivered[0], responses[0],
            "members get the same frame the speaker sees",
        );
    }

    #[tokio::test]
    async fn party_change_master_broadcasts_slot() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("party-master"),
            },
            repo,
        ).await
        .with_broadcast(broadcast.clone());

        establish_party(&app, 100, 200, "Matt", "AdminTamer").await;

        let mut leader_session = GameSession::new(1);
        leader_session.character_id = Some(100);
        app.handle_request(
            &mut leader_session,
            GameRequest::PartyChangeMaster { new_leader_slot: 1 },
        ).await
        .expect("leader change should succeed");

        let invitee_types: Vec<i16> = broadcast
            .packets_for(200)
            .iter()
            .map(|frame| PacketReader::from_frame(frame).expect("frame").packet_type)
            .collect();
        assert!(
            invitee_types.contains(&odmo_protocol::opcode::game::PARTY_CHANGE_MASTER),
            "members should receive leader-changed packet",
        );
    }

    #[tokio::test]
    async fn party_change_loot_broadcasts_rule() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("party-loot"),
            },
            repo,
        ).await
        .with_broadcast(broadcast.clone());

        establish_party(&app, 100, 200, "Matt", "AdminTamer").await;

        let mut leader_session = GameSession::new(1);
        leader_session.character_id = Some(100);
        app.handle_request(
            &mut leader_session,
            GameRequest::PartyChangeLoot {
                loot_type: 2,
                rare_type: 3,
                disp_rare_grade: 4,
            },
        ).await
        .expect("loot change should succeed");

        let invitee_types: Vec<i16> = broadcast
            .packets_for(200)
            .iter()
            .map(|frame| PacketReader::from_frame(frame).expect("frame").packet_type)
            .collect();
        assert!(
            invitee_types.contains(&odmo_protocol::opcode::game::PARTY_CHANGE_LOOT),
            "members should receive loot-change packet",
        );
    }

    #[tokio::test]
    async fn consume_item_broadcasts_party_member_info() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        {
            let mut characters = repo.characters.write().expect("repo poisoned");
            let character = characters.get_mut(&100).expect("leader should exist");
            if character.inventory.items.is_empty() {
                character
                    .inventory
                    .items
                    .resize(1, odmo_types::ItemRecord::default());
            }
            character.inventory.items[0] = odmo_types::ItemRecord {
                item_id: 5101,
                amount: 1,
                ..odmo_types::ItemRecord::default()
            };
            character.inventory.items[0].sync_record();
        }
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("party-info"),
            },
            repo,
        ).await
        .with_broadcast(broadcast.clone());

        establish_party(&app, 100, 200, "Matt", "AdminTamer").await;

        let mut leader_session = GameSession::new(1);
        leader_session.character_id = Some(100);
        app.handle_request(
            &mut leader_session,
            GameRequest::ConsumeItem {
                target_handler: 0,
                slot: 0,
            },
        ).await
        .expect("consume should succeed");

        let info_packet = broadcast
            .packets_for(200)
            .into_iter()
            .find(|frame| {
                PacketReader::from_frame(frame)
                    .map(|raw| raw.packet_type == odmo_protocol::opcode::game::PARTY_MEMBER_INFO)
                    .unwrap_or(false)
            })
            .expect("party member info should be broadcast");
        let raw = PacketReader::from_frame(&info_packet).expect("frame");
        let mut payload = PacketReader::new(raw.payload);
        assert_eq!(payload.read_u8().expect("slot"), 0);
        assert_eq!(payload.read_i32().expect("digimon type"), 31_001);
    }

    #[tokio::test]
    async fn movement_broadcasts_party_member_position() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("party-position"),
            },
            repo,
        ).await
        .with_broadcast(broadcast.clone());

        establish_party(&app, 100, 200, "Matt", "AdminTamer").await;

        let mut leader_session = GameSession::new(1);
        leader_session.character_id = Some(100);
        app.handle_request(
            &mut leader_session,
            GameRequest::TamerMovimentation {
                ticks: 0,
                handler: 32_767,
                x: 4321,
                y: 5432,
                z: 0.0,
            },
        ).await
        .expect("movement should succeed");

        let position_packet = broadcast
            .packets_for(200)
            .into_iter()
            .find(|frame| {
                PacketReader::from_frame(frame)
                    .map(|raw| {
                        raw.packet_type == odmo_protocol::opcode::game::PARTY_MEMBER_POSITION
                    })
                    .unwrap_or(false)
            })
            .expect("party member position should be broadcast");
        let raw = PacketReader::from_frame(&position_packet).expect("frame");
        let mut payload = PacketReader::new(raw.payload);
        assert_eq!(payload.read_u8().expect("slot"), 0);
        assert_eq!(payload.read_i32().expect("x"), 4321);
        assert_eq!(payload.read_i32().expect("y"), 5432);
    }

    #[tokio::test]
    async fn warp_gate_broadcasts_party_member_map_change() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        repo.characters.write().unwrap().get_mut(&100).unwrap().map_id = 10;
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("party-map-change"),
            },
            repo,
        ).await
        .with_broadcast(broadcast.clone());

        establish_party(&app, 100, 200, "Matt", "AdminTamer").await;

        let mut leader_session = GameSession::new(1);
        leader_session.character_id = Some(100);
        app.handle_request(
            &mut leader_session,
            GameRequest::WarpGate { portal_id: 10001 },
        ).await
        .expect("warp should succeed");

        let map_packet = broadcast
            .packets_for(200)
            .into_iter()
            .find(|frame| {
                PacketReader::from_frame(frame)
                    .map(|raw| {
                        raw.packet_type == odmo_protocol::opcode::game::PARTY_MEMBER_MAP_CHANGE
                    })
                    .unwrap_or(false)
            })
            .expect("party member map change should be broadcast");
        let raw = PacketReader::from_frame(&map_packet).expect("frame");
        let mut payload = PacketReader::new(raw.payload);
        assert_eq!(payload.read_u8().expect("slot"), 0);
        assert_eq!(payload.read_i32().expect("map"), 102);
    }

    #[tokio::test]
    async fn disconnect_broadcasts_party_member_disconnected_even_without_map_presence() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("party-disconnected"),
            },
            repo,
        ).await
        .with_broadcast(broadcast.clone());

        establish_party(&app, 100, 200, "Matt", "AdminTamer").await;

        let mut invitee_session = GameSession::new(2);
        invitee_session.character_id = Some(200);
        app.handle_disconnect(&invitee_session).await
            .expect("disconnect should clean party runtime");

        let disconnect_packet = broadcast
            .packets_for(100)
            .into_iter()
            .find(|frame| {
                PacketReader::from_frame(frame)
                    .map(|raw| {
                        raw.packet_type == odmo_protocol::opcode::game::PARTY_MEMBER_DISCONNECTED
                    })
                    .unwrap_or(false)
            })
            .expect("party member disconnected should be broadcast");
        let raw = PacketReader::from_frame(&disconnect_packet).expect("frame");
        let mut payload = PacketReader::new(raw.payload);
        assert_eq!(payload.read_i32().expect("slot"), 1);
    }

    #[tokio::test]
    async fn partner_switch_broadcasts_party_member_digimon_change() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("party-partner-switch"),
            },
            repo,
        ).await
        .with_broadcast(broadcast.clone());

        establish_party(&app, 100, 200, "Matt", "AdminTamer").await;

        let mut leader_session = GameSession::new(1);
        leader_session.character_id = Some(100);
        let responses = app
            .handle_request(&mut leader_session, GameRequest::PartnerSwitch { slot: 1 }).await
            .expect("partner switch should succeed");

        assert!(
            responses.iter().any(|frame| {
                PacketReader::from_frame(frame)
                    .map(|raw| raw.packet_type == odmo_protocol::opcode::game::UPDATE_STATUS)
                    .unwrap_or(false)
            }),
            "partner switch should refresh local status",
        );

        let change_packet = broadcast
            .packets_for(200)
            .into_iter()
            .find(|frame| {
                PacketReader::from_frame(frame)
                    .map(|raw| {
                        raw.packet_type == odmo_protocol::opcode::game::PARTY_MEMBER_DIGIMON_CHANGE
                    })
                    .unwrap_or(false)
            })
            .expect("party digimon change should be broadcast");
        let raw = PacketReader::from_frame(&change_packet).expect("frame");
        let mut payload = PacketReader::new(raw.payload);
        assert_eq!(payload.read_u8().expect("slot"), 0);
        assert_eq!(payload.read_i32().expect("type"), 31_002);

        let buff_packet = broadcast
            .packets_for(200)
            .into_iter()
            .find(|frame| {
                PacketReader::from_frame(frame)
                    .map(|raw| {
                        raw.packet_type == odmo_protocol::opcode::game::PARTY_MEMBER_BUFF_CHANGE
                    })
                    .unwrap_or(false)
            })
            .expect("party buff change should be broadcast");
        let raw = PacketReader::from_frame(&buff_packet).expect("frame");
        let mut payload = PacketReader::new(raw.payload);
        assert_eq!(payload.read_u8().expect("slot"), 0);
        assert_eq!(payload.read_u16().expect("buff count"), 0);
    }

    #[tokio::test]
    async fn partner_switch_invalid_slot_uses_modern_failure_contract() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("partner-switch-fail"),
            },
            repo,
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(&mut session, GameRequest::PartnerSwitch { slot: 9 }).await
            .expect("failure packet should still be returned");

        assert_eq!(responses.len(), 1);
        let raw = PacketReader::from_frame(&responses[0]).expect("frame");
        assert_eq!(
            raw.packet_type,
            odmo_protocol::opcode::game::PARTNER_SWITCH_RESPONSE
        );
        let mut payload = PacketReader::new(raw.payload);
        assert_eq!(payload.read_u32().expect("uid"), 0);
    }

    #[tokio::test]
    async fn partner_evolution_success_with_valid_handler() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("partner-evolution-success"),
            },
            repo,
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::PartnerEvolution {
                    digimon_handler: 21_000,
                    evolution_slot: 4,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 1);
        let raw = PacketReader::from_frame(&responses[0]).expect("frame");
        assert_eq!(
            raw.packet_type,
            odmo_protocol::opcode::game::PARTNER_EVOLUTION
        );
    }

    #[tokio::test]
    async fn partner_evolution_consumes_tamer_ds_without_item_gate() {
        let repo = InMemoryCharacterRepository::demo();
        let before = repo
            .character_by_id(100).await
            .expect("load character")
            .expect("character exists");
        let before_ds = before.current_ds;
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("partner-evolution-consume-resources"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::PartnerEvolution {
                    digimon_handler: 21_000,
                    evolution_slot: 4,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 1);
        let stored = repo
            .character_by_id(100).await
            .expect("load character")
            .expect("character exists");
        assert_eq!(stored.partner_current_type, 31_011);
        assert_eq!(
            stored.current_ds,
            before_ds - repo.evolution_assets[0].lines[1].required_ds
        );
    }

    #[tokio::test]
    async fn partner_evolution_fails_with_wrong_handler() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("partner-evolution-wrong-handler"),
            },
            repo,
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::PartnerEvolution {
                    digimon_handler: 99_999, // wrong handler
                    evolution_slot: 0,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 1);
        let raw = PacketReader::from_frame(&responses[0]).expect("frame");
        assert_eq!(
            raw.packet_type,
            odmo_protocol::opcode::game::EVOLUTION_FAILURE
        );
    }

    #[tokio::test]
    async fn partner_evolution_fails_without_enough_ds() {
        let repo = InMemoryCharacterRepository::demo();
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .expect("character")
            .current_ds = 10;
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("partner-evolution-not-enough-ds"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::PartnerEvolution {
                    digimon_handler: 21_000,
                    evolution_slot: 4,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 1);
        let raw = PacketReader::from_frame(&responses[0]).expect("frame");
        assert_eq!(
            raw.packet_type,
            odmo_protocol::opcode::game::EVOLUTION_FAILURE
        );
        let stored = repo
            .character_by_id(100).await
            .expect("load character")
            .expect("character exists");
        assert_eq!(stored.partner_current_type, DEFAULT_PARTNER_MODEL_ID);
        assert_eq!(stored.current_ds, 10);
    }

    #[tokio::test]
    async fn partner_evolution_fails_when_required_slot_is_closed() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.evolution_assets[0].lines[1].unlock_item_section = 6100;
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .expect("character")
            .partner_slots[0]
            .evolutions[1]
            .unlocked = 0;
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("partner-evolution-slot-closed"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::PartnerEvolution {
                    digimon_handler: 21_000,
                    evolution_slot: 4,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 1);
        let raw = PacketReader::from_frame(&responses[0]).expect("frame");
        assert_eq!(
            raw.packet_type,
            odmo_protocol::opcode::game::EVOLUTION_FAILURE
        );
        let stored = repo
            .character_by_id(100).await
            .expect("load character")
            .expect("character exists");
        assert_eq!(stored.partner_current_type, DEFAULT_PARTNER_MODEL_ID);
    }

    #[tokio::test]
    async fn partner_evolution_fails_without_completed_open_quest() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.evolution_assets[0].lines[1].unlock_quest_id = 321;
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("partner-evolution-open-quest"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::PartnerEvolution {
                    digimon_handler: 21_000,
                    evolution_slot: 4,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 1);
        let raw = PacketReader::from_frame(&responses[0]).expect("frame");
        assert_eq!(
            raw.packet_type,
            odmo_protocol::opcode::game::EVOLUTION_FAILURE
        );
        let stored = repo
            .character_by_id(100).await
            .expect("load character")
            .expect("character exists");
        assert_eq!(stored.partner_current_type, DEFAULT_PARTNER_MODEL_ID);
    }

    #[tokio::test]
    async fn partner_evolution_fails_when_unlock_level_is_not_met() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.evolution_assets[0].lines[1].unlock_level = 99;
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("partner-evolution-open-level"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::PartnerEvolution {
                    digimon_handler: 21_000,
                    evolution_slot: 4,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 1);
        let raw = PacketReader::from_frame(&responses[0]).expect("frame");
        assert_eq!(
            raw.packet_type,
            odmo_protocol::opcode::game::EVOLUTION_FAILURE
        );
        let stored = repo
            .character_by_id(100).await
            .expect("load character")
            .expect("character exists");
        assert_eq!(stored.partner_current_type, DEFAULT_PARTNER_MODEL_ID);
    }

    #[tokio::test]
    async fn partner_evolution_allows_activation_without_required_intimacy() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.evolution_assets[0].lines[1].required_intimacy = 150;
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .expect("character")
            .partner_fs = 100;
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("partner-evolution-intimacy"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::PartnerEvolution {
                    digimon_handler: 21_000,
                    evolution_slot: 4,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 1);
        let raw = PacketReader::from_frame(&responses[0]).expect("frame");
        assert_eq!(
            raw.packet_type,
            odmo_protocol::opcode::game::PARTNER_EVOLUTION
        );
        let stored = repo
            .character_by_id(100).await
            .expect("load character")
            .expect("character exists");
        assert_eq!(stored.partner_current_type, 31_011);
    }

    #[tokio::test]
    async fn partner_evolution_fails_when_jogress_partner_is_lower_level() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.evolution_assets = vec![EvolutionAsset {
            base_type: DEFAULT_PARTNER_MODEL_ID,
            lines: vec![
                EvolutionLineAsset {
                    type_id: DEFAULT_PARTNER_MODEL_ID,
                    enabled: 1,
                    stages: vec![EvolutionStageAsset {
                        target_type: 41_000,
                        value: 4 | (1 << 16),
                    }],
                    ..EvolutionLineAsset::default()
                },
                EvolutionLineAsset {
                    type_id: 41_000,
                    enabled: 1,
                    required_ds: 2,
                    evolution_tree: 2,
                    jogress_need_digimon_types: vec![32_001],
                    ..EvolutionLineAsset::default()
                },
            ],
        }];
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .map(|character| {
                character.partner_level = 20;
                character.partner_slots = vec![
                    odmo_types::PartnerSlotSnapshot {
                        slot: 1,
                        digimon_type: DEFAULT_PARTNER_MODEL_ID,
                        model: DEFAULT_PARTNER_MODEL_ID,
                        level: 20,
                        evolutions: vec![
                            odmo_types::PartnerEvolutionSnapshot {
                                evolution_type: DEFAULT_PARTNER_MODEL_ID,
                                unlocked: 1,
                                ..odmo_types::PartnerEvolutionSnapshot::default()
                            },
                            odmo_types::PartnerEvolutionSnapshot {
                                evolution_type: 41_000,
                                unlocked: 1,
                                ..odmo_types::PartnerEvolutionSnapshot::default()
                            },
                        ],
                        ..odmo_types::PartnerSlotSnapshot::default()
                    },
                    odmo_types::PartnerSlotSnapshot {
                        slot: 2,
                        digimon_type: 32_001,
                        model: 32_001,
                        level: 15,
                        evolutions: vec![odmo_types::PartnerEvolutionSnapshot {
                            evolution_type: 41_000,
                            unlocked: 1,
                            ..odmo_types::PartnerEvolutionSnapshot::default()
                        }],
                        ..odmo_types::PartnerSlotSnapshot::default()
                    },
                ];
            })
            .expect("character");
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("partner-evolution-jogress-level"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::PartnerEvolution {
                    digimon_handler: 21_000,
                    evolution_slot: 4,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 1);
        let raw = PacketReader::from_frame(&responses[0]).expect("frame");
        assert_eq!(
            raw.packet_type,
            odmo_protocol::opcode::game::EVOLUTION_FAILURE
        );
        let stored = repo
            .character_by_id(100).await
            .expect("load character")
            .expect("character exists");
        assert_eq!(stored.partner_current_type, DEFAULT_PARTNER_MODEL_ID);
    }

    #[tokio::test]
    async fn partner_evolution_fails_without_required_jogress_chipset() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.evolution_assets = vec![EvolutionAsset {
            base_type: DEFAULT_PARTNER_MODEL_ID,
            lines: vec![
                EvolutionLineAsset {
                    type_id: DEFAULT_PARTNER_MODEL_ID,
                    enabled: 1,
                    stages: vec![EvolutionStageAsset {
                        target_type: 41_000,
                        value: 4 | (1 << 16),
                    }],
                    ..EvolutionLineAsset::default()
                },
                EvolutionLineAsset {
                    type_id: 41_000,
                    enabled: 1,
                    required_ds: 2,
                    evolution_tree: 2,
                    jogress_chipset_type: 52,
                    jogress_consumable_chipset_type: 5_202,
                    jogress_period_chipset_type: 5_201,
                    jogress_chipset_amount: 1,
                    jogress_need_digimon_types: vec![32_001],
                    ..EvolutionLineAsset::default()
                },
            ],
        }];
        repo.item_assets.push(ItemAsset {
            item_id: 90_001,
            name: "Jogress Consumable Chipset".to_string(),
            item_type: 52,
            section: 5_202,
            combined_section: 5_202,
            overlap: 99,
            ..Default::default()
        });
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .map(|character| {
                character.partner_level = 20;
                character.partner_slots = vec![
                    odmo_types::PartnerSlotSnapshot {
                        slot: 1,
                        digimon_type: DEFAULT_PARTNER_MODEL_ID,
                        model: DEFAULT_PARTNER_MODEL_ID,
                        level: 20,
                        evolutions: vec![
                            odmo_types::PartnerEvolutionSnapshot {
                                evolution_type: DEFAULT_PARTNER_MODEL_ID,
                                unlocked: 1,
                                ..odmo_types::PartnerEvolutionSnapshot::default()
                            },
                            odmo_types::PartnerEvolutionSnapshot {
                                evolution_type: 41_000,
                                unlocked: 1,
                                ..odmo_types::PartnerEvolutionSnapshot::default()
                            },
                        ],
                        ..odmo_types::PartnerSlotSnapshot::default()
                    },
                    odmo_types::PartnerSlotSnapshot {
                        slot: 2,
                        digimon_type: 32_001,
                        model: 32_001,
                        level: 20,
                        evolutions: vec![odmo_types::PartnerEvolutionSnapshot {
                            evolution_type: 41_000,
                            unlocked: 1,
                            ..odmo_types::PartnerEvolutionSnapshot::default()
                        }],
                        ..odmo_types::PartnerSlotSnapshot::default()
                    },
                ];
            })
            .expect("character");
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("partner-evolution-jogress-chipset-missing"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::PartnerEvolution {
                    digimon_handler: 21_000,
                    evolution_slot: 4,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 1);
        let raw = PacketReader::from_frame(&responses[0]).expect("frame");
        assert_eq!(
            raw.packet_type,
            odmo_protocol::opcode::game::EVOLUTION_FAILURE
        );
    }

    #[tokio::test]
    async fn partner_evolution_consumes_consumable_jogress_chipset() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.evolution_assets = vec![EvolutionAsset {
            base_type: DEFAULT_PARTNER_MODEL_ID,
            lines: vec![
                EvolutionLineAsset {
                    type_id: DEFAULT_PARTNER_MODEL_ID,
                    enabled: 1,
                    stages: vec![EvolutionStageAsset {
                        target_type: 41_000,
                        value: 4 | (1 << 16),
                    }],
                    ..EvolutionLineAsset::default()
                },
                EvolutionLineAsset {
                    type_id: 41_000,
                    enabled: 1,
                    required_ds: 2,
                    evolution_tree: 2,
                    jogress_chipset_type: 52,
                    jogress_consumable_chipset_type: 5_202,
                    jogress_period_chipset_type: 5_201,
                    jogress_chipset_amount: 2,
                    jogress_need_digimon_types: vec![32_001],
                    ..EvolutionLineAsset::default()
                },
            ],
        }];
        repo.item_assets.push(ItemAsset {
            item_id: 90_001,
            name: "Jogress Consumable Chipset".to_string(),
            item_type: 52,
            section: 5_202,
            combined_section: 5_202,
            overlap: 99,
            ..Default::default()
        });
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .map(|character| {
                character.partner_level = 20;
                character.partner_slots = vec![
                    odmo_types::PartnerSlotSnapshot {
                        slot: 1,
                        digimon_type: DEFAULT_PARTNER_MODEL_ID,
                        model: DEFAULT_PARTNER_MODEL_ID,
                        level: 20,
                        evolutions: vec![
                            odmo_types::PartnerEvolutionSnapshot {
                                evolution_type: DEFAULT_PARTNER_MODEL_ID,
                                unlocked: 1,
                                ..odmo_types::PartnerEvolutionSnapshot::default()
                            },
                            odmo_types::PartnerEvolutionSnapshot {
                                evolution_type: 41_000,
                                unlocked: 1,
                                ..odmo_types::PartnerEvolutionSnapshot::default()
                            },
                        ],
                        ..odmo_types::PartnerSlotSnapshot::default()
                    },
                    odmo_types::PartnerSlotSnapshot {
                        slot: 2,
                        digimon_type: 32_001,
                        model: 32_001,
                        level: 20,
                        evolutions: vec![odmo_types::PartnerEvolutionSnapshot {
                            evolution_type: 41_000,
                            unlocked: 1,
                            ..odmo_types::PartnerEvolutionSnapshot::default()
                        }],
                        ..odmo_types::PartnerSlotSnapshot::default()
                    },
                ];
                character.digivice.chipsets[0] = odmo_types::DigiviceItemSnapshot {
                    item_id: 90_001,
                    amount: 3,
                    record: vec![0; 60],
                };
                character.digivice.chipsets[0].sync_record();
            })
            .expect("character");
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("partner-evolution-jogress-chipset-consume"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::PartnerEvolution {
                    digimon_handler: 21_000,
                    evolution_slot: 4,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 1);
        let stored = repo
            .character_by_id(100).await
            .expect("load character")
            .expect("character exists");
        assert_eq!(stored.partner_current_type, 41_000);
        assert_eq!(stored.digivice.chipsets[0].amount, 1);
    }

    #[tokio::test]
    async fn move_item_chipset_to_inventory_updates_persisted_digivice() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.item_assets.push(ItemAsset {
            item_id: 40_100,
            item_type: 53,
            digivice_chipset_slots: 2,
            digivice_skill_slots: 0,
            ..Default::default()
        });
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .map(|character| {
                character.inventory.items[0] = ItemRecord::default();
                character.digivice.equipped_item = odmo_types::DigiviceItemSnapshot {
                    item_id: 40_100,
                    amount: 1,
                    ..odmo_types::DigiviceItemSnapshot::default()
                };
                character.digivice.equipped_item.sync_record();
                character.digivice.chipsets[0] = odmo_types::DigiviceItemSnapshot {
                    item_id: 52_202,
                    amount: 2,
                    ..odmo_types::DigiviceItemSnapshot::default()
                };
                character.digivice.chipsets[0].sync_record();
            })
            .expect("character");
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("move-item-chipset-to-inventory"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::MoveItem {
                    origin_slot: 4_000,
                    destination_slot: 0,
                },
            ).await
            .expect("move should succeed");

        assert!(!responses.is_empty(), "move should emit responses");
        let stored = repo
            .character_by_id(100).await
            .expect("load character")
            .expect("character exists");
        assert_eq!(stored.digivice.chipsets[0].item_id, 0);
        assert_eq!(stored.inventory.items[0].item_id, 52_202);
        assert_eq!(stored.inventory.items[0].amount, 2);
    }

    #[tokio::test]
    async fn move_item_inventory_to_digivice_swaps_equipped_item() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.item_assets.push(ItemAsset {
            item_id: 40_001,
            item_type: 53,
            digivice_chipset_slots: 2,
            digivice_skill_slots: 2,
            ..Default::default()
        });
        repo.item_assets.push(ItemAsset {
            item_id: 40_002,
            item_type: 53,
            digivice_chipset_slots: 2,
            digivice_skill_slots: 2,
            ..Default::default()
        });
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .map(|character| {
                character.inventory.items[0] = ItemRecord::new(40_001, 1);
                character.digivice.equipped_item = odmo_types::DigiviceItemSnapshot {
                    item_id: 40_002,
                    amount: 1,
                    ..odmo_types::DigiviceItemSnapshot::default()
                };
                character.digivice.equipped_item.sync_record();
            })
            .expect("character");
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("move-item-inventory-to-digivice"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::MoveItem {
                    origin_slot: 0,
                    destination_slot: 5_000,
                },
            ).await
            .expect("move should succeed");

        assert!(!responses.is_empty(), "move should emit responses");
        let stored = repo
            .character_by_id(100).await
            .expect("load character")
            .expect("character exists");
        assert_eq!(stored.digivice.equipped_item.item_id, 40_001);
        assert_eq!(stored.inventory.items[0].item_id, 40_002);
    }

    #[tokio::test]
    async fn move_item_inventory_to_digivice_fails_when_overflow_slots_remain() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.item_assets.push(ItemAsset {
            item_id: 40_010,
            item_type: 53,
            digivice_chipset_slots: 1,
            digivice_skill_slots: 0,
            ..Default::default()
        });
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .map(|character| {
                character.inventory.items[0] = ItemRecord::new(40_010, 1);
                character.digivice.chipsets[1] = odmo_types::DigiviceItemSnapshot {
                    item_id: 52_999,
                    amount: 1,
                    ..odmo_types::DigiviceItemSnapshot::default()
                };
                character.digivice.chipsets[1].sync_record();
            })
            .expect("character");
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("move-item-digivice-overflow-fail"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::MoveItem {
                    origin_slot: 0,
                    destination_slot: 5_000,
                },
            ).await
            .expect("move should return failure");

        assert_eq!(responses.len(), 1);
        let raw = PacketReader::from_frame(&responses[0]).expect("frame");
        assert_eq!(
            raw.packet_type,
            odmo_protocol::opcode::game::MOVE_ITEM_FAILURE
        );
        let stored = repo
            .character_by_id(100).await
            .expect("load character")
            .expect("character exists");
        assert_eq!(stored.digivice.equipped_item.item_id, 0);
        assert_eq!(stored.inventory.items[0].item_id, 40_010);
    }

    #[tokio::test]
    async fn move_item_inventory_to_chipset_requires_chipset_item_type() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.item_assets.push(ItemAsset {
            item_id: 40_100,
            item_type: 53,
            digivice_chipset_slots: 2,
            digivice_skill_slots: 0,
            ..Default::default()
        });
        repo.item_assets.push(ItemAsset {
            item_id: 77_777,
            item_type: 10,
            ..Default::default()
        });
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .map(|character| {
                character.inventory.items[0] = ItemRecord::new(77_777, 1);
                character.digivice.equipped_item = odmo_types::DigiviceItemSnapshot {
                    item_id: 40_100,
                    amount: 1,
                    ..odmo_types::DigiviceItemSnapshot::default()
                };
                character.digivice.equipped_item.sync_record();
            })
            .expect("character");
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("move-item-chipset-invalid-type"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::MoveItem {
                    origin_slot: 0,
                    destination_slot: 4_000,
                },
            ).await
            .expect("move should return failure");

        assert_eq!(responses.len(), 1);
        let raw = PacketReader::from_frame(&responses[0]).expect("frame");
        assert_eq!(
            raw.packet_type,
            odmo_protocol::opcode::game::MOVE_ITEM_FAILURE
        );
    }

    #[tokio::test]
    async fn move_item_inventory_to_chipset_rejects_closed_slot() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.item_assets.push(ItemAsset {
            item_id: 40_101,
            item_type: 53,
            digivice_chipset_slots: 1,
            digivice_skill_slots: 0,
            ..Default::default()
        });
        repo.item_assets.push(ItemAsset {
            item_id: 90_101,
            item_type: 52,
            ..Default::default()
        });
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .map(|character| {
                character.inventory.items[0] = ItemRecord::new(90_101, 1);
                character.digivice.equipped_item = odmo_types::DigiviceItemSnapshot {
                    item_id: 40_101,
                    amount: 1,
                    ..odmo_types::DigiviceItemSnapshot::default()
                };
                character.digivice.equipped_item.sync_record();
            })
            .expect("character");
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("move-item-chipset-closed-slot"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::MoveItem {
                    origin_slot: 0,
                    destination_slot: 4_001,
                },
            ).await
            .expect("move should return failure");

        assert_eq!(responses.len(), 1);
        let raw = PacketReader::from_frame(&responses[0]).expect("frame");
        assert_eq!(
            raw.packet_type,
            odmo_protocol::opcode::game::MOVE_ITEM_FAILURE
        );
    }

    #[tokio::test]
    async fn evolution_unlock_modern_branch_consumes_section_and_persists_unlock() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.evolution_assets[0].lines[1].unlock_item_section = 6100;
        repo.evolution_assets[0].lines[1].unlock_item_section_amount = 1;
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .expect("character")
            .partner_slots[0]
            .evolutions[1]
            .unlocked = 0;
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("evolution-unlock-modern"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::EvolutionUnlock {
                    evo_slot: 1,
                    items: vec![EvolutionUnlockItem {
                        item_id: TEST_SUMMON_TICKET_ITEM_ID as u32,
                        item_count: 1,
                    }],
                    selected_inven_idx: -1,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 2);
        let unlock_raw = PacketReader::from_frame(&responses[0]).expect("unlock frame");
        assert_eq!(
            unlock_raw.packet_type,
            odmo_protocol::opcode::game::EVOLUTION_UNLOCK
        );

        let stored = repo
            .character_by_id(100).await
            .expect("load character")
            .expect("character exists");
        assert_eq!(stored.inventory.items[0].amount, 2);
        assert_eq!(stored.partner_slots[0].evolutions[1].unlocked & 0x01, 0x01);
    }

    #[tokio::test]
    async fn evolution_unlock_requires_completed_open_quest() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.evolution_assets[0].lines[1].unlock_item_section = 6100;
        repo.evolution_assets[0].lines[1].unlock_item_section_amount = 1;
        repo.evolution_assets[0].lines[1].unlock_quest_id = 321;
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .expect("character")
            .partner_slots[0]
            .evolutions[1]
            .unlocked = 0;
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("evolution-unlock-open-quest"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::EvolutionUnlock {
                    evo_slot: 1,
                    items: vec![EvolutionUnlockItem {
                        item_id: TEST_SUMMON_TICKET_ITEM_ID as u32,
                        item_count: 1,
                    }],
                    selected_inven_idx: -1,
                },
            ).await
            .expect("request should complete");

        assert!(responses.is_empty());

        let stored = repo
            .character_by_id(100).await
            .expect("load character")
            .expect("character exists");
        assert_eq!(stored.inventory.items[0].amount, 3);
        assert_eq!(stored.partner_slots[0].evolutions[1].unlocked & 0x01, 0);
    }

    #[tokio::test]
    async fn evolution_unlock_rejects_when_jogress_quest_is_in_progress() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.evolution_assets[0].lines[1].unlock_item_section = 6100;
        repo.evolution_assets[0].lines[1].unlock_item_section_amount = 1;
        repo.evolution_assets[0].lines[1].jogress_quest_check = 777;
        if let Some(character) = repo
            .characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
        {
            character.partner_slots[0].evolutions[1].unlocked = 0;
            character
                .quest_progress
                .in_progress
                .push(odmo_types::InProgressQuest {
                    quest_id: 777,
                    goals: [0; 5],
                });
        }
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("evolution-unlock-jogress-quest"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::EvolutionUnlock {
                    evo_slot: 1,
                    items: vec![EvolutionUnlockItem {
                        item_id: TEST_SUMMON_TICKET_ITEM_ID as u32,
                        item_count: 1,
                    }],
                    selected_inven_idx: -1,
                },
            ).await
            .expect("request should complete");

        assert!(responses.is_empty());

        let stored = repo
            .character_by_id(100).await
            .expect("load character")
            .expect("character exists");
        assert_eq!(stored.inventory.items[0].amount, 3);
        assert_eq!(stored.partner_slots[0].evolutions[1].unlocked & 0x01, 0);
    }

    #[tokio::test]
    async fn evolution_unlock_does_not_gate_on_unlock_level() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.evolution_assets[0].lines[1].unlock_item_section = 6100;
        repo.evolution_assets[0].lines[1].unlock_item_section_amount = 1;
        repo.evolution_assets[0].lines[1].unlock_level = u8::MAX;
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .expect("character")
            .partner_slots[0]
            .evolutions[1]
            .unlocked = 0;
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("evolution-unlock-level-ignored"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::EvolutionUnlock {
                    evo_slot: 1,
                    items: vec![EvolutionUnlockItem {
                        item_id: TEST_SUMMON_TICKET_ITEM_ID as u32,
                        item_count: 1,
                    }],
                    selected_inven_idx: -1,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 2);
        let unlock_raw = PacketReader::from_frame(&responses[0]).expect("unlock frame");
        assert_eq!(
            unlock_raw.packet_type,
            odmo_protocol::opcode::game::EVOLUTION_UNLOCK
        );

        let stored = repo
            .character_by_id(100).await
            .expect("load character")
            .expect("character exists");
        assert_eq!(stored.inventory.items[0].amount, 2);
        assert_eq!(stored.partner_slots[0].evolutions[1].unlocked & 0x01, 0x01);
    }

    #[tokio::test]
    async fn evolution_unlock_capsule_branch_keeps_legacy_result_packet() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("evolution-unlock-capsule"),
            },
            repo,
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::EvolutionUnlock {
                    evo_slot: 1,
                    items: Vec::new(),
                    selected_inven_idx: 0,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 1);
        let raw = PacketReader::from_frame(&responses[0]).expect("frame");
        assert_eq!(
            raw.packet_type,
            odmo_protocol::opcode::game::CAPSULE_EVOLUTION_SLOT_RESULT
        );
    }

    #[tokio::test]
    async fn open_ride_mode_consumes_section_and_sets_ride_bit() {
        let repo = InMemoryCharacterRepository::demo();
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .expect("character")
            .partner_slots[0]
            .evolutions[1]
            .unlocked = 0;
        let repo = Arc::new(repo);

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("open-ride-mode"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::OpenRideMode {
                    evo_unit_idx: 1,
                    item_type: 6220,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 2);
        let unlock_raw = PacketReader::from_frame(&responses[0]).expect("ride unlock frame");
        assert_eq!(
            unlock_raw.packet_type,
            odmo_protocol::opcode::game::EVOLUTION_UNLOCK
        );

        let stored = repo
            .character_by_id(100).await
            .expect("load character")
            .expect("character exists");
        assert_eq!(stored.inventory.items[1].amount, 1);
        assert_eq!(stored.partner_slots[0].evolutions[1].unlocked & 0x08, 0x08);
    }

    #[tokio::test]
    async fn digi_summon_sync_returns_catalog() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("digi-summon-sync"),
            },
            repo,
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(&mut session, GameRequest::DigiSummonSyncRequest).await
            .expect("request should complete");

        assert_eq!(responses.len(), 1);
        let raw = PacketReader::from_frame(&responses[0]).expect("frame");
        assert_eq!(
            raw.packet_type,
            odmo_protocol::opcode::game::DIGI_SUMMON_SYNC_RESPONSE
        );
        let mut reader = odmo_protocol::PacketReader::new(raw.payload);
        assert_eq!(reader.read_u8().expect("result"), DIGI_SUMMON_SUCCESS);
        assert_eq!(reader.read_u16().expect("count"), 1);
        assert_eq!(reader.read_i32().expect("product id"), 9001);
    }

    #[tokio::test]
    async fn digi_summon_purchase_consumes_ticket_and_grants_reward() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("digi-summon-purchase"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::DigiSummonPurchase {
                    product_id: 9001,
                    ticket_slot: 0,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 2);
        let inventory_raw = PacketReader::from_frame(&responses[0]).expect("inventory frame");
        assert_eq!(
            inventory_raw.packet_type,
            odmo_protocol::opcode::game::LOAD_INVENTORY
        );

        let purchase_raw = PacketReader::from_frame(&responses[1]).expect("purchase frame");
        assert_eq!(
            purchase_raw.packet_type,
            odmo_protocol::opcode::game::DIGI_SUMMON_PURCHASE_RESPONSE
        );
        let mut reader = odmo_protocol::PacketReader::new(purchase_raw.payload);
        assert_eq!(reader.read_u8().expect("result"), DIGI_SUMMON_SUCCESS);
        assert_eq!(reader.read_i32().expect("product id"), 9001);
        assert_eq!(reader.read_u16().expect("reward count"), 1);
        assert_eq!(reader.read_i32().expect("reward item"), 5101);

        let stored = repo
            .character_by_id(100).await
            .expect("lookup")
            .expect("character should exist");
        assert_eq!(
            stored.inventory.items[0].item_id,
            TEST_SUMMON_TICKET_ITEM_ID
        );
        assert_eq!(stored.inventory.items[0].amount, 2);
        assert!(
            stored
                .inventory
                .items
                .iter()
                .any(|item| item.item_id == 5101 && item.amount >= 1),
            "reward item should be present in inventory"
        );
    }

    #[tokio::test]
    async fn digi_summon_purchase_rolls_back_when_inventory_is_full() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.digi_summon_products = vec![odmo_types::DigiSummonProduct {
            product_id: 9002,
            string_id: 10002,
            draw_count: 1,
            rank: 1,
            remaining_daily_limit: 0,
            icon: String::new(),
            name: "FullInventoryBox".to_string(),
            description: String::new(),
            tickets: vec![odmo_types::DigiSummonTicket {
                item_id: TEST_SUMMON_TICKET_ITEM_ID,
                cost: 1,
            }],
            rewards: vec![odmo_types::DigiSummonReward {
                item_list_id: 3,
                item_id: 99999,
                grade: 1,
                amount: 1,
                weight: 1,
                group: 0,
                group_code: 0,
            }],
        }];
        {
            let mut characters = repo.characters.write().expect("repo poisoned");
            let character = characters.get_mut(&100).expect("demo character");
            character.inventory.size = 1;
            character.inventory.items =
                vec![odmo_types::ItemRecord::new(TEST_SUMMON_TICKET_ITEM_ID, 2)];
        }
        let repo = Arc::new(repo);
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("digi-summon-full"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::DigiSummonPurchase {
                    product_id: 9002,
                    ticket_slot: 0,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 1);
        let purchase_raw = PacketReader::from_frame(&responses[0]).expect("purchase frame");
        let mut reader = odmo_protocol::PacketReader::new(purchase_raw.payload);
        assert_eq!(
            reader.read_u8().expect("result"),
            DIGI_SUMMON_INVENTORY_FULL
        );

        let stored = repo
            .character_by_id(100).await
            .expect("lookup")
            .expect("character should exist");
        assert_eq!(
            stored.inventory.items[0].item_id,
            TEST_SUMMON_TICKET_ITEM_ID
        );
        assert_eq!(stored.inventory.items[0].amount, 2);
        assert!(
            stored
                .inventory
                .items
                .iter()
                .all(|item| item.item_id != 99999),
            "reward should not remain after rollback"
        );
    }

    #[tokio::test]
    async fn spirit_to_digimon_consumes_materials_and_adds_partner_slot() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        {
            let mut characters = repo.characters.write().expect("repo poisoned");
            let character = characters.get_mut(&100).expect("demo character");
            character.inventory.bits = 1_000;
            character.inventory_bits = 1_000;
        }
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("digital-fusion-item-to-digimon"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.account_id = Some(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::SpiritToDigimon {
                    model_id: 31_004,
                    name: "Vmon".to_string(),
                    npc_id: 91001,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 2);
        let result_raw = PacketReader::from_frame(&responses[0]).expect("result frame");
        assert_eq!(
            result_raw.packet_type,
            odmo_protocol::opcode::game::SPIRIT_TO_DIGIMON
        );

        let stored = repo
            .character_by_id(100).await
            .expect("lookup")
            .expect("character should exist");
        assert_eq!(stored.inventory_bits, 500);
        assert!(
            stored
                .inventory
                .items
                .iter()
                .any(|item| item.item_id == TEST_SUMMON_TICKET_ITEM_ID && item.amount == 2),
            "main material should be consumed once"
        );
        assert!(
            stored
                .inventory
                .items
                .iter()
                .any(|item| item.item_id == TEST_RIDE_UNLOCK_ITEM_ID && item.amount == 1),
            "sub material should be consumed once"
        );
        assert!(
            stored
                .partner_slots
                .iter()
                .any(|partner| partner.slot == 3 && partner.digimon_type == 31_004),
            "new partner slot should be appended"
        );
    }

    #[tokio::test]
    async fn digimon_to_spirit_consumes_sub_material_and_removes_partner() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        {
            let mut characters = repo.characters.write().expect("repo poisoned");
            let character = characters.get_mut(&100).expect("demo character");
            character.inventory.bits = 1_000;
            character.inventory_bits = 1_000;
        }
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("digital-fusion-digimon-to-item"),
            },
            repo.clone(),
        ).await;

        let mut session = GameSession::new(1);
        session.account_id = Some(1);
        session.character_id = Some(100);
        let responses = app
            .handle_request(
                &mut session,
                GameRequest::DigimonToSpirit {
                    slot: 2,
                    validation: TEST_SECONDARY_PASSWORD.to_string(),
                    npc_id: 91001,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 2);
        let result_raw = PacketReader::from_frame(&responses[0]).expect("result frame");
        assert_eq!(
            result_raw.packet_type,
            odmo_protocol::opcode::game::DIGIMON_TO_SPIRIT
        );

        let stored = repo
            .character_by_id(100).await
            .expect("lookup")
            .expect("character should exist");
        assert_eq!(stored.inventory_bits, 750);
        assert!(
            stored
                .inventory
                .items
                .iter()
                .any(|item| item.item_id == 81003 && item.amount >= 1),
            "crafted item should be added"
        );
        assert!(
            stored.partner_slots.iter().all(|partner| partner.slot != 2),
            "crafted partner should be removed from roster"
        );
    }

    async fn build_combat_app() -> (
        GameApplication,
        Arc<InMemoryCharacterRepository>,
        Arc<RecordingBroadcast>,
    ) {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("combat"),
            },
            repo.clone(),
        ).await
        .with_broadcast(broadcast.clone() as Arc<dyn crate::BroadcastSink>);
        (app, repo, broadcast)
    }

    fn seed_session_with_mob(handler: u32, current_hp: i32, max_hp: i32) -> GameSession {
        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        session.viewed_mobs.insert(
            u64::from(handler),
            MobSummary {
                handler,
                id: u64::from(handler),
                map_id: DEFAULT_START_MAP_ID,
                channel: 0,
                current_hp,
                max_hp,
                level: 30,
                ..MobSummary::default()
            },
        );
        session
    }

    #[tokio::test]
    async fn partner_attack_emits_hit_packet_when_target_survives() {
        let (app, _repo, _broadcast) = build_combat_app().await;
        let mut session = seed_session_with_mob(50_000, 100_000, 100_000);

        let responses = app
            .handle_request(
                &mut session,
                GameRequest::PartnerAttack {
                    attacker_handler: 21_000,
                    target_handler: 50_000,
                },
            ).await
            .expect("request should complete");

        let types: Vec<i16> = responses
            .iter()
            .map(|frame| PacketReader::from_frame(frame).expect("frame").packet_type)
            .collect();
        assert_eq!(
            types,
            vec![
                odmo_protocol::opcode::game::GAME_BATTLE_ON,
                odmo_protocol::opcode::game::PARTNER_ATTACK_RESPONSE,
            ]
        );
    }

    #[tokio::test]
    async fn partner_attack_emits_kill_exp_level_up_and_drops_when_lethal() {
        let (app, repo, _broadcast) = build_combat_app().await;
        // Set HP very low so the deterministic damage formula one-shots.
        let mut session = seed_session_with_mob(50_001, 1, 1_000);

        let responses = app
            .handle_request(
                &mut session,
                GameRequest::PartnerAttack {
                    attacker_handler: 21_000,
                    target_handler: 50_001,
                },
            ).await
            .expect("request should complete");

        let frames: Vec<_> = responses
            .iter()
            .map(|frame| PacketReader::from_frame(frame).expect("frame"))
            .collect();
        let types: Vec<i16> = frames.iter().map(|f| f.packet_type).collect();
        assert!(types.contains(&odmo_protocol::opcode::game::KILL_ON_HIT));
        assert!(types.contains(&odmo_protocol::opcode::game::GAME_BATTLE_OFF));
        assert!(types.contains(&odmo_protocol::opcode::game::GAME_GET_EXP));
        assert!(types.contains(&odmo_protocol::opcode::game::GAME_LEVEL_UP));
        assert_eq!(
            types
                .iter()
                .filter(|&&op| op == odmo_protocol::opcode::game::LOAD_UNLOAD_ENTITY)
                .count(),
            2
        );
        let exp_frame = frames
            .iter()
            .find(|f| f.packet_type == odmo_protocol::opcode::game::GAME_GET_EXP)
            .expect("exp frame");
        assert_eq!(exp_frame.payload.len(), 56);
        let updated = repo
            .character_by_id(100).await
            .expect("repo")
            .expect("character");
        assert!(updated.level > 1);
        assert!(updated.partner_level > 1);
    }

    #[tokio::test]
    async fn partner_attack_misses_when_target_unknown() {
        let (app, _repo, _broadcast) = build_combat_app().await;
        let mut session = GameSession::new(1);
        session.character_id = Some(100);

        let responses = app
            .handle_request(
                &mut session,
                GameRequest::PartnerAttack {
                    attacker_handler: 21_000,
                    target_handler: 99_999,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 1);
        let raw = PacketReader::from_frame(&responses[0]).expect("frame");
        assert_eq!(raw.packet_type, odmo_protocol::opcode::game::ATTACK_MISS);
    }

    #[tokio::test]
    async fn partner_skill_emits_apply_around_without_retired_s2c_cast() {
        let (app, _repo, _broadcast) = build_combat_app().await;
        let mut session = seed_session_with_mob(50_002, 100_000, 100_000);

        let responses = app
            .handle_request(
                &mut session,
                GameRequest::PartnerSkill {
                    skill_slot: 1,
                    attacker_handler: 21_000,
                    target_handler: 50_002,
                },
            ).await
            .expect("request should complete");

        let frames: Vec<_> = responses
            .iter()
            .map(|frame| PacketReader::from_frame(frame).expect("frame"))
            .collect();
        let types: Vec<i16> = frames.iter().map(|f| f.packet_type).collect();
        assert!(!types.contains(&odmo_protocol::opcode::game::PARTNER_SKILL));
        assert_eq!(
            types,
            vec![
                odmo_protocol::opcode::game::GAME_BATTLE_ON,
                odmo_protocol::opcode::game::SKILL_APPLY_AROUND,
                odmo_protocol::opcode::game::GAME_HP_RATE,
            ]
        );
        // Verify Tag 0 header: [0][caster=21_000][target=50_002][skill=1]
        let skill_payload = &frames[1].payload;
        assert_eq!(skill_payload[0], 0);
        assert_eq!(&skill_payload[1..5], &21_000u32.to_le_bytes());
        assert_eq!(&skill_payload[5..9], &50_002u32.to_le_bytes());
        assert_eq!(&skill_payload[9..13], &1u32.to_le_bytes());
    }

    #[tokio::test]
    async fn partner_skill_rejects_invalid_slot() {
        let (app, _repo, _broadcast) = build_combat_app().await;
        let mut session = seed_session_with_mob(50_003, 100_000, 100_000);

        let responses = app
            .handle_request(
                &mut session,
                GameRequest::PartnerSkill {
                    skill_slot: 99, // invalid
                    attacker_handler: 21_000,
                    target_handler: 50_003,
                },
            ).await
            .expect("request should complete");

        assert_eq!(responses.len(), 1);
        let raw = PacketReader::from_frame(&responses[0]).expect("frame");
        assert_eq!(
            raw.packet_type,
            odmo_protocol::opcode::game::PARTNER_SKILL_ERROR
        );
    }

    #[tokio::test]
    async fn combat_targets_map_mob_with_distinct_id_and_spawns_lootable_drops() {
        let (app, repo, _broadcast) = build_combat_app().await;
        repo.mobs_by_map
            .write()
            .expect("repo poisoned")
            .insert(
                (DEFAULT_START_MAP_ID, 0),
                vec![MobSummary {
                    id: 400,
                    map_id: DEFAULT_START_MAP_ID,
                    channel: 0,
                    handler: 34_000,
                    type_id: 30_331,
                    model: 31_033,
                    name: "Goblimon".to_string(),
                    level: 18,
                    x: DEFAULT_START_X + 225,
                    y: DEFAULT_START_Y + 125,
                    previous_x: DEFAULT_START_X + 205,
                    previous_y: DEFAULT_START_Y + 105,
                    current_hp: 300,
                    max_hp: 300,
                    ..MobSummary::default()
                }],
            );
        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        session.registered_map_presence = true;

        // Selecting target emits 17-byte GAME_TARGET_INFO (1017).
        let target_res = app
            .handle_request(
                &mut session,
                GameRequest::SetTarget {
                    attacker_handler: 21_000,
                    target_handler: 34_000,
                },
            ).await
            .expect("set target");
        let target_frame = target_res
            .iter()
            .map(|f| PacketReader::from_frame(f).expect("frame"))
            .find(|f| f.packet_type == odmo_protocol::opcode::game::GAME_TARGET_INFO)
            .expect("1017 frame");
        assert_eq!(target_frame.payload.len(), 17);

        // Basic hit: 300 -> 250.
        let hit_res = app
            .handle_request(
                &mut session,
                GameRequest::PartnerAttack {
                    attacker_handler: 21_000,
                    target_handler: 34_000,
                },
            ).await
            .expect("basic attack");
        assert!(hit_res.iter().any(|f| {
            PacketReader::from_frame(f).expect("frame").packet_type
                == odmo_protocol::opcode::game::PARTNER_ATTACK_RESPONSE
        }));

        // Lethal skill: 250 -> 0, spawns drops owned by character 100.
        let kill_res = app
            .handle_request(
                &mut session,
                GameRequest::PartnerSkill {
                    skill_slot: 0,
                    attacker_handler: 21_000,
                    target_handler: 34_000,
                },
            ).await
            .expect("lethal skill");
        assert!(kill_res.iter().any(|f| {
            PacketReader::from_frame(f).expect("frame").packet_type
                == odmo_protocol::opcode::game::KILL_ON_SKILL
        }));

        let spawned = repo
            .drops_by_map(DEFAULT_START_MAP_ID, 0)
            .await
            .expect("drops");
        let bits_drop = spawned
            .iter()
            .find(|d| d.owner_id == 100 && d.bits_drop)
            .expect("bits drop spawned");
        let item_drop = spawned
            .iter()
            .find(|d| d.owner_id == 100 && !d.bits_drop)
            .expect("item drop spawned");

        // Loot Bits drop using packed (3 << 16) | handler UID -> 16B 3911.
        let loot_bits = app
            .handle_request(
                &mut session,
                GameRequest::LootItem {
                    drop_handler: (3 << 16) | (bits_drop.handler & 0xFFFF),
                },
            ).await
            .expect("loot bits");
        let bits_frame = loot_bits
            .iter()
            .map(|f| PacketReader::from_frame(f).expect("frame"))
            .find(|f| f.packet_type == odmo_protocol::opcode::game::PICK_BITS)
            .expect("3911 frame");
        assert_eq!(bits_frame.payload.len(), 16);

        // Loot Item drop -> 23B 3910.
        let loot_item = app
            .handle_request(
                &mut session,
                GameRequest::LootItem {
                    drop_handler: item_drop.handler,
                },
            ).await
            .expect("loot item");
        let item_frame = loot_item
            .iter()
            .map(|f| PacketReader::from_frame(f).expect("frame"))
            .find(|f| f.packet_type == odmo_protocol::opcode::game::LOOT_ITEM)
            .expect("3910 frame");
        assert_eq!(item_frame.payload.len(), 23);
    }

    #[tokio::test]
    async fn combat_helpers_cover_memory_skill_tamer_skill_level_up_and_die_confirm() {
        let (app, repo, _broadcast) = build_combat_app().await;
        let mut session = seed_session_with_mob(50_004, 100_000, 100_000);

        // 1120 PartnerMemorySkill emits 1102 Tag 1 StatUpdate when non-lethal.
        let mem_res = app
            .handle_request(
                &mut session,
                GameRequest::PartnerMemorySkill {
                    digimon_uid: 21_000,
                    evo_idx: 0,
                    skill_code: 7_001_001,
                    target_uid: 50_004,
                },
            ).await
            .expect("memory skill");
        let apply_frame = mem_res
            .iter()
            .map(|f| PacketReader::from_frame(f).expect("frame"))
            .find(|f| f.packet_type == odmo_protocol::opcode::game::SKILL_APPLY_AROUND)
            .expect("1102 frame");
        assert_eq!(apply_frame.payload[0], 1);

        // 1327 TamerSkillRequest emits 1328 TamerSkillSuccessPacket.
        let ts_res = app
            .handle_request(
                &mut session,
                GameRequest::TamerSkillRequest {
                    skill_idx: 2,
                    target_uid: 50_004,
                },
            ).await
            .expect("tamer skill");
        let ts_frame = PacketReader::from_frame(&ts_res[0]).expect("frame");
        assert_eq!(
            ts_frame.packet_type,
            odmo_protocol::opcode::game::TAMER_SKILL_SUCCESS
        );
        assert_eq!(&ts_frame.payload[..4], &2u32.to_le_bytes());
        assert_eq!(&ts_frame.payload[4..8], &50_004u32.to_le_bytes());

        // 1104 SkillLevelUp rejects mismatched UID and updates matching active partner.
        let mismatch = app
            .handle_request(
                &mut session,
                GameRequest::SkillLevelUp {
                    uid: 99_999,
                    evo_unit_idx: 0,
                    skill_idx: 0,
                },
            ).await
            .expect("mismatch");
        assert!(mismatch.is_empty());
        assert_eq!(
            repo.character_by_id(100).await
                .unwrap()
                .unwrap()
                .partner_memory_skills[0],
            0
        );
        app.handle_request(
            &mut session,
            GameRequest::SkillLevelUp {
                uid: 21_000,
                evo_unit_idx: 0,
                skill_idx: 1,
            },
        ).await
        .expect("evo skill level up");
        assert_eq!(
            repo.character_by_id(100).await
                .unwrap()
                .unwrap()
                .partner_slots[0]
                .evolutions[0]
                .skill_levels[1],
            1
        );
        app.handle_request(
            &mut session,
            GameRequest::SkillLevelUp {
                uid: 21_000,
                evo_unit_idx: 9,
                skill_idx: 1,
            },
        ).await
        .expect("memory skill level up");
        assert_eq!(
            repo.character_by_id(100).await
                .unwrap()
                .unwrap()
                .partner_memory_skills[1],
            1
        );

        // 1022 DieConfirm restores defeated tamer/partner and warps back to start coords.
        {
            let mut guard = repo.characters.write().unwrap();
            let ch = guard.get_mut(&100).unwrap();
            ch.current_hp = 0;
            ch.partner_current_hp = 0;
            ch.x = 12_345;
            ch.y = 67_890;
        }
        let die_res = app
            .handle_request(
                &mut session,
                GameRequest::DieConfirm {
                    masked_token: 0x1122_3344,
                    account_idx: 1,
                    access_code: 0xBEEF,
                    net_version: 1,
                },
            ).await
            .expect("die confirm");
        assert!(!die_res.is_empty());
        let revived = repo.character_by_id(100).await.unwrap().unwrap();
        assert!(revived.current_hp > 0);
        assert!(revived.partner_current_hp > 0);
        assert_eq!(revived.x, DEFAULT_START_X);
        assert_eq!(revived.y, DEFAULT_START_Y);

        // 1033 PartnerStop is C2S-only and produces no S2C packets.
        let stop_res = app
            .handle_request(&mut session, GameRequest::PartnerStop { uid: 21_000 }).await
            .expect("partner stop");
        assert!(stop_res.is_empty());

        // Expired drops are excluded from drops_by_map and return 3913 + 1006 on race loot.
        repo.drops_by_map
            .write()
            .expect("repo poisoned")
            .entry((DEFAULT_START_MAP_ID, 0))
            .or_default()
            .push(DropSummary {
                id: 999,
                map_id: DEFAULT_START_MAP_ID,
                channel: 0,
                handler: 49_999,
                owner_id: 100,
                owner_handler: 11_000,
                item_id: 5101,
                amount: 1,
                x: DEFAULT_START_X,
                y: DEFAULT_START_Y,
                expires_at_unix: current_unix_timestamp().saturating_sub(1),
                ..DropSummary::default()
            });
        assert!(
            repo.drops_by_map(DEFAULT_START_MAP_ID, 0)
                .await
                .expect("drops")
                .iter()
                .all(|d| d.handler != 49_999)
        );
        let missing_loot = app
            .handle_request(
                &mut session,
                GameRequest::LootItem {
                    drop_handler: 49_999,
                },
            ).await
            .expect("missing loot");
        let missing_types: Vec<i16> = missing_loot
            .iter()
            .map(|f| PacketReader::from_frame(f).expect("frame").packet_type)
            .collect();
        assert!(missing_types.contains(&odmo_protocol::opcode::game::PICK_ITEM_FAIL));
        assert!(missing_types.contains(&odmo_protocol::opcode::game::LOAD_UNLOAD_ENTITY));
    }

    #[tokio::test]
    async fn matches_tamer_target_handler_accepts_client_projected_uid() {
        let character = CharacterSummary {
            general_handler: 13_000,
            ..CharacterSummary::default()
        };

        assert!(matches_tamer_target_handler(&character, 13_000));
        assert!(matches_tamer_target_handler(&character, 33_480));
        assert!(!matches_tamer_target_handler(&character, 13_001));
    }

    #[tokio::test]
    async fn inventory_consume_and_split_emit_expected_opcodes_and_deduplicated_loads() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("inven-ops-parity"),
            },
            repo.clone(),
        ).await;
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .map(|character| {
                character.inventory.size = 10;
                character.inventory.items.resize(10, ItemRecord::default());
                character.inventory.items[0] = ItemRecord::new(5101, 5);
                character.inventory.items[1] = ItemRecord::default();
            })
            .expect("character");

        let mut session = GameSession::new(1);
        session.character_id = Some(100);

        let split_ok = app
            .handle_request(
                &mut session,
                GameRequest::SplitItem {
                    origin_slot: 0,
                    destination_slot: 1,
                    amount: 2,
                },
            ).await
            .expect("split ok");
        assert_eq!(split_ok.len(), 2);
        assert_eq!(
            PacketReader::from_frame(&split_ok[0]).unwrap().packet_type,
            odmo_protocol::opcode::game::SPLIT_ITEM
        );
        assert_eq!(
            PacketReader::from_frame(&split_ok[1]).unwrap().packet_type,
            odmo_protocol::opcode::game::LOAD_INVENTORY
        );

        let split_fail = app
            .handle_request(
                &mut session,
                GameRequest::SplitItem {
                    origin_slot: 999,
                    destination_slot: 1,
                    amount: 1,
                },
            ).await
            .expect("split fail");
        assert_eq!(split_fail.len(), 1);
        assert_eq!(
            PacketReader::from_frame(&split_fail[0])
                .unwrap()
                .packet_type,
            odmo_protocol::opcode::game::MOVE_ITEM_FAILURE
        );

        let consume_ok = app
            .handle_request(
                &mut session,
                GameRequest::ConsumeItem {
                    target_handler: 0,
                    slot: 0,
                },
            ).await
            .expect("consume ok");
        let consume_opcodes: Vec<i16> = consume_ok
            .iter()
            .map(|f| PacketReader::from_frame(f).unwrap().packet_type)
            .collect();
        assert_eq!(consume_opcodes[0], odmo_protocol::opcode::game::CONSUME_ITEM);
        assert_eq!(
            consume_opcodes[1],
            odmo_protocol::opcode::game::LOAD_INVENTORY
        );

        let consume_fail = app
            .handle_request(
                &mut session,
                GameRequest::ConsumeItem {
                    target_handler: 0,
                    slot: 99,
                },
            ).await
            .expect("consume fail");
        assert_eq!(consume_fail.len(), 1);
        assert_eq!(
            PacketReader::from_frame(&consume_fail[0])
                .unwrap()
                .packet_type,
            odmo_protocol::opcode::game::CONSUME_ITEM_FAILURE
        );
    }

    #[tokio::test]
    async fn move_item_tamer_equip_validates_slot_and_level_swaps_and_broadcasts_1310() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.item_assets.extend([
            ItemAsset {
                item_id: 71_001,
                item_type: 29, // Ring -> equipment slot 8 (1008)
                tamer_min_level: 25,
                tamer_max_level: 25, // Equal max == min means no upper cap
                ..Default::default()
            },
            ItemAsset {
                item_id: 71_002,
                item_type: 29,
                tamer_min_level: 1,
                tamer_max_level: 1,
                ..Default::default()
            },
            ItemAsset {
                item_id: 71_003,
                item_type: 28, // Necklace -> equipment slot 7 (1007)
                tamer_min_level: 99,
                tamer_max_level: 99,
                ..Default::default()
            },
        ]);
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .map(|character| {
                character.level = 50;
                character.inventory.size = 10;
                character.inventory.items = vec![ItemRecord::default(); 10];
                character.inventory.items[0] = ItemRecord::new(71_001, 1);
                character.inventory.items[1] = ItemRecord::new(71_002, 1);
                character.inventory.items[2] = ItemRecord::new(71_003, 1);
                character.equipment = vec![0u8; 16 * 69];
            })
            .expect("character");
        let repo = Arc::new(repo);
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("move-item-tamer-equip"),
            },
            repo.clone(),
        ).await
        .with_broadcast(broadcast.clone());

        let mut session = GameSession::new(1);
        session.character_id = Some(100);

        // Wrong slot (Ring into slot 1007 Necklace) -> 3905 failure.
        let wrong_slot = app
            .handle_request(
                &mut session,
                GameRequest::MoveItem {
                    origin_slot: 0,
                    destination_slot: 1007,
                },
            ).await
            .expect("wrong slot should return move fail");
        assert_eq!(
            PacketReader::from_frame(&wrong_slot[0]).unwrap().packet_type,
            odmo_protocol::opcode::game::MOVE_ITEM_FAILURE
        );

        // Below tamer_min_level (level 50 < 99) -> 3905 failure.
        let low_level = app
            .handle_request(
                &mut session,
                GameRequest::MoveItem {
                    origin_slot: 2,
                    destination_slot: 1007,
                },
            ).await
            .expect("low level should return move fail");
        assert_eq!(
            PacketReader::from_frame(&low_level[0]).unwrap().packet_type,
            odmo_protocol::opcode::game::MOVE_ITEM_FAILURE
        );

        // Valid Ring equip (level 50 >= 25 even though max == min == 25) -> 3904 + 1310 + 16038.
        let equip_ok = app
            .handle_request(
                &mut session,
                GameRequest::MoveItem {
                    origin_slot: 0,
                    destination_slot: 1008,
                },
            ).await
            .expect("equip should succeed");
        let equip_opcodes: Vec<i16> = equip_ok
            .iter()
            .map(|f| PacketReader::from_frame(f).unwrap().packet_type)
            .collect();
        assert_eq!(
            equip_opcodes,
            vec![
                odmo_protocol::opcode::game::MOVE_ITEM,
                odmo_protocol::opcode::game::TAMER_EQUIP_ITEM,
                odmo_protocol::opcode::game::LOAD_INVENTORY,
            ]
        );
        let equip_1310 = PacketReader::from_frame(&equip_ok[1]).unwrap();
        assert_eq!(equip_1310.payload.len(), 17);
        let mut r = PacketReader::new(equip_1310.payload);
        let _uid = r.read_u16().unwrap();
        assert_eq!(r.read_u8().unwrap(), 8);
        assert_eq!(r.read_u32().unwrap(), 71_001);

        // Visible peer broadcast also received 1310.
        assert!(
            broadcast
                .visible
                .read()
                .expect("visible")
                .iter()
                .any(|(_, _, excluded, pkt)| {
                    *excluded == 100
                        && PacketReader::from_frame(pkt).unwrap().packet_type
                            == odmo_protocol::opcode::game::TAMER_EQUIP_ITEM
                }),
            "visible map peers must receive 1310 equip broadcast",
        );

        // Equipping second Ring into occupied slot 1008 swaps first Ring back to slot 1.
        let swap_ok = app
            .handle_request(
                &mut session,
                GameRequest::MoveItem {
                    origin_slot: 1,
                    destination_slot: 1008,
                },
            ).await
            .expect("swap equip should succeed");
        assert_eq!(
            PacketReader::from_frame(&swap_ok[0]).unwrap().packet_type,
            odmo_protocol::opcode::game::MOVE_ITEM
        );
        let stored = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(stored.inventory.items[1].item_id, 71_001);
        assert_eq!(stored.inventory.items[1].record[8], 1);
        assert_eq!(
            u32::from_le_bytes(stored.equipment[8 * 69..8 * 69 + 4].try_into().unwrap()),
            71_002
        );

        // Unequip onto occupied incompatible slot 2 -> 3905 without moving item.
        let bad_unequip = app
            .handle_request(
                &mut session,
                GameRequest::MoveItem {
                    origin_slot: 1008,
                    destination_slot: 2,
                },
            ).await
            .expect("incompatible swap should fail");
        assert_eq!(
            PacketReader::from_frame(&bad_unequip[0]).unwrap().packet_type,
            odmo_protocol::opcode::game::MOVE_ITEM_FAILURE
        );

        // Unequip onto empty slot 0 -> clears slot 8 and sends 1310 with item_id 0.
        let unequip_ok = app
            .handle_request(
                &mut session,
                GameRequest::MoveItem {
                    origin_slot: 1008,
                    destination_slot: 0,
                },
            ).await
            .expect("unequip to empty slot should succeed");
        let unequip_1310 = PacketReader::from_frame(&unequip_ok[1]).unwrap();
        let mut r = PacketReader::new(unequip_1310.payload);
        let _uid = r.read_u16().unwrap();
        assert_eq!(r.read_u8().unwrap(), 8);
        assert_eq!(r.read_u32().unwrap(), 0);
        let stored_after = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(stored_after.inventory.items[0].item_id, 71_002);
        assert_eq!(
            u32::from_le_bytes(
                stored_after.equipment[8 * 69..8 * 69 + 4]
                    .try_into()
                    .unwrap()
            ),
            0
        );
    }

    #[tokio::test]
    async fn move_and_split_account_warehouse_routes_and_bound_guard() {
        let repo = InMemoryCharacterRepository::demo();
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .map(|character| {
                character.inventory.size = 10;
                character.inventory.items = vec![ItemRecord::default(); 10];
                character.inventory.items[0] = ItemRecord::new(5101, 5);
                let mut bound = ItemRecord::new(5102, 4);
                bound.record[8] = 1;
                character.inventory.items[1] = bound;

                character.warehouse.size = 10;
                character.warehouse.items = vec![ItemRecord::default(); 10];

                let mut aw = odmo_types::InventorySnapshot {
                    bits: 0,
                    size: 14,
                    items: vec![ItemRecord::default(); 14],
                };
                let mut aw_bound = ItemRecord::new(5103, 1);
                aw_bound.record[8] = 1;
                aw.items[5] = aw_bound;
                character.account_warehouse = Some(aw);
            })
            .expect("character");
        let repo = Arc::new(repo);
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("move-split-account-warehouse"),
            },
            repo.clone(),
        ).await;
        let mut session = GameSession::new(1);
        session.character_id = Some(100);

        // Bound item 0 -> 9000 must reject (3905).
        let bound_move = app
            .handle_request(
                &mut session,
                GameRequest::MoveItem {
                    origin_slot: 1,
                    destination_slot: 9000,
                },
            ).await
            .expect("bound transfer should fail");
        assert_eq!(
            PacketReader::from_frame(&bound_move[0]).unwrap().packet_type,
            odmo_protocol::opcode::game::MOVE_ITEM_FAILURE
        );

        // Bound item split 0 -> 9000 must reject (3905).
        let bound_split = app
            .handle_request(
                &mut session,
                GameRequest::SplitItem {
                    origin_slot: 1,
                    destination_slot: 9000,
                    amount: 1,
                },
            ).await
            .expect("bound split should fail");
        assert_eq!(
            PacketReader::from_frame(&bound_split[0]).unwrap().packet_type,
            odmo_protocol::opcode::game::MOVE_ITEM_FAILURE
        );

        // Unbound split 0 -> 9000 succeeds and syncs both Bag and AccountWarehouse.
        let split_ok = app
            .handle_request(
                &mut session,
                GameRequest::SplitItem {
                    origin_slot: 0,
                    destination_slot: 9000,
                    amount: 2,
                },
            ).await
            .expect("unbound split to 9000 should succeed");
        let opcodes: Vec<i16> = split_ok
            .iter()
            .map(|f| PacketReader::from_frame(f).unwrap().packet_type)
            .collect();
        assert_eq!(
            opcodes,
            vec![
                odmo_protocol::opcode::game::SPLIT_ITEM,
                odmo_protocol::opcode::game::LOAD_INVENTORY,
                odmo_protocol::opcode::game::LOAD_INVENTORY,
            ]
        );

        // 9000 -> 2000 move transfers into Warehouse.
        let aw_to_wh = app
            .handle_request(
                &mut session,
                GameRequest::MoveItem {
                    origin_slot: 9000,
                    destination_slot: 2001,
                },
            ).await
            .expect("9000 -> 2000 should succeed");
        assert_eq!(
            PacketReader::from_frame(&aw_to_wh[0]).unwrap().packet_type,
            odmo_protocol::opcode::game::MOVE_ITEM
        );

        // 9000 -> 9000 allows rearranging items already in AccountWarehouse even if limited=1.
        let aw_internal = app
            .handle_request(
                &mut session,
                GameRequest::MoveItem {
                    origin_slot: 9005,
                    destination_slot: 9006,
                },
            ).await
            .expect("9000 -> 9000 should succeed");
        assert_eq!(
            PacketReader::from_frame(&aw_internal[0]).unwrap().packet_type,
            odmo_protocol::opcode::game::MOVE_ITEM
        );

        let stored = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(stored.inventory.items[0].amount, 3);
        assert_eq!(stored.warehouse.items[1].item_id, 5101);
        assert_eq!(stored.warehouse.items[1].amount, 2);
        let aw = stored.account_warehouse.unwrap();
        assert_eq!(aw.items[0].item_id, 0);
        assert_eq!(aw.items[6].item_id, 5103);
    }

    #[tokio::test]
    async fn move_item_chipset_emits_3934_and_remove_item_matches_client_optimistic_contract() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.item_assets.extend([
            ItemAsset {
                item_id: 40_100,
                item_type: 53,
                digivice_chipset_slots: 2,
                digivice_skill_slots: 0,
                ..Default::default()
            },
            ItemAsset {
                item_id: 40_200,
                item_type: 52,
                ..Default::default()
            },
        ]);
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .map(|character| {
                character.inventory.size = 10;
                character.inventory.items = vec![ItemRecord::default(); 10];
                character.inventory.items[0] = ItemRecord::new(40_200, 1);
                character.inventory.items[1] = ItemRecord::new(5101, 5);
                character.digivice.equipped_item = odmo_types::DigiviceItemSnapshot {
                    item_id: 40_100,
                    amount: 1,
                    ..odmo_types::DigiviceItemSnapshot::default()
                };
                character.digivice.equipped_item.sync_record();
            })
            .expect("character");
        let repo = Arc::new(repo);
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("chipset-bind-and-remove"),
            },
            repo.clone(),
        ).await;
        let mut session = GameSession::new(1);
        session.character_id = Some(100);

        let bind_resp = app
            .handle_request(
                &mut session,
                GameRequest::MoveItem {
                    origin_slot: 0,
                    destination_slot: 4000,
                },
            ).await
            .expect("chipset move should succeed");
        assert!(
            bind_resp.iter().any(|frame| {
                PacketReader::from_frame(frame).unwrap().packet_type
                    == odmo_protocol::opcode::game::ITEM_CHANGE_LIMITED_ATTRIBUTE
            }),
            "equipping unbound chipset must emit 3934 bind notice",
        );

        // Valid RemoveItem mutates silently (0 packets returned).
        let drop_ok = app
            .handle_request(
                &mut session,
                GameRequest::RemoveItem {
                    slot: 1,
                    x: 0,
                    y: 0,
                    amount: 2,
                },
            ).await
            .expect("valid drop should succeed");
        assert!(drop_ok.is_empty());
        assert_eq!(repo.character_by_id(100).await.unwrap().unwrap().inventory.items[1].amount, 3);

        // Over-dropping (> remaining amount) resyncs via LoadInventory without mutating.
        let drop_mismatch = app
            .handle_request(
                &mut session,
                GameRequest::RemoveItem {
                    slot: 1,
                    x: 0,
                    y: 0,
                    amount: 99,
                },
            ).await
            .expect("mismatch drop should resync");
        assert_eq!(drop_mismatch.len(), 1);
        assert_eq!(
            PacketReader::from_frame(&drop_mismatch[0]).unwrap().packet_type,
            odmo_protocol::opcode::game::LOAD_INVENTORY
        );
        assert_eq!(repo.character_by_id(100).await.unwrap().unwrap().inventory.items[1].amount, 3);
    }

    #[tokio::test]
    async fn sort_lock_3997_and_extra_inventory_sort_3803_and_3980_preserve_locks() {
        let repo = InMemoryCharacterRepository::demo();
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .map(|character| {
                character.inventory.size = 5;
                character.inventory.items = vec![
                    ItemRecord::new(9003, 1),
                    ItemRecord::new(9002, 2),
                    ItemRecord::default(),
                    ItemRecord::new(9001, 1),
                    ItemRecord::default(),
                ];
                character.warehouse.size = 5;
                character.warehouse.items = vec![
                    ItemRecord::new(8002, 1),
                    ItemRecord::default(),
                    ItemRecord::new(8001, 4),
                    ItemRecord::default(),
                    ItemRecord::default(),
                ];
            })
            .expect("character");
        let repo = Arc::new(repo);
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("sort-lock-and-sort"),
            },
            repo.clone(),
        ).await;
        let mut session = GameSession::new(1);
        session.character_id = Some(100);

        // Lock Bag slot 0 (item 9003) via 3997.
        let lock_resp = app
            .handle_request(
                &mut session,
                GameRequest::InventorySortLock {
                    lock: true,
                    container: 0,
                    slot: 0,
                },
            ).await
            .expect("sort lock should succeed");
        let raw_lock = PacketReader::from_frame(&lock_resp[0]).unwrap();
        assert_eq!(
            raw_lock.packet_type,
            odmo_protocol::opcode::game::INVENTORY_SORT_LOCK
        );
        assert_eq!(raw_lock.payload, vec![0, 0, 0, 0, 0, 0, 0]);

        // Sort Bag via 3803 -> pinned slot 0 stays 9003, unlocked items sort to slots 1 & 2.
        let bag_sort = app
            .handle_request(&mut session, GameRequest::ExtraInventorySort { category: 0 }).await
            .expect("3803 sort bag should succeed");
        let raw_sort = PacketReader::from_frame(&bag_sort[0]).unwrap();
        assert_eq!(raw_sort.packet_type, odmo_protocol::opcode::game::EXITEM_SORT);
        let mut r = PacketReader::new(raw_sort.payload);
        assert_eq!(r.read_u32().unwrap(), 0);
        assert_eq!(r.read_u8().unwrap(), 0);
        assert_eq!(r.read_u16().unwrap(), 3);
        let stored_after_bag = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(stored_after_bag.inventory.items[0].item_id, 9003);
        assert_eq!(stored_after_bag.inventory.items[0].record[11], 1);
        assert_eq!(stored_after_bag.inventory.items[1].item_id, 9001);
        assert_eq!(stored_after_bag.inventory.items[2].item_id, 9002);

        // 3980 with sort_type 2 targets Warehouse rather than Inventory.
        let wh_sort = app
            .handle_request(&mut session, GameRequest::InventorySort { sort_type: 2 }).await
            .expect("3980 warehouse sort should succeed");
        assert_eq!(
            PacketReader::from_frame(&wh_sort[0]).unwrap().packet_type,
            odmo_protocol::opcode::game::LOAD_INVENTORY
        );
        let stored_after_wh = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(stored_after_wh.warehouse.items[0].item_id, 8001);
        assert_eq!(stored_after_wh.warehouse.items[1].item_id, 8002);
    }

    #[tokio::test]
    async fn item_cash_trade_timeout_3984_binds_sets_end_time_and_equips_costume_1310() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.item_assets.push(ItemAsset {
            item_id: 79_828,
            item_type: 26, // Costume -> equipment slot 5 (1005)
            tamer_min_level: 1,
            tamer_max_level: 1,
            usage_time_minutes: 0,
            ..Default::default()
        });
        repo.characters
            .write()
            .expect("repo poisoned")
            .get_mut(&100)
            .map(|character| {
                character.inventory.size = 10;
                character.inventory.items = vec![ItemRecord::default(); 10];
                character.inventory.items[5] = ItemRecord::new(79_828, 1);
                character.equipment = vec![0u8; 16 * 69];
            })
            .expect("character");
        let repo = Arc::new(repo);
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("cash-trade-timeout-3984"),
            },
            repo.clone(),
        ).await;
        let mut session = GameSession::new(1);
        session.character_id = Some(100);

        let before = unix_timestamp();
        let timeout_resp = app
            .handle_request(&mut session, GameRequest::ItemCashTradeTimeout { slot: 5 }).await
            .expect("3984 bind/timer should succeed");
        let raw_3984 = PacketReader::from_frame(&timeout_resp[0]).unwrap();
        assert_eq!(
            raw_3984.packet_type,
            odmo_protocol::opcode::game::ITEM_CASH_TRADE_TIMEOUT
        );
        assert_eq!(raw_3984.payload.len(), 10);
        let mut r = PacketReader::new(raw_3984.payload);
        assert_eq!(r.read_u16().unwrap(), 5);
        assert_eq!(r.read_u32().unwrap(), 79_828);
        let end_time = r.read_u32().unwrap();
        assert!(end_time >= before + 86_400);

        let stored = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(stored.inventory.items[5].record[8], 1);
        assert_eq!(
            u32::from_le_bytes(
                stored.inventory.items[5].record[65..69]
                    .try_into()
                    .unwrap()
            ),
            end_time
        );

        let equip_resp = app
            .handle_request(
                &mut session,
                GameRequest::MoveItem {
                    origin_slot: 5,
                    destination_slot: 1005,
                },
            ).await
            .expect("costume equip after 3984 should succeed");
        let raw_1310 = PacketReader::from_frame(&equip_resp[1]).unwrap();
        assert_eq!(
            raw_1310.packet_type,
            odmo_protocol::opcode::game::TAMER_EQUIP_ITEM
        );
        let mut er = PacketReader::new(raw_1310.payload);
        let _uid = er.read_u16().unwrap();
        assert_eq!(er.read_u8().unwrap(), 5);
        assert_eq!(er.read_u32().unwrap(), 79_828);
        assert_eq!(er.read_u32().unwrap(), end_time);
    }

    #[tokio::test]
    async fn npc_shop_purchase_sell_repurchase_and_multi_sell() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.npc_shops.push(NpcShopDefinition {
            npc_id: 90927,
            map_id: DEFAULT_START_MAP_ID,
            shop_type: 1,
            items: vec![NpcShopItem {
                item_id: 9000,
                buy_price: 2_000,
                sell_price: 100,
                item_index: 0,
                barter_item_id: 0,
                barter_count: 0,
            }],
        });
        let mut inventory = odmo_types::InventorySnapshot {
            bits: 500_000,
            size: 10,
            items: vec![ItemRecord::default(); 10],
        };
        inventory.items[0] = ItemRecord::new(5101, 2);
        repo.update_inventory(100, inventory).await.unwrap();
        repo.update_inventory_bits(100, 500_000).await.unwrap();
        let repo = Arc::new(repo);
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("npc-shop-purchase-sell"),
            },
            repo.clone(),
        ).await;
        let mut session = GameSession::new(1);
        session.character_id = Some(100);

        let buy_frames = app
            .handle_request(
                &mut session,
                GameRequest::NpcPurchase {
                    vip: 0,
                    npc_id: 90927,
                    marker: 1,
                    shop_slot: 0,
                    purchase_count: 2,
                    item_index: None,
                },
            ).await
            .unwrap();
        assert_eq!(buy_frames.len(), 1);
        let buy_raw = PacketReader::from_frame(&buy_frames[0]).unwrap();
        assert_eq!(buy_raw.packet_type, odmo_protocol::opcode::game::NPC_PURCHASE);
        assert_eq!(buy_raw.payload.len(), 18);
        assert_eq!(&buy_raw.payload[..8], &496_000i64.to_le_bytes());
        assert_eq!(buy_raw.payload[8], 1);
        assert_eq!(buy_raw.payload[9], 1);
        assert_eq!(&buy_raw.payload[10..14], &9000u32.to_le_bytes());
        assert_eq!(&buy_raw.payload[14..16], &2u16.to_le_bytes());

        let sell_frames = app
            .handle_request(
                &mut session,
                GameRequest::NpcSell {
                    vip: 0,
                    npc_id: 90927,
                    marker: 1,
                    item_slot: 1,
                    sell_amount: 2,
                },
            ).await
            .unwrap();
        assert_eq!(sell_frames.len(), 1);
        let sell_raw = PacketReader::from_frame(&sell_frames[0]).unwrap();
        assert_eq!(sell_raw.packet_type, odmo_protocol::opcode::game::NPC_SELL);
        assert_eq!(&sell_raw.payload[..8], &496_200i64.to_le_bytes());
        assert_eq!(sell_raw.payload[8], 1);
        assert_eq!(sell_raw.payload[9], 1);
        assert_eq!(&sell_raw.payload[10..16], &[0, 0, 0, 0, 0, 0]);

        let list_frames = app
            .handle_request(
                &mut session,
                GameRequest::LoadNpcRepurchaseList {
                    vip: 0,
                    npc_id: 90927,
                },
            ).await
            .unwrap();
        let list_raw = PacketReader::from_frame(&list_frames[0]).unwrap();
        assert_eq!(
            list_raw.packet_type,
            odmo_protocol::opcode::game::LOAD_NPC_REPURCHASE_LIST
        );
        assert_eq!(list_raw.payload.len(), 4 + 69);

        let rep_frames = app
            .handle_request(
                &mut session,
                GameRequest::RepurchaseItem {
                    vip: 0,
                    npc_id: 90927,
                    index: 0,
                },
            ).await
            .unwrap();
        let rep_raw = PacketReader::from_frame(&rep_frames[0]).unwrap();
        assert_eq!(
            rep_raw.packet_type,
            odmo_protocol::opcode::game::REPURCHASE_ITEM
        );
        assert_eq!(rep_raw.payload.len(), 1 + 8 + 1 + 46);
        assert_eq!(rep_raw.payload[0], 1);
        assert_eq!(&rep_raw.payload[1..9], &496_000i64.to_le_bytes());

        let multi_frames = app
            .handle_request(
                &mut session,
                GameRequest::NpcMultiSell {
                    vip: 0,
                    npc_id: 90927,
                    items: vec![MultiSellEntry {
                        item_id: 9000,
                        slot: 1,
                        count: 2,
                    }],
                },
            ).await
            .unwrap();
        let multi_raw = PacketReader::from_frame(&multi_frames[0]).unwrap();
        assert_eq!(
            multi_raw.packet_type,
            odmo_protocol::opcode::game::NPC_MULTI_SELL
        );
        assert_eq!(multi_raw.payload.len(), 22 + 2);
        assert_eq!(&multi_raw.payload[4..12], &496_200i64.to_le_bytes());
        assert_eq!(&multi_raw.payload[12..20], &200i64.to_le_bytes());
        assert_eq!(&multi_raw.payload[22..24], &1u16.to_le_bytes());
    }

    #[tokio::test]
    async fn npc_item_exchange_91208_and_digitamamon_craft_3982() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.npc_shops.push(NpcShopDefinition {
            npc_id: 91208,
            map_id: DEFAULT_START_MAP_ID,
            shop_type: 14,
            items: vec![NpcShopItem {
                item_id: 80901,
                buy_price: 0,
                sell_price: 0,
                item_index: 87,
                barter_item_id: 80907,
                barter_count: 1,
            }],
        });
        let mut inventory = odmo_types::InventorySnapshot {
            bits: 500_000,
            size: 10,
            items: vec![ItemRecord::default(); 10],
        };
        inventory.items[0] = ItemRecord::new(80907, 1);
        inventory.items[1] = ItemRecord::new(70261, 2);
        repo.update_inventory(100, inventory).await.unwrap();
        repo.update_inventory_bits(100, 500_000).await.unwrap();
        let repo = Arc::new(repo);
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("npc-exchange-craft"),
            },
            repo.clone(),
        ).await;
        let mut session = GameSession::new(1);
        session.character_id = Some(100);

        let exch_frames = app
            .handle_request(
                &mut session,
                GameRequest::NpcPurchase {
                    vip: 0,
                    npc_id: 91208,
                    marker: 1,
                    shop_slot: 0,
                    purchase_count: 1,
                    item_index: Some(87),
                },
            ).await
            .unwrap();
        let exch_raw = PacketReader::from_frame(&exch_frames[0]).unwrap();
        assert_eq!(exch_raw.payload.len(), 18);
        assert_eq!(&exch_raw.payload[10..14], &80901u32.to_le_bytes());

        let craft_frames = app
            .handle_request(
                &mut session,
                GameRequest::ItemCraft {
                    npc_id: 91199,
                    recipe_id: 4702,
                    count: 1,
                    sub_index: 0,
                    flag: 0,
                },
            ).await
            .unwrap();
        let craft_raw = PacketReader::from_frame(&craft_frames[0]).unwrap();
        assert_eq!(craft_raw.packet_type, odmo_protocol::opcode::game::ITEM_CRAFT);
        assert_eq!(&craft_raw.payload[..4], &0u32.to_le_bytes());
        assert_eq!(&craft_raw.payload[4..6], &2u16.to_le_bytes());
        let stored = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(stored.inventory.items[0].item_id, 80901);
        assert_eq!(stored.inventory.items[1].item_id, 70261);
        assert_eq!(stored.inventory.items[1].amount, 1);
        assert_eq!(stored.inventory.items[2].item_id, 70262);
        assert_eq!(stored.inventory.items[2].amount, 1);
    }

    #[tokio::test]
    async fn quest_lifecycle_and_item_return_3923_update_snapshot_and_bag() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let mut inventory = odmo_types::InventorySnapshot {
            bits: 500_000,
            size: 10,
            items: vec![ItemRecord::default(); 10],
        };
        inventory.items[0] = ItemRecord::new(5101, 3);
        repo.update_inventory(100, inventory).await.unwrap();
        repo.update_inventory_bits(100, 500_000).await.unwrap();
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("quest-lifecycle-return"),
            },
            repo.clone(),
        ).await;
        let mut session = GameSession::new(1);
        session.character_id = Some(100);

        let ret_frames = app
            .handle_request(
                &mut session,
                GameRequest::ItemReturn {
                    kind: 3,
                    reserved: 0,
                    item_slot: 0,
                    count: 2,
                },
            ).await
            .unwrap();
        let ret_raw = PacketReader::from_frame(&ret_frames[0]).unwrap();
        assert_eq!(ret_raw.packet_type, odmo_protocol::opcode::game::ITEM_RETURN);
        assert_eq!(&ret_raw.payload[..4], &200i32.to_le_bytes());
        assert_eq!(&ret_raw.payload[4..12], &500_200i64.to_le_bytes());

        assert!(
            app.handle_request(&mut session, GameRequest::QuestAvailableList { npc_id: 91204 }).await
                .unwrap()
                .is_empty()
        );
        assert!(
            app.handle_request(&mut session, GameRequest::QuestAccept { quest_id: 4024 }).await
                .unwrap()
                .is_empty()
        );

        let goal_frames = app
            .handle_request(
                &mut session,
                GameRequest::QuestUpdate {
                    quest_id: 4024,
                    cond_index: 0,
                    value: 1,
                },
            ).await
            .unwrap();
        let goal_raw = PacketReader::from_frame(&goal_frames[0]).unwrap();
        assert_eq!(
            goal_raw.packet_type,
            odmo_protocol::opcode::game::QUEST_GOAL_UPDATE
        );
        assert_eq!(goal_raw.payload.len(), 4);

        let deliver_frames = app
            .handle_request(&mut session, GameRequest::QuestDeliver { quest_id: 4024 }).await
            .unwrap();
        let deliver_raw = PacketReader::from_frame(&deliver_frames[0]).unwrap();
        assert_eq!(
            deliver_raw.packet_type,
            odmo_protocol::opcode::game::QUEST_DELIVER
        );
        assert_eq!(deliver_raw.payload[0], 0);
        assert_eq!(&deliver_raw.payload[1..3], &4024u16.to_le_bytes());
        assert_eq!(deliver_raw.payload[43], 5);

        let stored = repo.character_by_id(100).await.unwrap().unwrap();
        assert!(quest_completed(&stored.quest_progress, 4024));
        assert!(stored.quest_progress.in_progress.is_empty());
        assert_eq!(stored.inventory.items[1].item_id, 129094);
        assert_eq!(stored.inventory.items[1].amount, 30);

        assert!(
            app.handle_request(
                &mut session,
                GameRequest::QuestAchievement {
                    quest_id: 1500,
                    server_time: 1000,
                    elapsed: 10,
                },
            ).await
            .unwrap()
            .is_empty()
        );
    }

    #[tokio::test]
    async fn partner_switch_toggles_slot_symmetrically_with_22_byte_header() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("partner-switch-symmetric"),
            },
            repo.clone(),
        ).await
        .with_broadcast(broadcast.clone());
        let mut session = GameSession::new(1);
        session.character_id = Some(100);

        let first = app
            .handle_request(&mut session, GameRequest::PartnerSwitch { slot: 1 }).await
            .expect("first switch");
        assert_eq!(
            PacketReader::from_frame(&first[0]).expect("status").packet_type,
            odmo_protocol::opcode::game::UPDATE_STATUS
        );
        let packets = broadcast.packets_for(100);
        let first_raw = PacketReader::from_frame(&packets[0]).expect("1041 frame");
        assert_eq!(
            first_raw.packet_type,
            odmo_protocol::opcode::game::PARTNER_SWITCH_RESPONSE
        );
        let mut reader = PacketReader::new(first_raw.payload.clone());
        let _handle = reader.read_u32().expect("handle");
        assert_eq!(reader.read_i32().expect("prev"), 31_001);
        assert_eq!(reader.read_u8().expect("slot"), 1);
        let switched_type = reader.read_i32().expect("new_type");
        assert_eq!(switched_type, 31_002);
        let _lv = reader.read_u8().expect("lv");
        let name = reader.read_modern_utf8_string().expect("name");
        let after_name = 16 + name.len();
        let buff_cnt = u16::from_le_bytes([
            first_raw.payload[after_name + 22],
            first_raw.payload[after_name + 23],
        ]);
        assert_eq!(
            first_raw.payload.len(),
            after_name + 24 + usize::from(buff_cnt) * 12 + 144
        );

        let _second = app
            .handle_request(&mut session, GameRequest::PartnerSwitch { slot: 1 }).await
            .expect("second switch back");
        let packets2 = broadcast.packets_for(100);
        let second_switch_frame = packets2
            .iter()
            .skip(1)
            .find(|frame| {
                PacketReader::from_frame(frame)
                    .map(|p| p.packet_type == odmo_protocol::opcode::game::PARTNER_SWITCH_RESPONSE)
                    .unwrap_or(false)
            })
            .expect("second 1041 broadcast");
        let second_raw = PacketReader::from_frame(second_switch_frame).expect("frame");
        let mut reader2 = PacketReader::new(second_raw.payload);
        let _ = reader2.read_u32().expect("handle");
        assert_eq!(reader2.read_i32().expect("prev"), 31_002);
        assert_eq!(reader2.read_u8().expect("slot"), 1);
        assert_eq!(reader2.read_i32().expect("restored_type"), 31_001);
    }

    #[tokio::test]
    async fn hatch_finish_emits_28_byte_evounits_and_maps_egg_species() {
        let mut repo = InMemoryCharacterRepository::demo();
        repo.evolution_assets.push(odmo_types::EvolutionAsset {
            base_type: 31_049,
            lines: vec![
                odmo_types::EvolutionLineAsset {
                    type_id: 31_049,
                    enabled: 1,
                    unlock_level: 1,
                    ..odmo_types::EvolutionLineAsset::default()
                },
                odmo_types::EvolutionLineAsset {
                    type_id: 41_058,
                    enabled: 1,
                    unlock_level: 11,
                    ..odmo_types::EvolutionLineAsset::default()
                },
            ],
        });
        let mut inv = repo.character_by_id(100).await.unwrap().unwrap().inventory;
        if inv.items.len() < 15 {
            inv.items.resize(15, ItemRecord::default());
        }
        inv.items[12] = ItemRecord::new(7001, 1);
        repo.update_inventory(100, inv).await.unwrap();
        let repo = Arc::new(repo);
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("hatch-finish-28b"),
            },
            repo.clone(),
        ).await;
        let mut session = GameSession::new(1);
        session.character_id = Some(100);

        app.handle_request(
            &mut session,
            GameRequest::HatchInsertEgg {
                vip: 0,
                inven_slot: 12,
                npc_idx: 91_203,
            },
        ).await
        .expect("insert egg");
        app.handle_request(
            &mut session,
            GameRequest::HatchIncrease {
                vip: 0,
                npc_idx: 91_203,
                data_level: 1,
            },
        ).await
        .expect("increase");
        let frames = app
            .handle_request(
                &mut session,
                GameRequest::HatchFinish {
                    flag: 1,
                    portable_pos: 0,
                    name: "Mercenary".to_string(),
                    npc_idx: 91_203,
                },
            ).await
            .expect("hatch finish");
        let raw = PacketReader::from_frame(&frames[0]).expect("frame");
        assert_eq!(raw.packet_type, odmo_protocol::opcode::game::HATCH_FINISH);
        let mut reader = PacketReader::new(raw.payload);
        // Active=1, Backup=2 -> new slot 3 encodes as Tactics wire slot 2.
        assert_eq!(reader.read_u32().expect("slot"), 2);
        assert_eq!(reader.read_u32().expect("uid"), 0);
        assert_eq!(reader.read_i32().expect("species"), 31_049);
        assert_eq!(reader.read_modern_utf8_string().expect("name"), "Mercenary");
        let _scale = reader.read_i16().expect("scale");
        let _exp = reader.read_u64().expect("exp");
        let _tr = reader.read_u64().expect("tr");
        let _lv = reader.read_u16().expect("lv");
        let _stats = reader.read_bytes(144).expect("stats");
        assert_eq!(reader.read_u8().expect("grade"), 1);
        assert_eq!(reader.read_i32().expect("model"), 31_049);
        let evo_cnt = reader.read_u8().expect("evo_cnt");
        assert_eq!(evo_cnt, 2);
        let _evos = reader.read_bytes(usize::from(evo_cnt) * 28).expect("28B units");
        let _clone = reader.read_u16().expect("clone");
        let _e1 = reader.read_bytes(14).expect("ench1");
        let _e2 = reader.read_bytes(14).expect("ench2");
        assert_eq!(reader.remaining_len(), 0);
    }

    #[tokio::test]
    async fn digimon_archive_move_and_list_emit_protocol_frames() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("archive-move-list"),
            },
            repo.clone(),
        ).await;
        let mut session = GameSession::new(1);
        session.character_id = Some(100);

        let moved = app
            .handle_request(
                &mut session,
                GameRequest::DigimonArchiveMove {
                    vip: 0,
                    slot1: 1,
                    slot2: 1000,
                    npc_type: 91_204,
                },
            ).await
            .expect("archive move");
        let move_raw = PacketReader::from_frame(&moved[0]).expect("frame");
        assert_eq!(
            move_raw.packet_type,
            odmo_protocol::opcode::game::DIGIMON_ARCHIVE_MOVE
        );
        assert_eq!(move_raw.payload.len(), 12);
        let after_move = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(after_move.partner_slots.len(), 1);
        assert_eq!(after_move.digimon_archive.len(), 1);
        assert_eq!(after_move.digimon_archive[0].archive_slot, 0);
        assert_eq!(after_move.digimon_archive[0].partner.digimon_type, 31_002);

        let listed = app
            .handle_request(
                &mut session,
                GameRequest::DigimonArchiveList {
                    vip: 0,
                    inven_idx: 0,
                    npc_type: 91_204,
                },
            ).await
            .expect("archive list");
        let list_raw = PacketReader::from_frame(&listed[0]).expect("frame");
        assert_eq!(
            list_raw.packet_type,
            odmo_protocol::opcode::game::DIGIMON_ARCHIVE_LIST
        );
        assert_eq!(
            &list_raw.payload[list_raw.payload.len() - 4..],
            &odmo_protocol::game::DIGIMON_ARCHIVE_END_SENTINEL.to_le_bytes()
        );
    }

    #[tokio::test]
    async fn mail_send_list_detail_withdraw_delete_and_expire_roundtrip() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("mail-roundtrip"),
            },
            repo.clone(),
        ).await
        .with_broadcast(broadcast.clone());

        {
            let mut chars = repo.characters.write().expect("repo");
            let sender = chars.get_mut(&100).expect("sender");
            sender.inventory.items[0] = odmo_types::ItemRecord::new(5101, 5);
            sender.inventory.bits = 10_000;
            sender.inventory_bits = 10_000;
            let recipient = chars.get_mut(&200).expect("recipient");
            recipient.inventory.size = 30;
            recipient.inventory.bits = 500;
            recipient.inventory_bits = 500;
        }

        let mut sender_session = GameSession::new(1);
        sender_session.character_id = Some(100);
        let send_frames = app
            .handle_request(
                &mut sender_session,
                GameRequest::MailSend {
                    recipient: "Matt".to_string(),
                    title: "Gift".to_string(),
                    body: "Take this item and bits.".to_string(),
                    money: 1_500,
                    items: vec![(5101, 0, 2)],
                },
            ).await
            .expect("mail send");
        assert!(send_frames.len() >= 2);
        let send_reader = PacketReader::from_frame(&send_frames[0]).expect("send frame");
        assert_eq!(send_reader.packet_type, odmo_protocol::opcode::game::RES_MAIL_SEND);
        let mut payload = PacketReader::new(send_reader.payload);
        assert_eq!(payload.read_u32().unwrap(), 0);
        assert_eq!(payload.read_u64().unwrap(), 8_500);
        assert_eq!(payload.read_u16().unwrap(), 1);
        assert_eq!(payload.read_u32().unwrap(), 5101);

        let sender_after = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(sender_after.inventory_bits, 8_500);
        assert_eq!(sender_after.inventory.items[0].amount, 3);

        let pushed = frames_of_type(&broadcast, 200, odmo_protocol::opcode::game::NTF_MAIL_RECV);
        assert_eq!(pushed.len(), 1, "online recipient receives live 16049 push");

        let mut recipient_session = GameSession::new(2);
        recipient_session.character_id = Some(200);
        let list_frames = app
            .handle_request(&mut recipient_session, GameRequest::MailList).await
            .expect("mail list");
        let list_raw = PacketReader::from_frame(&list_frames[0]).expect("list frame");
        assert_eq!(list_raw.packet_type, odmo_protocol::opcode::game::RES_MAIL_LIST);
        assert_eq!(*list_raw.payload.last().unwrap(), 1u8, "update_view = 1");
        let mut lr = PacketReader::new(list_raw.payload);
        assert_eq!(lr.read_u32().unwrap(), 0);
        assert_eq!(lr.read_u16().unwrap(), 1);
        let mail_id = lr.read_u64().unwrap();
        assert_eq!(lr.read_u16().unwrap(), odmo_types::MAIL_TYPE_PLAYER);
        assert_eq!(lr.read_u8().unwrap(), 0); // unread
        assert_eq!(lr.read_u8().unwrap(), 1); // has attachments
        assert_eq!(lr.read_u8().unwrap(), 1); // has items

        let detail_frames = app
            .handle_request(&mut recipient_session, GameRequest::MailDetail { mail_id }).await
            .expect("mail detail");
        let detail_raw = PacketReader::from_frame(&detail_frames[0]).expect("detail frame");
        assert_eq!(detail_raw.packet_type, odmo_protocol::opcode::game::RES_MAIL_DETAIL);
        let mut dr = PacketReader::new(detail_raw.payload);
        assert_eq!(dr.read_u32().unwrap(), 0);
        assert_eq!(dr.read_u64().unwrap(), mail_id);
        assert_eq!(dr.read_u16().unwrap(), odmo_types::MAIL_TYPE_PLAYER);
        assert_eq!(dr.read_modern_utf8_string().unwrap(), "Take this item and bits.");
        assert_eq!(dr.read_u64().unwrap(), 1_500);
        assert_eq!(dr.read_u16().unwrap(), 1);
        assert!(repo.mail_by_id(200, mail_id).await.unwrap().unwrap().is_read);

        // Delete is refused while attachments remain unclaimed.
        let denied_del = app
            .handle_request(
                &mut recipient_session,
                GameRequest::MailDelete {
                    mail_ids: vec![mail_id],
                },
            ).await
            .expect("delete with unclaimed attachments");
        let del_raw = PacketReader::from_frame(&denied_del[0]).expect("del frame");
        let mut delr = PacketReader::new(del_raw.payload);
        assert_eq!(delr.read_u16().unwrap(), 0, "removed run empty");
        assert_eq!(delr.read_u16().unwrap(), 1, "failed run contains mail");
        assert_eq!(delr.read_u64().unwrap(), mail_id);

        // Withdraw items and bits, then delete succeeds.
        let withdraw_frames = app
            .handle_request(&mut recipient_session, GameRequest::MailWithdraw { mail_id }).await
            .expect("mail withdraw");
        assert_eq!(withdraw_frames.len(), 2);
        let wraw = PacketReader::from_frame(&withdraw_frames[0]).expect("withdraw frame");
        assert_eq!(wraw.packet_type, odmo_protocol::opcode::game::RES_MAIL_WITHDRAW);
        let mut wr = PacketReader::new(wraw.payload);
        assert_eq!(wr.read_u32().unwrap(), 0);
        assert_eq!(wr.read_u64().unwrap(), mail_id);
        assert_eq!(wr.read_u64().unwrap(), 1_500);
        assert_eq!(wr.read_u64().unwrap(), 2_000);
        assert_eq!(wr.read_u16().unwrap(), 1);
        let recipient_after = repo.character_by_id(200).await.unwrap().unwrap();
        assert_eq!(recipient_after.inventory_bits, 2_000);
        assert!(recipient_after
            .inventory
            .items
            .iter()
            .any(|item| item.item_id == 5101 && item.amount == 2));

        let ok_del = app
            .handle_request(
                &mut recipient_session,
                GameRequest::MailDelete {
                    mail_ids: vec![mail_id],
                },
            ).await
            .expect("delete after withdraw");
        let mut ok_delr = PacketReader::new(PacketReader::from_frame(&ok_del[0]).unwrap().payload);
        assert_eq!(ok_delr.read_u16().unwrap(), 1);
        assert_eq!(ok_delr.read_u64().unwrap(), mail_id);
        assert_eq!(ok_delr.read_u16().unwrap(), 0);

        // Seed an expired mail and an unread valid mail -> ComplementarInformation emits 16055 + 16049.
        let expired = repo
            .create_mail(odmo_types::MailRecord {
                id: 0,
                recipient_character_id: 200,
                sender_name: "System".to_string(),
                mail_type: odmo_types::MAIL_TYPE_PLAYER,
                is_read: false,
                has_withdrawn: false,
                title: "Expired".to_string(),
                message: "Gone".to_string(),
                bits: 0,
                items: Vec::new(),
                created_at_unix: 1,
                expires_at_unix: 2,
            })
            .await
            .unwrap();
        let _unread = repo
            .create_mail(odmo_types::MailRecord {
                id: 0,
                recipient_character_id: 200,
                sender_name: "System".to_string(),
                mail_type: odmo_types::MAIL_TYPE_PLAYER,
                is_read: false,
                has_withdrawn: false,
                title: "Pending".to_string(),
                message: "Unread".to_string(),
                bits: 0,
                items: Vec::new(),
                created_at_unix: current_unix_timestamp() as u32,
                expires_at_unix: (current_unix_timestamp() as u32).saturating_add(3600),
            })
            .await
            .unwrap();
        let enter_frames = app
            .handle_request(&mut recipient_session, GameRequest::ComplementarInformation).await
            .expect("enter world mail notifications");
        let opcodes: Vec<i16> = enter_frames
            .iter()
            .filter_map(|f| PacketReader::from_frame(f).ok().map(|r| r.packet_type))
            .collect();
        assert!(opcodes.contains(&odmo_protocol::opcode::game::NOTICE_16055));
        assert!(opcodes.contains(&odmo_protocol::opcode::game::NTF_MAIL_RECV));
        assert!(repo.mail_by_id(200, expired.id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn user_settings_upsert_persists_and_emits_on_enter_world() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("user-settings"),
            },
            repo.clone(),
        ).await;
        let mut session = GameSession::new(1);
        session.character_id = Some(100);

        app.handle_request(
            &mut session,
            GameRequest::UserSettingChange {
                entries: vec![
                    UserSettingEntry {
                        prefix: 10,
                        value: "alpha".to_string(),
                    },
                    UserSettingEntry {
                        prefix: 20,
                        value: "beta".to_string(),
                    },
                ],
            },
        ).await
        .expect("initial settings");
        app.handle_request(
            &mut session,
            GameRequest::UserSettingChange {
                entries: vec![
                    UserSettingEntry {
                        prefix: 10,
                        value: "omega".to_string(),
                    },
                    UserSettingEntry {
                        prefix: 30,
                        value: "gamma".to_string(),
                    },
                ],
            },
        ).await
        .expect("upsert settings");

        let frames = app
            .handle_request(&mut session, GameRequest::ComplementarInformation).await
            .expect("enter world");
        let setting_frame = frames
            .into_iter()
            .find(|f| {
                PacketReader::from_frame(f)
                    .map(|r| r.packet_type == odmo_protocol::opcode::game::USER_SETTING_DATA)
                    .unwrap_or(false)
            })
            .expect("60001 emitted");
        let raw = PacketReader::from_frame(&setting_frame).unwrap();
        let mut reader = PacketReader::new(raw.payload);
        assert_eq!(reader.read_u16().unwrap(), 3);
        assert_eq!(reader.read_u16().unwrap(), 10);
        assert_eq!(reader.read_modern_utf8_string().unwrap(), "omega");
        assert_eq!(reader.read_u16().unwrap(), 20);
        assert_eq!(reader.read_modern_utf8_string().unwrap(), "beta");
        assert_eq!(reader.read_u16().unwrap(), 30);
        assert_eq!(reader.read_modern_utf8_string().unwrap(), "gamma");
    }

    #[tokio::test]
    async fn channel_switch_validates_target_and_emits_map_swap_or_failure() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("channel-switch"),
            },
            repo.clone(),
        ).await;
        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        app.handle_request(&mut session, GameRequest::ComplementarInformation).await
            .expect("enter world");
        assert!(session.registered_map_presence);

        let info_frames = app
            .handle_request(&mut session, GameRequest::ChannelInfo).await
            .expect("channel info query");
        assert_eq!(info_frames.len(), 1);
        let raw_info = PacketReader::from_frame(&info_frames[0]).unwrap();
        assert_eq!(
            raw_info.packet_type,
            odmo_protocol::opcode::game::AVAILABLE_CHANNELS
        );
        assert_eq!(raw_info.payload, vec![0, 1, 1, 1, 2, 1, u8::MAX]);

        let ok_frames = app
            .handle_request(&mut session, GameRequest::ChangeChannel { channel: 1 }).await
            .expect("valid channel switch");
        assert_eq!(ok_frames.len(), 1);
        let raw_ok = PacketReader::from_frame(&ok_frames[0]).unwrap();
        assert_eq!(raw_ok.packet_type, odmo_protocol::opcode::game::WARP_GATE);
        assert!(!session.registered_map_presence);
        assert_eq!(repo.character_by_id(100).await.unwrap().unwrap().channel, 1);

        let confirm_frames = app
            .handle_request(&mut session, GameRequest::ChannelSwitchConfirm).await
            .expect("channel switch confirm");
        assert_eq!(confirm_frames.len(), 1);
        let raw_confirm = PacketReader::from_frame(&confirm_frames[0]).unwrap();
        assert_eq!(
            raw_confirm.packet_type,
            odmo_protocol::opcode::game::CHANNEL_SWITCH_CONFIRM
        );
        assert!(raw_confirm.payload.is_empty());

        let bad_frames = app
            .handle_request(&mut session, GameRequest::ChangeChannel { channel: 9 }).await
            .expect("invalid channel failure packet");
        assert_eq!(bad_frames.len(), 1);
        let raw_bad = PacketReader::from_frame(&bad_frames[0]).unwrap();
        assert_eq!(
            raw_bad.packet_type,
            odmo_protocol::opcode::game::SVR_SELECT_PORTAL_FAILURE
        );
        assert_eq!(repo.character_by_id(100).await.unwrap().unwrap().channel, 1);
    }

    #[tokio::test]
    async fn jump_booster_consumes_item_validates_maps_and_handles_vip() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("jump-booster"),
            },
            repo.clone(),
        ).await;
        {
            let mut chars = repo.characters.write().expect("repo");
            let c = chars.get_mut(&100).expect("char 100");
            c.inventory.items[0] = odmo_types::ItemRecord::new(5005, 2); // Western Booster
            c.membership_seconds = 0;
        }

        let mut session = GameSession::new(1);
        session.character_id = Some(100);

        // Disallowed destination for 5005 -> result 3, item preserved.
        let disallowed = app
            .handle_request(
                &mut session,
                GameRequest::JumpBooster {
                    vip: 0,
                    slot: 0,
                    order: 2100,
                },
            ).await
            .expect("disallowed map");
        let mut r = PacketReader::new(PacketReader::from_frame(&disallowed[0]).unwrap().payload);
        assert_eq!(r.read_u32().unwrap(), 3);
        assert_eq!(repo.character_by_id(100).await.unwrap().unwrap().inventory.items[0].amount, 2);

        // Allowed cross-map jump from 105 to Map 3 -> result 0, LoadInventory, 1709 MapSwap, map_region[3] bit 0 set.
        let cross = app
            .handle_request(
                &mut session,
                GameRequest::JumpBooster {
                    vip: 0,
                    slot: 0,
                    order: 3,
                },
            ).await
            .expect("cross-map jump");
        let cross_ops: Vec<i16> = cross
            .iter()
            .map(|f| PacketReader::from_frame(f).unwrap().packet_type)
            .collect();
        assert_eq!(
            cross_ops,
            vec![
                odmo_protocol::opcode::game::JUMP_BOOSTER,
                odmo_protocol::opcode::game::LOAD_INVENTORY,
                odmo_protocol::opcode::game::WARP_GATE,
            ]
        );
        let mut jr = PacketReader::new(PacketReader::from_frame(&cross[0]).unwrap().payload);
        assert_eq!(jr.read_u32().unwrap(), 0);
        assert_eq!(jr.read_u32().unwrap(), 3);
        assert_eq!(jr.read_i32().unwrap(), 19_981);
        assert_eq!(jr.read_i32().unwrap(), 14_501);
        let ch = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(ch.map_id, 3);
        assert_eq!(ch.inventory.items[0].amount, 1);
        assert_ne!(ch.map_region[3] & 1, 0);

        // Same-map jump to Map 3 emits 1711 LocalMapSwap.
        let same = app
            .handle_request(
                &mut session,
                GameRequest::JumpBooster {
                    vip: 0,
                    slot: 0,
                    order: 3,
                },
            ).await
            .expect("same-map jump");
        let same_ops: Vec<i16> = same
            .iter()
            .map(|f| PacketReader::from_frame(f).unwrap().packet_type)
            .collect();
        assert_eq!(
            same_ops,
            vec![
                odmo_protocol::opcode::game::JUMP_BOOSTER,
                odmo_protocol::opcode::game::LOAD_INVENTORY,
                odmo_protocol::opcode::game::LOCAL_MAP_SWAP,
            ]
        );

        // VIP jump fails when membership_seconds == 0, succeeds when active.
        let vip_denied = app
            .handle_request(
                &mut session,
                GameRequest::JumpBooster {
                    vip: 1,
                    slot: 0,
                    order: 2104,
                },
            ).await
            .expect("vip without membership");
        let mut vdr = PacketReader::new(PacketReader::from_frame(&vip_denied[0]).unwrap().payload);
        assert_eq!(vdr.read_u32().unwrap(), 1);

        repo.characters.write().unwrap().get_mut(&100).unwrap().membership_seconds = 3600;
        let vip_ok = app
            .handle_request(
                &mut session,
                GameRequest::JumpBooster {
                    vip: 1,
                    slot: 0,
                    order: 2104,
                },
            ).await
            .expect("vip active jump");
        let vip_ops: Vec<i16> = vip_ok
            .iter()
            .map(|f| PacketReader::from_frame(f).unwrap().packet_type)
            .collect();
        assert_eq!(
            vip_ops,
            vec![
                odmo_protocol::opcode::game::JUMP_BOOSTER,
                odmo_protocol::opcode::game::WARP_GATE,
            ]
        );
    }

    #[tokio::test]
    async fn guild_persistence_ranks_visibility_and_historic_codes_hold_across_restart() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("guild-persist"),
            },
            repo.clone(),
        ).await
        .with_broadcast(broadcast.clone());

        let mut master = GameSession::new(1);
        master.character_id = Some(100);
        app.handle_request(
            &mut master,
            GameRequest::GuildCreate {
                guild_name: "Knights".to_string(),
                inven_slot: 0,
                npc_id: 0,
            },
        ).await
        .expect("create guild");

        // Class 5 (NewMember) rank label update must succeed and persist.
        app.handle_request(
            &mut master,
            GameRequest::GuildSetTitle {
                authority_class: 5,
                title: "Squire".to_string(),
                duty: "Scout".to_string(),
            },
        ).await
        .expect("set class 5 title");

        app.handle_request(
            &mut master,
            GameRequest::GuildInvite {
                target_name: "Matt".to_string(),
            },
        ).await
        .expect("invite Matt");

        let mut recruit = GameSession::new(2);
        recruit.character_id = Some(200);
        app.handle_request(
            &mut recruit,
            GameRequest::GuildInviteAccept {
                certified_code: 0,
                target_name: String::new(),
            },
        ).await
        .expect("accept invite");

        // Visible peers on map received 2108 authority==0 overhead tag push.
        {
            let visible = broadcast.visible.read().expect("visible");
            assert!(visible.iter().any(|(_, _, _, frame)| {
                PacketReader::from_frame(frame)
                    .map(|r| {
                        r.packet_type == odmo_protocol::opcode::game::GUILD_INVITE_RESPONSE_ACCEPT
                            && r.payload.first() == Some(&0u8)
                    })
                    .unwrap_or(false)
            }));
        }

        // Transfer master rank (1) to Matt -> demotes AdminTamer to 2, writes historic 100, 101, 1.
        app.handle_request(
            &mut master,
            GameRequest::GuildAuthorityMaster {
                target_name: "Matt".to_string(),
            },
        ).await
        .expect("transfer master");

        // Simulate server restart: new GameApplication hydrates from repository.load_guilds().await.
        let restarted = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("guild-restart"),
            },
            repo.clone(),
        ).await;
        let history_frames = restarted
            .handle_request(&mut recruit, GameRequest::GuildHistory).await
            .expect("guild history after restart");
        let hraw = PacketReader::from_frame(&history_frames[0]).unwrap();
        let mut hr = PacketReader::new(hraw.payload);
        let mut decoded_types = Vec::new();
        loop {
            let kind = hr.read_u8().unwrap();
            if kind == 0 {
                break;
            }
            let _ts = hr.read_i32().unwrap();
            let _master_cls = hr.read_u8().unwrap();
            let _master = hr.read_modern_utf8_string().unwrap();
            let _member_cls = hr.read_u8().unwrap();
            let _member = hr.read_modern_utf8_string().unwrap();
            decoded_types.push(kind);
        }
        assert_eq!(decoded_types, vec![100, 101, 1]);
        let stored_guilds = repo.load_guilds().await.unwrap();
        assert_eq!(stored_guilds.len(), 1);
        assert_eq!(
            stored_guilds[0]
                .historic
                .iter()
                .map(|h| h.historic_type)
                .collect::<Vec<_>>(),
            vec![100, 101, 1]
        );
        assert_eq!(
            stored_guilds[0]
                .authorities
                .iter()
                .find(|a| a.class == 5)
                .unwrap()
                .title,
            "Squire"
        );
        assert_eq!(
            stored_guilds[0]
                .members
                .iter()
                .find(|m| m.character_id == 200)
                .unwrap()
                .authority,
            1
        );
        assert_eq!(
            stored_guilds[0]
                .members
                .iter()
                .find(|m| m.character_id == 100)
                .unwrap()
                .authority,
            2
        );
    }

    #[tokio::test]
    async fn region_unlock_1051_updates_319b_map_bitmap() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("region-unlock"),
            },
            repo.clone(),
        ).await;
        repo.update_character_map(100, 105, 39_375, 30_935).await.unwrap();
        let mut session = GameSession::new(1);
        session.character_id = Some(100);

        app.handle_request(&mut session, GameRequest::RegionUnlock { region_idx: 3 }).await
            .expect("valid region bit");
        app.handle_request(&mut session, GameRequest::RegionUnlock { region_idx: 7 }).await
            .expect("out-of-range region bit ignored");

        let ch = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(ch.map_region.len(), 319);
        assert_eq!(ch.map_region[105], 1 << 3);
    }

    #[tokio::test]
    async fn digimon_overclock_validates_partner_and_consumes_catalysts_atomically() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("digimon-overclock"),
            },
            repo.clone(),
        )
        .await;
        let mut ch = repo.character_by_id(100).await.unwrap().unwrap();
        if ch.inventory.items.len() < 2 {
            ch.inventory.items.resize(2, ItemRecord::default());
        }
        ch.inventory.items[0] = ItemRecord::new(90101, 5);
        ch.inventory.items[1] = ItemRecord::new(90102, 1);
        repo.update_inventory(100, ch.inventory.clone())
            .await
            .unwrap();

        let mut session = GameSession::new(2);
        session.character_id = Some(100);

        // Missing partner slot returns result=1 without touching inventory.
        let bad_slot_frames = app
            .handle_request(
                &mut session,
                GameRequest::DigimonOverclock {
                    slot: 99,
                    option_type: 1,
                    mode: 0,
                    catalysts: vec![odmo_protocol::OverclockCatalyst {
                        item_id: 90101,
                        slot_or_kind: 0,
                        count: 2,
                    }],
                },
            )
            .await
            .expect("overclock rejection should encode");
        assert_eq!(bad_slot_frames.len(), 1);
        let raw = PacketReader::from_frame(&bad_slot_frames[0]).unwrap();
        assert_eq!(raw.packet_type, odmo_protocol::opcode::game::DIGIMON_OVERCLOCK);
        assert_eq!(u16::from_le_bytes([raw.payload[0], raw.payload[1]]), 1);
        assert_eq!(repo.character_by_id(100).await.unwrap().unwrap().inventory.items[0].amount, 5);

        // Second catalyst insufficient rolls back first catalyst (zero partial debit).
        let bad_cat_frames = app
            .handle_request(
                &mut session,
                GameRequest::DigimonOverclock {
                    slot: ch.partner_current_slot,
                    option_type: 1,
                    mode: 0,
                    catalysts: vec![
                        odmo_protocol::OverclockCatalyst {
                            item_id: 90101,
                            slot_or_kind: 0,
                            count: 2,
                        },
                        odmo_protocol::OverclockCatalyst {
                            item_id: 90102,
                            slot_or_kind: 1,
                            count: 3,
                        },
                    ],
                },
            )
            .await
            .expect("insufficient catalyst should encode");
        let raw = PacketReader::from_frame(&bad_cat_frames[0]).unwrap();
        assert_eq!(u16::from_le_bytes([raw.payload[0], raw.payload[1]]), 2);
        let after_fail = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(after_fail.inventory.items[0].amount, 5);
        assert_eq!(after_fail.inventory.items[1].amount, 1);

        // Valid request consumes both catalysts and returns updated item rows.
        let ok_frames = app
            .handle_request(
                &mut session,
                GameRequest::DigimonOverclock {
                    slot: ch.partner_current_slot,
                    option_type: 2,
                    mode: 1,
                    catalysts: vec![
                        odmo_protocol::OverclockCatalyst {
                            item_id: 90101,
                            slot_or_kind: 0,
                            count: 2,
                        },
                        odmo_protocol::OverclockCatalyst {
                            item_id: 90102,
                            slot_or_kind: 1,
                            count: 1,
                        },
                    ],
                },
            )
            .await
            .expect("valid overclock should succeed");
        let raw = PacketReader::from_frame(&ok_frames[0]).unwrap();
        assert_eq!(raw.packet_type, odmo_protocol::opcode::game::DIGIMON_OVERCLOCK);
        assert_eq!(u16::from_le_bytes([raw.payload[0], raw.payload[1]]), 0); // result
        assert_eq!(raw.payload[2], ch.partner_current_slot);
        assert_eq!(raw.payload[3], 2);
        assert_eq!(raw.payload[4], 1);
        assert_eq!(
            u32::from_le_bytes([
                raw.payload[5],
                raw.payload[6],
                raw.payload[7],
                raw.payload[8],
            ]),
            3
        ); // total consumed
        assert_eq!(u16::from_le_bytes([raw.payload[9], raw.payload[10]]), 2); // 2 updated item rows

        let after_ok = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(after_ok.inventory.items[0].amount, 3);
        assert_eq!(after_ok.inventory.items[1].item_id, 0);
        assert_eq!(after_ok.inventory.items[1].amount, 0);
    }

    #[tokio::test]
    async fn incubator_lifecycle_and_data_change_persist_and_encode() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("incubator-datachange"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession::new(3);
        session.character_id = Some(100);

        // Facilitate slot 1 with digimon_id=31001, item_id=7701.
        let mut raw = vec![1u8];
        raw.extend_from_slice(&31001u32.to_le_bytes());
        raw.extend_from_slice(&7701u32.to_le_bytes());
        let fac_frames = app
            .handle_request(&mut session, GameRequest::DigimonFacilitation { raw })
            .await
            .expect("facilitation should succeed");
        assert_eq!(fac_frames.len(), 2);
        assert_eq!(
            PacketReader::from_frame(&fac_frames[0]).unwrap().packet_type,
            odmo_protocol::opcode::game::DIGIMON_FACILITATION
        );
        assert_eq!(
            PacketReader::from_frame(&fac_frames[1]).unwrap().packet_type,
            odmo_protocol::opcode::game::DIGIMON_INCUBATER_SLOT_CHANGE
        );

        // IncubaterList reflects persisted slot 1.
        let list_frames = app
            .handle_request(&mut session, GameRequest::DigimonIncubaterList)
            .await
            .expect("list should succeed");
        let list_raw = PacketReader::from_frame(&list_frames[0]).unwrap();
        assert_eq!(
            list_raw.packet_type,
            odmo_protocol::opcode::game::DIGIMON_INCUBATER_LIST
        );
        assert_eq!(
            u32::from_le_bytes([
                list_raw.payload[12],
                list_raw.payload[13],
                list_raw.payload[14],
                list_raw.payload[15],
            ]),
            31001
        );

        // Extraction clears slot 1 and persists.
        let ext_frames = app
            .handle_request(&mut session, GameRequest::DigimonExtraction { slot: 1 })
            .await
            .expect("extraction should succeed");
        assert_eq!(ext_frames.len(), 2);
        assert_eq!(PacketReader::from_frame(&ext_frames[0]).unwrap().payload[0], 0);
        let ch = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(ch.hatch_state.incubator_slots[1].digimon_id, 0);

        // DataChange returns 3242 Window response with status 0 for owned partner.
        let dc_frames = app
            .handle_request(
                &mut session,
                GameRequest::DigimonDataChange {
                    tag: 1,
                    first_flag: ch.partner_current_slot,
                    second_flag: 0,
                    magic: 0x1234,
                },
            )
            .await
            .expect("data change should succeed");
        assert_eq!(dc_frames.len(), 1);
        assert_eq!(
            PacketReader::from_frame(&dc_frames[0]).unwrap().packet_type,
            odmo_protocol::opcode::game::DIGIMON_DATA_CHANGE
        );
    }

    #[tokio::test]
    async fn item_upgrade_and_data_transfer_persist_and_encode() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("item-upgrade-transfer"),
            },
            repo.clone(),
        )
        .await;
        let mut ch = repo.character_by_id(100).await.unwrap().unwrap();
        if ch.inventory.items.len() < 3 {
            ch.inventory.items.resize(3, ItemRecord::default());
        }
        ch.inventory.items[0] = ItemRecord::new(81001, 1);
        ch.inventory.items[1] = ItemRecord::new(81002, 1);
        ch.inventory.items[2] = ItemRecord::new(82001, 3);
        repo.update_inventory(100, ch.inventory.clone())
            .await
            .unwrap();

        let mut session = GameSession::new(4);
        session.character_id = Some(100);

        // Upgrade slot 0 using material in slot 2.
        let up_frames = app
            .handle_request(
                &mut session,
                GameRequest::ItemUpgrade {
                    target_slot: 0,
                    item_id: 81001,
                    aux_a: 2,
                    aux_b: u16::MAX,
                    option_or_guard: 0,
                },
            )
            .await
            .expect("upgrade should succeed");
        let up_raw = PacketReader::from_frame(&up_frames[0]).unwrap();
        assert_eq!(up_raw.packet_type, odmo_protocol::opcode::game::RES_ITEM_UPGRADE);
        assert_eq!(
            u32::from_le_bytes([
                up_raw.payload[0],
                up_raw.payload[1],
                up_raw.payload[2],
                up_raw.payload[3],
            ]),
            0
        );
        let after_up = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(after_up.inventory.items[0].record[7], 1);
        assert_eq!(after_up.inventory.items[2].amount, 2);

        // Transfer upgrade tier from slot 0 to slot 1.
        let tx_frames = app
            .handle_request(
                &mut session,
                GameRequest::ItemUpgradeDataTransfer {
                    src_slot: 0,
                    dst_slot: 1,
                    npc_or_mode: 0,
                },
            )
            .await
            .expect("transfer should succeed");
        let tx_raw = PacketReader::from_frame(&tx_frames[0]).unwrap();
        assert_eq!(
            tx_raw.packet_type,
            odmo_protocol::opcode::game::RES_ITEM_UPGRADE_DATA_TRANSFER
        );
        assert_eq!(
            u32::from_le_bytes([
                tx_raw.payload[0],
                tx_raw.payload[1],
                tx_raw.payload[2],
                tx_raw.payload[3],
            ]),
            0
        );
        let after_tx = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(after_tx.inventory.items[0].record[7], 0);
        assert_eq!(after_tx.inventory.items[1].record[7], 1);
    }

    #[tokio::test]
    async fn party_recruit_lifecycle_make_query_chat_and_withdraw() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("party-recruit"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession::new(5);
        session.character_id = Some(100);

        let make_frames = app
            .handle_request(
                &mut session,
                GameRequest::PartyRecruitMake {
                    purpose: 2,
                    min_level: 10,
                    title: "Raid Run".to_string(),
                    flag: 1,
                    note: "Fast clear".to_string(),
                },
            )
            .await
            .expect("make should succeed");
        assert_eq!(make_frames.len(), 2);
        assert_eq!(
            PacketReader::from_frame(&make_frames[0]).unwrap().packet_type,
            odmo_protocol::opcode::game::PARTY_RECRUIT_MAKE
        );
        assert_eq!(
            PacketReader::from_frame(&make_frames[1]).unwrap().packet_type,
            odmo_protocol::opcode::game::NTF_PARTY_RECRUIT_CREATE
        );

        let list_frames = app
            .handle_request(
                &mut session,
                GameRequest::PartyRecruitQueryList {
                    category: 2,
                    page: 0,
                },
            )
            .await
            .expect("query list should succeed");
        let list_raw = PacketReader::from_frame(&list_frames[0]).unwrap();
        assert_eq!(
            list_raw.packet_type,
            odmo_protocol::opcode::game::PARTY_RECRUIT_QUERY_LIST
        );
        // Count is at payload offset 4..8 (u32 LE) per wire contract.
        assert_eq!(
            u32::from_le_bytes([
                list_raw.payload[4],
                list_raw.payload[5],
                list_raw.payload[6],
                list_raw.payload[7],
            ]),
            1
        );

        let chat_frames = app
            .handle_request(
                &mut session,
                GameRequest::PartyRecruitChat {
                    message: "Ready".to_string(),
                },
            )
            .await
            .expect("chat should succeed");
        assert_eq!(chat_frames.len(), 2);

        let withdraw_frames = app
            .handle_request(&mut session, GameRequest::PartyRecruitWithdraw)
            .await
            .expect("withdraw should succeed");
        assert_eq!(withdraw_frames.len(), 2);

        let list_after = app
            .handle_request(
                &mut session,
                GameRequest::PartyRecruitQueryList {
                    category: 0,
                    page: 0,
                },
            )
            .await
            .expect("query list after withdraw should succeed");
        let after_raw = PacketReader::from_frame(&list_after[0]).unwrap();
        assert_eq!(
            u32::from_le_bytes([
                after_raw.payload[4],
                after_raw.payload[5],
                after_raw.payload[6],
                after_raw.payload[7],
            ]),
            0
        );
    }

    #[tokio::test]
    async fn union_hack_open_and_reward_persist_and_encode() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("union-hack-open"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession::new(6);
        session.character_id = Some(100);

        let open_frames = app
            .handle_request(
                &mut session,
                GameRequest::UnionHackOpen {
                    first: 1,
                    second: 0,
                    third: 5001,
                },
            )
            .await
            .expect("union hack open should succeed");
        let open_raw = PacketReader::from_frame(&open_frames[0]).unwrap();
        assert_eq!(
            open_raw.packet_type,
            odmo_protocol::opcode::game::RES_UNION_HACK_OPEN
        );
        assert_eq!(
            u32::from_le_bytes([
                open_raw.payload[0],
                open_raw.payload[1],
                open_raw.payload[2],
                open_raw.payload[3],
            ]),
            0
        );
        let slots = repo.union_hack_slots(100).await.unwrap();
        assert_eq!(slots[0].part_id, 5001);
        assert_eq!(slots[0].grade, 1);

        let reward_frames = app
            .handle_request(&mut session, GameRequest::UnionHackReward { reward_id: 1 })
            .await
            .expect("union hack reward should succeed");
        let reward_raw = PacketReader::from_frame(&reward_frames[0]).unwrap();
        assert_eq!(
            reward_raw.packet_type,
            odmo_protocol::opcode::game::NOTICE_3172
        );
        assert_eq!(
            u32::from_le_bytes([
                reward_raw.payload[0],
                reward_raw.payload[1],
                reward_raw.payload[2],
                reward_raw.payload[3],
            ]),
            0
        );
    }

    #[tokio::test]
    async fn item_scan_and_dungeon_surrender_persist_and_encode() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("scan-surrender"),
            },
            repo.clone(),
        )
        .await;
        let mut ch = repo.character_by_id(100).await.unwrap().unwrap();
        if ch.inventory.items.is_empty() {
            ch.inventory.items.resize(1, ItemRecord::default());
        }
        ch.inventory.items[0] = ItemRecord::new(60001, 2);
        repo.update_inventory(100, ch.inventory.clone())
            .await
            .unwrap();

        let mut session = GameSession::new(7);
        session.character_id = Some(100);

        let scan_frames = app
            .handle_request(&mut session, GameRequest::ItemScan { item_slot: 0 })
            .await
            .expect("item scan should succeed");
        assert_eq!(scan_frames.len(), 1);
        assert_eq!(
            repo.character_by_id(100).await.unwrap().unwrap().inventory.items[0].amount,
            1
        );

        let surrender_frames = app
            .handle_request(&mut session, GameRequest::DungeonSurrender)
            .await
            .expect("dungeon surrender should depart to lobby");
        assert!(
            surrender_frames
                .iter()
                .any(|f| PacketReader::from_frame(f).unwrap().packet_type == 1709)
        );
        let after = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!((after.map_id, after.x, after.y), (3, 19_981, 14_501));
        assert!(!session.registered_map_presence);
    }

    #[tokio::test]
    async fn digimon_decrease_inchant_and_macro_answer_persist_and_encode() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("decrease-inchant-macro"),
            },
            repo.clone(),
        )
        .await;
        let mut ch = repo.character_by_id(100).await.unwrap().unwrap();
        if ch.inventory.items.is_empty() {
            ch.inventory.items.resize(1, ItemRecord::default());
        }
        ch.inventory.items[0] = ItemRecord::new(71001, 2);
        repo.update_inventory(100, ch.inventory.clone())
            .await
            .unwrap();

        let mut session = GameSession::new(8);
        session.character_id = Some(100);

        let dec_frames = app
            .handle_request(
                &mut session,
                GameRequest::DigimonDecreaseInchant {
                    stat_flag: 1,
                    reset_slot: 0,
                },
            )
            .await
            .expect("decrease inchant should succeed");
        assert_eq!(dec_frames.len(), 2);
        assert_eq!(
            PacketReader::from_frame(&dec_frames[1]).unwrap().packet_type,
            odmo_protocol::opcode::game::DIGIMON_DECREASE_INCHANT
        );
        assert_eq!(
            repo.character_by_id(100).await.unwrap().unwrap().inventory.items[0].amount,
            1
        );

        let macro_frames = app
            .handle_request(
                &mut session,
                GameRequest::MacroAnswer {
                    answer: "1234".to_string(),
                },
            )
            .await
            .expect("macro answer should succeed");
        assert_eq!(macro_frames.len(), 1);
        assert_eq!(
            PacketReader::from_frame(&macro_frames[0]).unwrap().packet_type,
            odmo_protocol::opcode::game::MACRO_SUCCESS
        );
    }

    #[tokio::test]
    async fn tamer_shop_open_and_close_persist_state_and_emit_sync_condition() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("tamer-shop-open-close"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession::new(9);
        session.character_id = Some(100);

        let open_frames = app
            .handle_request(&mut session, GameRequest::TamerShopOpen)
            .await
            .expect("tamer shop open should succeed");
        assert_eq!(open_frames.len(), 1);
        let open_raw = PacketReader::from_frame(&open_frames[0]).unwrap();
        assert_eq!(
            open_raw.packet_type,
            odmo_protocol::opcode::game::SYNC_CONDITION
        );
        assert_eq!(
            i32::from_le_bytes([
                open_raw.payload[4],
                open_raw.payload[5],
                open_raw.payload[6],
                open_raw.payload[7],
            ]),
            4
        );

        let close_frames = app
            .handle_request(&mut session, GameRequest::TamerShopClose)
            .await
            .expect("tamer shop close should succeed");
        assert_eq!(close_frames.len(), 1);
        let close_raw = PacketReader::from_frame(&close_frames[0]).unwrap();
        assert_eq!(
            close_raw.packet_type,
            odmo_protocol::opcode::game::SYNC_CONDITION
        );
        assert_eq!(
            i32::from_le_bytes([
                close_raw.payload[4],
                close_raw.payload[5],
                close_raw.payload[6],
                close_raw.payload[7],
            ]),
            0
        );
    }

    #[tokio::test]
    async fn party_member_disconnect_request_broadcasts_to_party_peers() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("party-member-disconnect-req"),
            },
            repo.clone(),
        )
        .await
        .with_broadcast(broadcast.clone());

        let mut leader_session = GameSession::new(10);
        leader_session.character_id = Some(100);
        let mut peer_session = GameSession::new(11);
        peer_session.character_id = Some(200);

        let _ = app
            .handle_request(
                &mut leader_session,
                GameRequest::PartyInvite {
                    target_name: "Matt".to_string(),
                },
            )
            .await
            .expect("party invite should succeed");
        let _ = app
            .handle_request(
                &mut peer_session,
                GameRequest::PartyInviteResponse {
                    result_type: PARTY_INVITE_ACCEPTED,
                    inviter_name: "AdminTamer".to_string(),
                },
            )
            .await
            .expect("party accept should succeed");

        app.handle_request(&mut peer_session, GameRequest::PartyMemberDisconnect)
            .await
            .expect("party member disconnect should succeed");

        let leader_packets = broadcast.packets_for(100);
        assert!(leader_packets.iter().any(|frame| {
            PacketReader::from_frame(frame)
                .map(|raw| raw.packet_type == odmo_protocol::opcode::game::PARTY_MEMBER_DISCONNECTED)
                .unwrap_or(false)
        }));
    }

    #[tokio::test]
    async fn tamer_shop_buy_rejects_total_cost_overflow_without_debiting_bits() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        repo.update_inventory_bits(100, i64::MAX).await.unwrap();
        repo.update_tamer_shop(
            200,
            vec![odmo_types::ConsignedShopListing {
                listing_id: 1,
                seller_id: 200,
                seller_name: "Matt".to_string(),
                item_id: 66001,
                amount: 4,
                price_per_unit: (i64::MAX / 2) + 1,
                created_at_unix: 1_750_000_000,
            }],
        )
        .await
        .unwrap();

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("tamer-shop-buy-overflow"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession::new(10);
        session.character_id = Some(100);
        session.account_id = Some(1);

        let frames = app
            .handle_request(
                &mut session,
                GameRequest::TamerShopBuy {
                    item_id: 66001,
                    amount: 2,
                },
            )
            .await
            .expect("overflow buy should return failure packet, not error/panic");
        let raw = PacketReader::from_frame(&frames[0]).expect("frame should parse");
        assert_eq!(raw.packet_type, odmo_protocol::opcode::game::TAMER_SHOP_BUY);
        assert_eq!(raw.payload, vec![0]);

        let buyer_after = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(buyer_after.inventory_bits, i64::MAX);
    }

    #[tokio::test]
    async fn cash_shop_buy_rejects_negative_price_without_minting_premium() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        repo.update_currencies(100, 50, 0).await.unwrap();
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("cash-shop-negative-price"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession::new(10);
        session.character_id = Some(100);
        session.account_id = Some(1);

        let frames = app
            .handle_request(
                &mut session,
                GameRequest::CashShopBuy {
                    amount: 1,
                    total_price: -1000,
                    order_id: 1,
                    product_ids: vec![70001],
                },
            )
            .await
            .expect("negative price buy should return failure packet");
        let raw = PacketReader::from_frame(&frames[0]).expect("frame should parse");
        assert_eq!(raw.packet_type, odmo_protocol::opcode::game::CASHSHOP_BUY);
        assert_eq!(&raw.payload[0..4], &31010i32.to_le_bytes());

        let after = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(after.premium, 0);
    }

    #[tokio::test]
    async fn trade_add_item_and_money_reject_duplicate_slot_over_quantity_and_phantom_bits() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        repo.update_inventory_bits(100, 500).await.unwrap();
        let mut inv = repo.character_by_id(100).await.unwrap().unwrap().inventory;
        inv.items[0] = odmo_types::ItemRecord::new(66001, 2);
        repo.update_inventory(100, inv).await.unwrap();

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("trade-exploit-guards"),
            },
            repo.clone(),
        )
        .await
        .with_broadcast(Arc::new(RecordingBroadcast::with_online([100, 200])));
        let mut a = GameSession::new(10);
        a.character_id = Some(100);
        let mut b = GameSession::new(11);
        b.character_id = Some(200);

        let peer = repo.character_by_id(200).await.unwrap().unwrap();
        let peer_handler = peer.general_handler;
        a.viewed_characters.insert(200, peer);
        let _ = app
            .handle_request(&mut a, GameRequest::TradeRequest { target_handler: peer_handler })
            .await
            .unwrap();
        let my_handler = repo.character_by_id(100).await.unwrap().unwrap().general_handler;
        let _ = app
            .handle_request(
                &mut b,
                GameRequest::TradeAccept {
                    accepter_handler: my_handler,
                },
            )
            .await
            .unwrap();

        // Over-quantity (amount 5 > owned 2) and zero-quantity are rejected.
        assert!(
            app.handle_request(&mut a, GameRequest::TradeAddItem { inven_pos: 0, amount: 5 })
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            app.handle_request(&mut a, GameRequest::TradeAddItem { inven_pos: 0, amount: 0 })
                .await
                .unwrap()
                .is_empty()
        );

        // Valid add succeeds once; duplicate add of the same inventory slot is rejected.
        assert!(
            !app.handle_request(&mut a, GameRequest::TradeAddItem { inven_pos: 0, amount: 2 })
                .await
                .unwrap()
                .is_empty()
        );
        assert!(
            app.handle_request(&mut a, GameRequest::TradeAddItem { inven_pos: 0, amount: 1 })
                .await
                .unwrap()
                .is_empty()
        );

        // Phantom money (> 500 bits owned) is rejected.
        assert!(
            app.handle_request(&mut a, GameRequest::TradeAddMoney { amount: 9999 })
                .await
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn party_dismiss_honors_transferred_leader_id_not_slot_zero() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("party-dismiss-auth"),
            },
            repo.clone(),
        )
        .await
        .with_broadcast(broadcast.clone());

        let mut old_leader = GameSession::new(10);
        old_leader.character_id = Some(100);
        let mut new_leader = GameSession::new(11);
        new_leader.character_id = Some(200);

        let _ = app
            .handle_request(
                &mut old_leader,
                GameRequest::PartyInvite {
                    target_name: "Matt".to_string(),
                },
            )
            .await
            .unwrap();
        let _ = app
            .handle_request(
                &mut new_leader,
                GameRequest::PartyInviteResponse {
                    result_type: PARTY_INVITE_ACCEPTED,
                    inviter_name: "AdminTamer".to_string(),
                },
            )
            .await
            .unwrap();

        // Transfer leadership to slot 1 (character 200).
        let _ = app
            .handle_request(
                &mut old_leader,
                GameRequest::PartyChangeMaster { new_leader_slot: 1 },
            )
            .await
            .unwrap();

        // Old leader (still at slot 0) must NOT be able to dismiss the party.
        let _ = app
            .handle_request(&mut old_leader, GameRequest::PartyDismiss)
            .await
            .unwrap();
        assert!(app.party_context_for_member(200).await.is_some());

        // New leader (at slot 1) CAN dismiss the party.
        let _ = app
            .handle_request(&mut new_leader, GameRequest::PartyDismiss)
            .await
            .unwrap();
        assert!(app.party_context_for_member(200).await.is_none());
    }

    #[tokio::test]
    async fn initial_information_rejects_cross_account_character_ticket() {
        let portal_state_dir = unique_test_dir("cross-account-ticket");
        let bridge =
            PortalBridge::from_json(portal_state_dir.clone()).expect("bridge should initialize");
        bridge
            .store_game_session_ticket(&GameSessionTicket {
                token: "12345".to_string(),
                account_id: 1,
                character_id: 200, // owned by account 2 in demo world
            })
            .await
            .expect("ticket should store");

        let app = GameApplication::new(
            GameServiceConfig { portal_state_dir },
            Arc::new(InMemoryCharacterRepository::demo()),
        )
        .await;
        let mut session = GameSession::new(99);
        let err = app
            .handle_request(
                &mut session,
                GameRequest::InitialInformation {
                    account_id: 1,
                    access_code: 12345,
                },
            )
            .await
            .expect_err("cross-account character ticket must be rejected");
        assert!(matches!(err, GameFlowError::MissingSessionTicket(1)));
        assert!(session.character_id.is_none());
    }

    #[tokio::test]
    async fn pre_auth_game_requests_are_rejected_until_initial_information() {
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("pre-auth-isolation"),
            },
            Arc::new(InMemoryCharacterRepository::demo()),
        )
        .await;
        let mut session = GameSession::new(77);

        // Handshake and keep-alive remain allowed pre-auth.
        assert!(
            app.handle_request(&mut session, GameRequest::KeepConnection)
                .await
                .is_ok()
        );

        // Gameplay, chat, social, and economy requests must fail with Unauthenticated.
        let blocked_requests = vec![
            GameRequest::ComplementarInformation,
            GameRequest::PartyInvite {
                target_name: "Matt".to_string(),
            },
            GameRequest::PartyDismiss,
            GameRequest::TradeAddMoney { amount: 100 },
            GameRequest::TamerShopBuy {
                item_id: 66001,
                amount: 1,
            },
        ];
        for req in blocked_requests {
            let err = app
                .handle_request(&mut session, req)
                .await
                .expect_err("pre-auth gameplay request must be rejected");
            assert!(matches!(err, GameFlowError::Unauthenticated));
        }
    }

    #[tokio::test]
    async fn quest_deliver_rejects_duplicate_completion_without_duping_rewards() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("quest-dupe-guard"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession::new(88);
        session.character_id = Some(100);
        session.account_id = Some(1);

        // First completion succeeds and records the completed bit.
        let first = app
            .handle_request(&mut session, GameRequest::QuestDeliver { quest_id: 1001 })
            .await
            .expect("first quest completion should succeed");
        assert!(!first.is_empty());
        let bits_after_first = repo.character_by_id(100).await.unwrap().unwrap().inventory_bits;

        // Second completion of the same quest must fail cleanly without granting rewards again.
        let second = app
            .handle_request(&mut session, GameRequest::QuestDeliver { quest_id: 1001 })
            .await
            .expect("duplicate quest completion should return failure packet");
        assert_eq!(second[0], QuestCompletePacket::failure(1, 1001).encode());
        let bits_after_second = repo.character_by_id(100).await.unwrap().unwrap().inventory_bits;
        assert_eq!(bits_after_second, bits_after_first);
    }

    #[tokio::test]
    async fn season_pass_rewards_reject_non_positive_and_duplicate_claims() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("season-pass-reward-guard"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession::new(89);
        session.character_id = Some(100);
        session.account_id = Some(1);

        // Non-positive mission_id and level must be rejected.
        assert!(
            app.handle_request(
                &mut session,
                GameRequest::SeasonPassMissionReward { mission_id: 0 },
            )
            .await
            .unwrap()
            .is_empty()
        );
        assert!(
            app.handle_request(
                &mut session,
                GameRequest::SeasonPassMissionReward { mission_id: -5 },
            )
            .await
            .unwrap()
            .is_empty()
        );
        assert!(
            app.handle_request(
                &mut session,
                GameRequest::SeasonPassSeasonReward { level: 0 },
            )
            .await
            .unwrap()
            .is_empty()
        );
        assert!(
            app.handle_request(
                &mut session,
                GameRequest::SeasonPassSeasonReward { level: -1 },
            )
            .await
            .unwrap()
            .is_empty()
        );
    }

    #[tokio::test]
    async fn split_item_rejects_same_slot_without_duping_stack() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let mut inv = repo.character_by_id(100).await.unwrap().unwrap().inventory;
        inv.items[0] = odmo_types::ItemRecord::new(66001, 10);
        repo.update_inventory(100, inv).await.unwrap();

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("split-same-slot-guard"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession::new(90);
        session.character_id = Some(100);
        session.account_id = Some(1);

        let frames = app
            .handle_request(
                &mut session,
                GameRequest::SplitItem {
                    origin_slot: 0,
                    destination_slot: 0,
                    amount: 5,
                },
            )
            .await
            .expect("same-slot split should be a clean no-op");
        assert!(frames.is_empty());

        let after = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(after.inventory.items[0].item_id, 66001);
        assert_eq!(after.inventory.items[0].amount, 10);
    }

    #[test]
    fn map_distance_handles_extreme_i32_coordinates_without_overflow_or_zero_wrap() {
        let dist = map_distance(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
        assert!(dist > 6_000_000_000);
        assert_eq!(map_distance(100, 200, 100, 200), 0);
        assert_eq!(map_distance(0, 0, 3, 4), 5);
    }

    #[tokio::test]
    async fn megaphone_mode_zero_requires_owned_item_before_broadcasting() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("megaphone-item-guard"),
            },
            repo,
        )
        .await
        .with_broadcast(broadcast.clone());

        let mut session = GameSession::new(91);
        session.character_id = Some(100);
        session.account_id = Some(1);

        let frames = app
            .handle_request(
                &mut session,
                GameRequest::MegaphoneMessage {
                    mode: 0,
                    item_code: 99999,
                    message: "free global spam".to_string(),
                    item_slot: 0,
                },
            )
            .await
            .expect("missing megaphone item should reject cleanly");
        assert!(frames.is_empty());
        assert!(broadcast.packets_for(200).is_empty());
    }

    #[tokio::test]
    async fn disconnect_cancels_active_trade_and_unblocks_peer() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let broadcast = Arc::new(RecordingBroadcast::with_online([100, 200]));
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("disconnect-trade-cleanup"),
            },
            repo.clone(),
        )
        .await
        .with_broadcast(broadcast.clone());

        let mut a = GameSession::new(10);
        a.character_id = Some(100);
        let mut b = GameSession::new(11);
        b.character_id = Some(200);

        let peer = repo.character_by_id(200).await.unwrap().unwrap();
        let peer_handler = peer.general_handler;
        a.viewed_characters.insert(200, peer);
        let my_handler = repo.character_by_id(100).await.unwrap().unwrap().general_handler;

        let _ = app
            .handle_request(&mut a, GameRequest::TradeRequest { target_handler: peer_handler })
            .await
            .unwrap();
        let _ = app
            .handle_request(&mut b, GameRequest::TradeAccept { accepter_handler: my_handler })
            .await
            .unwrap();
        assert!(app.trade_runtime.read().unwrap().session_by_character.contains_key(&200));

        // Abrupt disconnect of player A must cancel the trade and unblock player B.
        app.handle_disconnect(&a).await.unwrap();
        assert!(!app.trade_runtime.read().unwrap().session_by_character.contains_key(&100));
        assert!(!app.trade_runtime.read().unwrap().session_by_character.contains_key(&200));
    }

    #[tokio::test]
    async fn disconnect_removes_party_recruit_listing_for_leader() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("disconnect-recruit-cleanup"),
            },
            repo,
        )
        .await;
        let mut leader = GameSession::new(10);
        leader.character_id = Some(100);

        let _ = app
            .handle_request(
                &mut leader,
                GameRequest::PartyRecruitMake {
                    title: "Raid".to_string(),
                    purpose: 1,
                    min_level: 1,
                    flag: 0,
                    note: "Raid".to_string(),
                },
            )
            .await
            .unwrap();
        assert!(
            app.party_recruit_runtime
                .read()
                .unwrap()
                .listing_id_for_member(100)
                .is_some()
        );

        app.handle_disconnect(&leader).await.unwrap();
        assert!(
            app.party_recruit_runtime
                .read()
                .unwrap()
                .listing_id_for_member(100)
                .is_none()
        );
    }

    #[tokio::test]
    async fn tamer_shop_buy_rejects_self_purchase_without_duping_bits() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        repo.update_inventory_bits(100, 10_000).await.unwrap();
        repo.update_tamer_shop(
            100,
            vec![odmo_types::ConsignedShopListing {
                listing_id: 1,
                seller_id: 100,
                seller_name: "AdminTamer".to_string(),
                item_id: 66001,
                amount: 2,
                price_per_unit: 5_000,
                created_at_unix: 1_750_000_000,
            }],
        )
        .await
        .unwrap();

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("tamer-shop-self-buy-guard"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession::new(10);
        session.character_id = Some(100);
        session.account_id = Some(1);

        let frames = app
            .handle_request(
                &mut session,
                GameRequest::TamerShopBuy {
                    item_id: 66001,
                    amount: 1,
                },
            )
            .await
            .expect("self-buy should return failure packet");
        let raw = PacketReader::from_frame(&frames[0]).expect("frame should parse");
        assert_eq!(raw.packet_type, odmo_protocol::opcode::game::TAMER_SHOP_BUY);
        assert_eq!(raw.payload, vec![0]);

        let after = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(after.inventory_bits, 10_000);
    }

    #[tokio::test]
    async fn mail_handlers_reject_cross_character_read_withdraw_and_delete() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let saved = repo
            .create_mail(MailRecord {
                id: 0,
                recipient_character_id: 200,
                sender_name: "AdminTamer".to_string(),
                mail_type: MAIL_TYPE_PLAYER,
                is_read: false,
                has_withdrawn: false,
                title: "Gift".to_string(),
                message: "For recipient only".to_string(),
                bits: 5_000,
                items: Vec::new(),
                created_at_unix: 1_750_000_000,
                expires_at_unix: 1_752_592_000,
            })
            .await
            .unwrap();
        repo.update_inventory_bits(100, 1_000).await.unwrap();

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("mail-cross-char-guard"),
            },
            repo.clone(),
        )
        .await;
        let mut attacker = GameSession::new(10);
        attacker.character_id = Some(100);
        attacker.account_id = Some(1);

        let detail_frames = app
            .handle_request(&mut attacker, GameRequest::MailDetail { mail_id: saved.id })
            .await
            .unwrap();
        let detail_raw = PacketReader::from_frame(&detail_frames[0]).unwrap();
        let mut detail_reader = PacketReader::new(detail_raw.payload);
        assert_eq!(detail_reader.read_u32().unwrap(), 1);

        let withdraw_frames = app
            .handle_request(&mut attacker, GameRequest::MailWithdraw { mail_id: saved.id })
            .await
            .unwrap();
        let withdraw_raw = PacketReader::from_frame(&withdraw_frames[0]).unwrap();
        let mut withdraw_reader = PacketReader::new(withdraw_raw.payload);
        assert_eq!(withdraw_reader.read_u32().unwrap(), 1);

        let delete_frames = app
            .handle_request(
                &mut attacker,
                GameRequest::MailDelete {
                    mail_ids: vec![saved.id],
                },
            )
            .await
            .unwrap();
        assert_eq!(delete_frames.len(), 1);

        let attacker_after = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(attacker_after.inventory_bits, 1_000);
        let victim_mail = repo
            .mail_by_id(200, saved.id)
            .await
            .unwrap()
            .expect("victim mail must still exist");
        assert!(!victim_mail.is_read);
        assert!(!victim_mail.has_withdrawn);
        assert_eq!(victim_mail.bits, 5_000);
    }

    #[tokio::test]
    async fn self_trade_party_and_guild_invites_are_rejected() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("self-invite-guards"),
            },
            repo.clone(),
        )
        .await;

        let mut self_char = repo.character_by_id(100).await.unwrap().unwrap();
        self_char.general_handler = 1001;
        let mut session = GameSession::new(10);
        session.character_id = Some(100);
        session.account_id = Some(1);
        session.viewed_characters.insert(100, self_char.clone());

        // Self-trade request must be rejected.
        let trade_frames = app
            .handle_request(
                &mut session,
                GameRequest::TradeRequest {
                    target_handler: 1001,
                },
            )
            .await
            .unwrap();
        let trade_raw = PacketReader::from_frame(&trade_frames[0]).unwrap();
        let mut trade_reader = PacketReader::new(trade_raw.payload);
        assert_eq!(trade_reader.read_u32().unwrap(), 1);
        assert!(app.trade_runtime.read().unwrap().pending_requests.is_empty());

        // Self-party invite must be rejected.
        let party_frames = app
            .handle_request(
                &mut session,
                GameRequest::PartyInvite {
                    target_name: self_char.name.clone(),
                },
            )
            .await
            .unwrap();
        let party_raw = PacketReader::from_frame(&party_frames[0]).unwrap();
        let mut party_reader = PacketReader::new(party_raw.payload);
        assert_eq!(party_reader.read_i32().unwrap(), PARTY_INVITE_OFFLINE);
        assert!(app.party_runtime.read().unwrap().pending_invites.is_empty());

        // Self-guild invite must be rejected.
        {
            let mut runtime = app.guild_runtime.write().unwrap();
            runtime.guild_by_member.insert(100, 77);
            runtime.guilds.insert(
                77,
                GuildRoom {
                    id: 77,
                    name: "TestGuild".to_string(),
                    level: 1,
                    current_experience: 0,
                    notice: String::new(),
                    extra_slots: 0,
                    rank_position: 1,
                    leader_id: 100,
                    authorities: Vec::new(),
                    members: vec![GuildRoomMember {
                        character_id: 100,
                        authority: 1,
                        contribution: 0,
                        name: self_char.name.clone(),
                    }],
                    historic: Vec::new(),
                },
            );
        }
        let guild_frames = app
            .handle_request(
                &mut session,
                GameRequest::GuildInvite {
                    target_name: self_char.name.clone(),
                },
            )
            .await
            .unwrap();
        let guild_raw = PacketReader::from_frame(&guild_frames[0]).unwrap();
        let mut guild_reader = PacketReader::new(guild_raw.payload);
        assert_eq!(guild_reader.read_u32().unwrap(), 1);
        assert!(app.guild_runtime.read().unwrap().pending_invites.is_empty());
    }

    #[tokio::test]
    async fn seal_open_close_and_set_leader_enforce_bounds_and_ownership() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("seal-bounds-ownership"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession::new(10);
        session.character_id = Some(100);
        session.account_id = Some(1);

        let initial_seals = repo.character_by_id(100).await.unwrap().unwrap().seal_list.seals;

        // Non-positive seal_idx must be rejected without mutating seal_list.
        for bad_idx in [0, -1, i16::MIN] {
            let frames = app
                .handle_request(&mut session, GameRequest::SealOpen { seal_idx: bad_idx })
                .await
                .unwrap();
            assert_eq!(frames.len(), 1);
            let close_frames = app
                .handle_request(
                    &mut session,
                    GameRequest::SealClose {
                        seal_idx: bad_idx,
                        value: 0,
                    },
                )
                .await
                .unwrap();
            assert!(close_frames.is_empty());
        }
        let after_bad = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(after_bad.seal_list.seals.len(), initial_seals.len());
        assert!(!after_bad.seal_list.seals.iter().any(|s| s.seal_id <= 0));

        // Setting an unowned or out-of-range seal as leader must be rejected.
        let unowned_frames = app
            .handle_request(&mut session, GameRequest::SealSetLeader { card_code: 42 })
            .await
            .unwrap();
        assert!(unowned_frames.is_empty());
        let overflow_frames = app
            .handle_request(
                &mut session,
                GameRequest::SealSetLeader {
                    card_code: u16::MAX,
                },
            )
            .await
            .unwrap();
        assert!(overflow_frames.is_empty());

        // Opening a valid positive seal allows setting it as leader.
        let open_frames = app
            .handle_request(&mut session, GameRequest::SealOpen { seal_idx: 42 })
            .await
            .unwrap();
        assert_eq!(open_frames.len(), 1);
        let leader_frames = app
            .handle_request(&mut session, GameRequest::SealSetLeader { card_code: 42 })
            .await
            .unwrap();
        assert_eq!(leader_frames.len(), 1);
        let after_ok = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(after_ok.seal_list.seal_leader_id, 42);
    }

    #[tokio::test]
    async fn die_confirm_remove_buff_and_dead_partner_combat_enforce_state_guards() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        {
            let mut guard = repo.characters.write().unwrap();
            let ch = guard.get_mut(&100).unwrap();
            ch.current_hp = 10;
            ch.current_ds = 5;
            ch.partner_current_hp = 10;
            ch.partner_current_ds = 5;
            ch.active_buffs.push(odmo_types::ActiveBuffSnapshot {
                buff_id: u16::MAX,
                buff_class: 0,
                skill_id: 0,
                remaining_seconds: 60,
            });
        }
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("combat-state-guards"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession::new(10);
        session.character_id = Some(100);
        session.account_id = Some(1);

        // DieConfirm while alive must NOT grant free HP/DS restoration.
        let alive_die = app
            .handle_request(
                &mut session,
                GameRequest::DieConfirm {
                    masked_token: 0,
                    account_idx: 1,
                    access_code: 0,
                    net_version: 1,
                },
            )
            .await
            .unwrap();
        assert!(alive_die.is_empty());
        let after_alive = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(after_alive.current_hp, 10);
        assert_eq!(after_alive.current_ds, 5);
        assert_eq!(after_alive.partner_current_hp, 10);
        assert_eq!(after_alive.partner_current_ds, 5);

        // RemoveBuff with out-of-range i32 must NOT clamp to u16::MAX and remove an unrelated buff.
        let bad_buff = app
            .handle_request(&mut session, GameRequest::RemoveBuff { buff_id: i32::MAX })
            .await
            .unwrap();
        assert!(bad_buff.is_empty());
        let neg_buff = app
            .handle_request(&mut session, GameRequest::RemoveBuff { buff_id: -5 })
            .await
            .unwrap();
        assert!(neg_buff.is_empty());
        assert!(
            repo.character_by_id(100)
                .await
                .unwrap()
                .unwrap()
                .active_buffs
                .iter()
                .any(|b| b.buff_id == u16::MAX)
        );

        // Dead partner must not be able to attack or cast skills.
        {
            let mut guard = repo.characters.write().unwrap();
            guard.get_mut(&100).unwrap().partner_current_hp = 0;
        }
        let dead_atk = app
            .handle_request(
                &mut session,
                GameRequest::PartnerAttack {
                    attacker_handler: 0,
                    target_handler: 12345,
                },
            )
            .await
            .unwrap();
        let raw_atk = PacketReader::from_frame(&dead_atk[0]).unwrap();
        assert_eq!(raw_atk.packet_type, odmo_protocol::opcode::game::ATTACK_MISS);
    }

    #[tokio::test]
    async fn spirit_exchange_rejects_active_slot_and_insufficient_bits() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("spirit-exchange-guards"),
            },
            repo.clone(),
        )
        .await;
        let session = GameSession {
            account_id: Some(1),
            character_id: Some(100),
            ..GameSession::new(10)
        };

        // 1. DigimonToSpirit must reject dissolving the currently active partner slot.
        let active_slot = repo
            .character_by_id(100)
            .await
            .unwrap()
            .unwrap()
            .partner_current_slot;
        let active_res = app
            .handle_digimon_to_spirit(&session, active_slot, "admin@odmo.local".to_string(), 90_001)
            .await
            .unwrap();
        assert!(active_res.is_empty());
        assert!(
            repo.character_by_id(100)
                .await
                .unwrap()
                .unwrap()
                .partner_slots
                .iter()
                .any(|p| p.slot == active_slot)
        );

        // 2. SpiritToDigimon must check canonical inventory_bits even if inventory.bits is stale.
        {
            let mut guard = repo.characters.write().unwrap();
            let ch = guard.get_mut(&100).unwrap();
            ch.inventory_bits = 0;
            ch.inventory.bits = 999_999;
        }
        let npcs = repo.extra_evolution_npcs().await.unwrap();
        if let Some((npc_id, model_id)) = npcs.iter().find_map(|npc| {
            npc.recipes
                .iter()
                .find(|r| r.exchange_type == EXTRA_EVOLUTION_ITEM_TO_DIGIMON && r.price > 0)
                .map(|r| (npc.npc_id, r.object_id))
        }) {
            let spirit_res = app
                .handle_spirit_to_digimon(&session, model_id, "TestSpirit".to_string(), npc_id)
                .await
                .unwrap();
            assert!(spirit_res.is_empty());
            assert_eq!(repo.character_by_id(100).await.unwrap().unwrap().inventory_bits, 0);
        }
    }

    #[tokio::test]
    async fn guild_authority_and_hatch_state_enforce_invariants() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("guild-hatch-invariants"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession::new(10);
        session.character_id = Some(100);
        session.account_id = Some(1);

        // 1. Guild leader cannot demote themselves via handle_guild_authority.
        let leader_name = repo.character_by_id(100).await.unwrap().unwrap().name;
        {
            let mut runtime = app.guild_runtime.write().unwrap();
            runtime.guild_by_member.insert(100, 88);
            runtime.guilds.insert(
                88,
                GuildRoom {
                    id: 88,
                    name: "GuardGuild".to_string(),
                    level: 1,
                    current_experience: 0,
                    notice: String::new(),
                    extra_slots: 0,
                    rank_position: 1,
                    leader_id: 100,
                    authorities: Vec::new(),
                    members: vec![GuildRoomMember {
                        character_id: 100,
                        authority: 1,
                        contribution: 0,
                        name: leader_name.clone(),
                    }],
                    historic: Vec::new(),
                },
            );
        }
        let demote_frames = app
            .handle_guild_authority(&session, leader_name, 5)
            .await
            .unwrap();
        assert!(demote_frames.is_empty());
        {
            let runtime = app.guild_runtime.read().unwrap();
            let guild = runtime.guilds.get(&88).unwrap();
            assert_eq!(guild.leader_id, 100);
            assert_eq!(guild.members[0].authority, 1);
        }

        // 2. Hatch backup insert without an inserted egg is a no-op.
        let backup_frames = app.handle_hatch_backup_insert(&session).await.unwrap();
        assert!(backup_frames.is_empty());
        assert!(
            !repo
                .character_by_id(100)
                .await
                .unwrap()
                .unwrap()
                .hatch_state
                .backup_active
        );

        // 3. Hatch insert consumes only 1 egg from a stack, and increase saturates without overflow.
        {
            let mut guard = repo.characters.write().unwrap();
            let ch = guard.get_mut(&100).unwrap();
            ch.inventory.items[0] = odmo_types::ItemRecord::new(7001, 3);
        }
        let insert_frames = app.handle_hatch_insert_egg(&session, 0).await.unwrap();
        assert_eq!(insert_frames.len(), 1);
        let after_insert = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(after_insert.inventory.items[0].amount, 2);
        assert!(after_insert.hatch_state.egg_inserted);

        let inc1 = app.handle_hatch_increase(&session, 1).await.unwrap();
        assert_eq!(inc1.len(), 1);
        let inc_max = app.handle_hatch_increase(&session, i8::MAX).await.unwrap();
        assert_eq!(inc_max.len(), 1);
        assert_eq!(
            repo.character_by_id(100)
                .await
                .unwrap()
                .unwrap()
                .hatch_state
                .increase_level,
            5
        );
    }

    #[tokio::test]
    async fn warp_gate_rejects_wrong_source_map_without_mutating_state() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        {
            let mut guard = repo.characters.write().unwrap();
            let ch = guard.get_mut(&100).unwrap();
            ch.map_id = 105;
            ch.x = 12_000;
            ch.y = 34_000;
            ch.partner_x = 12_050;
            ch.partner_y = 34_050;
        }
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("warp-gate-source-map-guard"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession::new(10);
        session.character_id = Some(100);
        session.account_id = Some(1);
        session.registered_map_presence = true;

        // Portal 3004 belongs to Map 3, not Map 105 — must be rejected with zero mutation.
        let frames = app
            .handle_request(&mut session, GameRequest::WarpGate { portal_id: 3004 })
            .await
            .unwrap();
        assert!(frames.is_empty());
        assert!(session.registered_map_presence);
        let after = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(after.map_id, 105);
        assert_eq!(after.x, 12_000);
        assert_eq!(after.y, 34_000);
        assert_eq!(after.partner_x, 12_050);
        assert_eq!(after.partner_y, 34_050);
    }

    #[tokio::test]
    async fn gm_commands_require_gm_or_admin_access_level_and_preserve_state_on_reject() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        repo.update_inventory_bits(100, 1_000).await.unwrap();
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("gm-command-role-gate"),
            },
            repo.clone(),
        )
        .await;

        // Player account (id = 3 in demo repo) must be rejected with zero state mutation.
        let player_session = GameSession {
            account_id: Some(3),
            character_id: Some(100),
            ..GameSession::new(10)
        };
        let err = app
            .execute_gm_set_money(&player_session, 100, 999_999)
            .await
            .expect_err("Player account must be rejected from GM commands");
        assert!(matches!(err, GameFlowError::InsufficientPrivilege(_)));
        assert_eq!(
            repo.character_by_id(100).await.unwrap().unwrap().inventory_bits,
            1_000
        );

        // GameMaster account (id = 2) and Administrator account (id = 1) must succeed.
        for (account_id, amount) in [(2u64, 50_000i64), (1u64, 75_000i64)] {
            let gm_session = GameSession {
                account_id: Some(account_id),
                character_id: Some(100),
                ..GameSession::new(11)
            };
            let frame = app
                .execute_gm_set_money(&gm_session, 100, amount)
                .await
                .expect("GM/Admin account must be allowed");
            let raw = PacketReader::from_frame(&frame).unwrap();
            assert_eq!(
                raw.packet_type,
                odmo_protocol::opcode::game::MASTER_SET_MONEY
            );
            assert_eq!(
                repo.character_by_id(100).await.unwrap().unwrap().inventory_bits,
                amount
            );
        }
    }

    #[tokio::test]
    async fn other_tamer_detail_info_and_tamer_skill_use_populate_and_validate_state() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        {
            let mut guard = repo.characters.write().unwrap();
            let ch = guard.get_mut(&100).unwrap();
            ch.current_hp = 100;
            ch.current_ds = 25;
            ch.digivice.chipsets.push(odmo_types::DigiviceItemSnapshot {
                item_id: 50_001,
                amount: 1,
                ..Default::default()
            });
        }
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("detail-info-and-tamer-skill"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession {
            account_id: Some(1),
            character_id: Some(100),
            ..GameSession::new(10)
        };
        let handler = repo.character_by_id(100).await.unwrap().unwrap().general_handler;

        // 1. OtherTamerDetailInfo (40001) encodes populated equipment & attributes.
        let detail_frames = app
            .handle_other_tamer_detail_info(&session, handler)
            .await
            .unwrap();
        assert_eq!(detail_frames.len(), 1);
        let detail_raw = PacketReader::from_frame(&detail_frames[0]).unwrap();
        assert_eq!(
            detail_raw.packet_type,
            odmo_protocol::opcode::game::OTHER_TAMER_DETAIL_INFO
        );
        assert!(detail_raw.payload.len() > 200);

        // 2. TamerSkillRequest (1328) rejects skill_idx == 0 and deducts DS on valid cast.
        let zero_frames = app
            .handle_request(
                &mut session,
                GameRequest::TamerSkillRequest {
                    skill_idx: 0,
                    target_uid: 0,
                },
            )
            .await
            .unwrap();
        assert!(zero_frames.is_empty());

        let ok_frames = app
            .handle_request(
                &mut session,
                GameRequest::TamerSkillRequest {
                    skill_idx: 7,
                    target_uid: 0,
                },
            )
            .await
            .unwrap();
        assert_eq!(ok_frames.len(), 2);
        assert_eq!(
            repo.character_by_id(100).await.unwrap().unwrap().current_ds,
            15
        );

        // Insufficient DS rejects without mutating DS further.
        repo.update_tamer_resources(100, 100, 5, 0).await.unwrap();
        let low_ds_frames = app
            .handle_request(
                &mut session,
                GameRequest::TamerSkillRequest {
                    skill_idx: 7,
                    target_uid: 0,
                },
            )
            .await
            .unwrap();
        assert!(low_ds_frames.is_empty());
        assert_eq!(
            repo.character_by_id(100).await.unwrap().unwrap().current_ds,
            5
        );
    }

    #[tokio::test]
    async fn digimon_facilitation_rejects_short_or_empty_payload_with_error_3228() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("facilitation-error-3228"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession {
            account_id: Some(1),
            character_id: Some(100),
            ..GameSession::new(10)
        };

        // Short payload [slot=0, item_slot=0] or zero digimon_id/item_id must return 3228 only.
        for bad_raw in [vec![0u8, 0u8], vec![0u8; 9]] {
            let frames = app
                .handle_request(
                    &mut session,
                    GameRequest::DigimonFacilitation { raw: bad_raw },
                )
                .await
                .unwrap();
            assert_eq!(frames.len(), 1);
            let raw = PacketReader::from_frame(&frames[0]).unwrap();
            assert_eq!(
                raw.packet_type,
                odmo_protocol::opcode::game::DIGIMON_INCUBATER_ERROR
            );
        }
        let after = repo.character_by_id(100).await.unwrap().unwrap();
        assert!(
            after
                .hatch_state
                .incubator_slots
                .iter()
                .all(|slot| slot.digimon_id == 0)
        );
    }

    #[tokio::test]
    async fn item_sockets_and_accessory_identify_reroll_mutate_and_persist() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        {
            let mut guard = repo.characters.write().unwrap();
            let ch = guard.get_mut(&100).unwrap();
            ch.inventory_bits = 500;
            ch.inventory.bits = 500;
            ch.inventory.items[0] = odmo_types::ItemRecord::new(60_001, 1);
            ch.inventory.items[1] = odmo_types::ItemRecord::default();
        }
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("sockets-identify-reroll"),
            },
            repo.clone(),
        )
        .await;
        let session = GameSession {
            account_id: Some(1),
            character_id: Some(100),
            ..GameSession::new(10)
        };

        // Empty slot is rejected.
        assert!(app.handle_item_identify(&session, 1).await.unwrap().is_empty());

        // Identify populates non-zero power & reroll_left=5 in persisted record.
        let id_frames = app.handle_item_identify(&session, 0).await.unwrap();
        assert_eq!(id_frames.len(), 1);
        let after_id = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(after_id.inventory.items[0].record[6], 100);
        assert_eq!(after_id.inventory.items[0].record[7], 5);

        // Reroll decrements reroll_left and mutates stat values.
        let reroll_frames = app.handle_item_reroll(&session, 0).await.unwrap();
        assert_eq!(reroll_frames.len(), 1);
        let after_reroll = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(after_reroll.inventory.items[0].record[7], 4);

        // Socket-in persists chip_item_id and charges 100 bits; duplicate socket-in is rejected.
        let in_frames = app.handle_item_socket_in(&session, 0, 0, 77_001).await.unwrap();
        assert_eq!(in_frames.len(), 1);
        assert!(app.handle_item_socket_in(&session, 0, 0, 77_002).await.unwrap().is_empty());
        assert_eq!(repo.character_by_id(100).await.unwrap().unwrap().inventory_bits, 400);

        // Socket-out clears chip and charges 100 bits; second socket-out on empty socket is rejected.
        let out_frames = app.handle_item_socket_out(&session, 0, 0).await.unwrap();
        assert_eq!(out_frames.len(), 1);
        assert!(app.handle_item_socket_out(&session, 0, 0).await.unwrap().is_empty());
        assert_eq!(repo.character_by_id(100).await.unwrap().unwrap().inventory_bits, 300);

        // Socket-identify returns non-zero power and charges 100 bits.
        let sock_id = app.handle_item_socket_identify(&session, 0).await.unwrap();
        assert_eq!(sock_id.len(), 1);
        assert_eq!(repo.character_by_id(100).await.unwrap().unwrap().inventory_bits, 200);
    }

    #[tokio::test]
    async fn rare_machine_run_consumes_ticket_grants_reward_and_rejects_empty_slot() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        {
            let mut guard = repo.characters.write().unwrap();
            let ch = guard.get_mut(&100).unwrap();
            ch.inventory.items[0] = odmo_types::ItemRecord::new(66_010, 2);
            ch.inventory.items[1] = odmo_types::ItemRecord::default();
        }
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("rare-machine-gotcha"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession {
            account_id: Some(1),
            character_id: Some(100),
            ..GameSession::new(10)
        };

        // Empty ticket slot returns failure (result=1) without mutating inventory.
        let fail_frames = app
            .handle_request(
                &mut session,
                GameRequest::RareMachineRun {
                    npc_idx: 90_001,
                    inven_idx: 1,
                    reset_count: 0,
                },
            )
            .await
            .unwrap();
        assert_eq!(fail_frames.len(), 1);
        let fail_raw = PacketReader::from_frame(&fail_frames[0]).unwrap();
        assert_eq!(
            fail_raw.packet_type,
            odmo_protocol::opcode::game::RES_GOTCHA_MACHINE_ITEM
        );
        let mut fail_reader = PacketReader::new(fail_raw.payload);
        assert_eq!(fail_reader.read_u32().unwrap(), 1);

        // Valid ticket slot consumes 1 ticket and grants a reward item.
        let ok_frames = app
            .handle_request(
                &mut session,
                GameRequest::RareMachineRun {
                    npc_idx: 90_001,
                    inven_idx: 0,
                    reset_count: 0,
                },
            )
            .await
            .unwrap();
        assert_eq!(ok_frames.len(), 2);
        let ok_raw = PacketReader::from_frame(&ok_frames[0]).unwrap();
        assert_eq!(
            ok_raw.packet_type,
            odmo_protocol::opcode::game::RES_GOTCHA_MACHINE_ITEM
        );
        let mut ok_reader = PacketReader::new(ok_raw.payload);
        assert_eq!(ok_reader.read_u32().unwrap(), 0);
        let after = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(after.inventory.items[0].amount, 1);
    }

    #[tokio::test]
    async fn macro_protector_and_tamer_summon_require_valid_answer_and_consent() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        {
            let mut guard = repo.characters.write().unwrap();
            let summoner = guard.get_mut(&100).unwrap();
            summoner.map_id = 3;
            summoner.x = 18_000;
            summoner.y = 14_000;
            let target = guard.get_mut(&200).unwrap();
            target.map_id = 105;
            target.x = 40_000;
            target.y = 30_000;
        }
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("macro-and-summon-guards"),
            },
            repo.clone(),
        )
        .await;
        let mut summoner_session = GameSession {
            account_id: Some(1),
            character_id: Some(100),
            ..GameSession::new(10)
        };
        let mut target_session = GameSession {
            account_id: Some(2),
            character_id: Some(200),
            ..GameSession::new(11)
        };

        // 1. MacroQuestion arms a challenge; empty or wrong MacroAnswer is rejected, matching succeeds.
        app.handle_request(
            &mut summoner_session,
            GameRequest::MacroQuestion {
                target_name: "AdminTamer".to_string(),
            },
        )
        .await
        .unwrap();
        assert!(
            app.handle_request(
                &mut summoner_session,
                GameRequest::MacroAnswer {
                    answer: "9999".to_string(),
                },
            )
            .await
            .unwrap()
            .is_empty()
        );
        let ok_macro = app
            .handle_request(
                &mut summoner_session,
                GameRequest::MacroAnswer {
                    answer: "1234".to_string(),
                },
            )
            .await
            .unwrap();
        assert_eq!(ok_macro.len(), 1);

        // 2. TamerSummon ByName queues an invite without blindly teleporting target.
        let target_name = repo.character_by_id(200).await.unwrap().unwrap().name;
        app.handle_request(
            &mut summoner_session,
            GameRequest::TamerSummon(TamerSummonRequest::ByName {
                target_name,
                skill_index: 1,
            }),
        )
        .await
        .unwrap();
        assert_eq!(repo.character_by_id(200).await.unwrap().unwrap().map_id, 105);

        // 3. Target Accept consumes the invite and teleports cleanly to summoner's map.
        let accept_frames = app
            .handle_request(
                &mut target_session,
                GameRequest::TamerSummon(TamerSummonRequest::Accept {
                    case: 2,
                    value: 1,
                }),
            )
            .await
            .unwrap();
        assert_eq!(accept_frames.len(), 1);
        assert_eq!(repo.character_by_id(200).await.unwrap().unwrap().map_id, 3);
    }

    #[tokio::test]
    async fn daily_check_tracks_claims_grants_item_and_rejects_duplicate_claim() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("daily-check-and-event-queue"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession {
            account_id: Some(1),
            character_id: Some(100),
            ..GameSession::new(10)
        };

        // First claim succeeds (result=1) and grants reward item 66001.
        let first = app
            .handle_request(
                &mut session,
                GameRequest::DailyCheckEventRequest { event_no: 1 },
            )
            .await
            .unwrap();
        assert_eq!(first.len(), 2);
        let first_raw = PacketReader::from_frame(&first[0]).unwrap();
        let mut first_reader = PacketReader::new(first_raw.payload);
        assert_eq!(first_reader.read_u32().unwrap(), 1);

        // Second claim for same event_no is rejected (result=0) without extra item grant.
        let second = app
            .handle_request(
                &mut session,
                GameRequest::DailyCheckEventRequest { event_no: 1 },
            )
            .await
            .unwrap();
        assert_eq!(second.len(), 1);
        let second_raw = PacketReader::from_frame(&second[0]).unwrap();
        let mut second_reader = PacketReader::new(second_raw.payload);
        assert_eq!(second_reader.read_u32().unwrap(), 0);

        // Event queue join deduplicates character membership.
        app.handle_request(&mut session, GameRequest::JoinEventQueue { event_id: 7 })
            .await
            .unwrap();
        app.handle_request(&mut session, GameRequest::JoinEventQueue { event_id: 7 })
            .await
            .unwrap();
        assert_eq!(
            app.event_queue_members
                .read()
                .unwrap()
                .get(&7)
                .map(Vec::len),
            Some(1)
        );
    }

    #[tokio::test]
    async fn skill_cooldowns_buff_expiry_and_passive_regen_enforce_limits() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        {
            let mut guard = repo.characters.write().unwrap();
            let ch = guard.get_mut(&100).unwrap();
            ch.hp = 200;
            ch.current_hp = 190;
            ch.ds = 100;
            ch.current_ds = 95;
            ch.active_buffs = vec![
                odmo_types::ActiveBuffSnapshot {
                    buff_id: 501,
                    buff_class: 0,
                    skill_id: 1,
                    remaining_seconds: 10,
                },
                odmo_types::ActiveBuffSnapshot {
                    buff_id: 502,
                    buff_class: 0,
                    skill_id: 2,
                    remaining_seconds: 60,
                },
            ];
        }
        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: unique_test_dir("cooldowns-buffs-regen"),
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession {
            account_id: Some(1),
            character_id: Some(100),
            ..GameSession::new(10)
        };

        // 1. Casting skill 9 succeeds and sets an active cooldown; immediate recast is rejected.
        let first_cast = app
            .handle_request(
                &mut session,
                GameRequest::TamerSkillRequest {
                    skill_idx: 9,
                    target_uid: 0,
                },
            )
            .await
            .unwrap();
        assert_eq!(first_cast.len(), 2);
        let second_cast = app
            .handle_request(
                &mut session,
                GameRequest::TamerSkillRequest {
                    skill_idx: 9,
                    target_uid: 0,
                },
            )
            .await
            .unwrap();
        assert!(second_cast.is_empty());
        assert_eq!(
            app.active_skill_cooldowns(100, current_unix_timestamp() as i32)
                .len(),
            1
        );

        // 2. Ticking 15 seconds expires buff 501 (4002), retains buff 502, and caps HP/DS regen at max.
        let tick_frames = app.tick_character_buffs_and_regen(100, 15).await.unwrap();
        assert_eq!(tick_frames.len(), 2);
        assert_eq!(
            PacketReader::from_frame(&tick_frames[0]).unwrap().packet_type,
            4002
        );
        let after = repo.character_by_id(100).await.unwrap().unwrap();
        assert_eq!(after.active_buffs.len(), 1);
        assert_eq!(after.active_buffs[0].buff_id, 502);
        assert_eq!(after.current_hp, 200);
        assert_eq!(after.current_ds, 100);
    }
}
