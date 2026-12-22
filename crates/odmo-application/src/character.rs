use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, RwLock},
    time::{SystemTime, UNIX_EPOCH},
};

use thiserror::Error;

use odmo_protocol::character::{
    AvailableNamePacket, CharacterConnectionPacket, CharacterCreatedPacket,
    CharacterCreationFailedPacket, CharacterCreationFailure, CharacterDeletedPacket,
    CharacterListPacket, CharacterRequest, ConnectGameServerInfoPacket, ConnectGameServerPacket,
    DeleteCharacterResult,
};
use odmo_types::{
    Account, AccountId, CharacterSummary, DEFAULT_START_MAP_ID, DEFAULT_START_X, DEFAULT_START_Y,
    GameServerTarget, GameSessionTicket,
};

use crate::portal::PortalBridge;

const HANDSHAKE_DEGREE: i16 = 32321;
const HANDSHAKE_STAMP_MASK: u32 = 0xFFFF;

#[derive(Debug, Clone)]
pub struct CharacterServiceConfig {
    pub game_server: GameServerTarget,
    pub portal_state_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountWarehouseClaimOutcome {
    EmptyOrInvalid,
    InventoryFull,
    Claimed {
        inventory_slot: usize,
        item: odmo_types::ItemRecord,
    },
}

#[derive(Debug, Clone)]
pub struct CharacterSession {
    pub handshake_seed: i16,
    pub account_id: Option<AccountId>,
    /// The access code this client presented; the game session ticket is issued for it.
    pub access_code: Option<u32>,
    pub selected_character_id: Option<u64>,
}

impl CharacterSession {
    pub fn new(handshake_seed: i16) -> Self {
        Self {
            handshake_seed,
            account_id: None,
            access_code: None,
            selected_character_id: None,
        }
    }
}

#[async_trait::async_trait]
pub trait CharacterRepository: Send + Sync {
    async fn list_characters_by_account(
        &self,
        account_id: AccountId,
    ) -> anyhow::Result<Vec<CharacterSummary>>;
    async fn character_by_slot(
        &self,
        account_id: AccountId,
        slot: u8,
    ) -> anyhow::Result<Option<CharacterSummary>>;
    async fn character_by_id(&self, character_id: u64) -> anyhow::Result<Option<CharacterSummary>>;
    /// Read the committed character at the boundary between selection and game services.
    async fn character_for_game_entry(
        &self,
        character_id: u64,
    ) -> anyhow::Result<Option<CharacterSummary>> {
        self.character_by_id(character_id).await
    }
    async fn character_by_name(&self, name: &str) -> anyhow::Result<Option<CharacterSummary>>;
    async fn is_name_available(&self, name: &str) -> anyhow::Result<bool>;
    async fn create_character(
        &self,
        account_id: AccountId,
        slot: u8,
        tamer_name: String,
        tamer_model: i32,
        partner_name: String,
        partner_model: i32,
    ) -> anyhow::Result<CharacterSummary>;
    async fn delete_character(&self, account_id: AccountId, slot: u8) -> anyhow::Result<bool>;
    async fn update_character_position(
        &self,
        character_id: u64,
        x: i32,
        y: i32,
        z: f32,
    ) -> anyhow::Result<()>;
    async fn update_partner_position(
        &self,
        character_id: u64,
        x: i32,
        y: i32,
        z: f32,
    ) -> anyhow::Result<()>;
    async fn switch_partner(
        &self,
        character_id: u64,
        slot: u8,
    ) -> anyhow::Result<Option<CharacterSummary>>;
    async fn update_character_map(
        &self,
        character_id: u64,
        map_id: i16,
        x: i32,
        y: i32,
    ) -> anyhow::Result<()>;
    /// Returns the committed location snapshot so callers need no second read after mutation.
    async fn transition_character_map(
        &self,
        character_id: u64,
        map_id: i16,
        x: i32,
        y: i32,
    ) -> anyhow::Result<CharacterSummary>;
    async fn transition_character_channel(
        &self,
        character_id: u64,
        channel: u8,
    ) -> anyhow::Result<CharacterSummary>;
    async fn transition_character_jump_booster(
        &self,
        character_id: u64,
        request: crate::map_departure::JumpBoosterRequest,
    ) -> anyhow::Result<crate::map_departure::JumpBoosterCommit>;
    async fn update_character_channel(&self, _character_id: u64, _channel: u8) -> anyhow::Result<()> {
        Ok(())
    }
    async fn world_boss_respawns(
        &self,
        _map_id: i16,
        _channel: u8,
    ) -> anyhow::Result<Vec<odmo_types::WorldBossRespawnEntry>> {
        Ok(Vec::new())
    }
    async fn upsert_world_boss_respawn(
        &self,
        _entry: odmo_types::WorldBossRespawnEntry,
    ) -> anyhow::Result<()> {
        Ok(())
    }
    async fn update_user_settings(
        &self,
        _character_id: u64,
        _settings: Vec<odmo_types::UserSettingEntry>,
    ) -> anyhow::Result<()> {
        Ok(())
    }
    async fn update_inventory(
        &self,
        character_id: u64,
        inventory: odmo_types::InventorySnapshot,
    ) -> anyhow::Result<()>;
    async fn update_equipment(&self, character_id: u64, equipment: Vec<u8>) -> anyhow::Result<()>;
    async fn update_digivice(
        &self,
        _character_id: u64,
        _digivice: odmo_types::DigiviceSnapshot,
    ) -> anyhow::Result<()> {
        Ok(())
    }
    async fn update_extra_inventory(
        &self,
        character_id: u64,
        extra_inventory: odmo_types::InventorySnapshot,
    ) -> anyhow::Result<()>;
    async fn update_warehouse(
        &self,
        character_id: u64,
        warehouse: odmo_types::InventorySnapshot,
    ) -> anyhow::Result<()>;
    async fn update_account_warehouse(
        &self,
        character_id: u64,
        account_warehouse: odmo_types::InventorySnapshot,
    ) -> anyhow::Result<()>;
    async fn update_character_map_region(
        &self,
        character_id: u64,
        map_id: i16,
        unlocked: bool,
    ) -> anyhow::Result<()>;
    async fn update_character_map_region_bit(
        &self,
        character_id: u64,
        map_id: i16,
        region_idx: u8,
        unlocked: bool,
    ) -> anyhow::Result<()> {
        let _ = region_idx;
        self.update_character_map_region(character_id, map_id, unlocked).await
    }
    async fn update_character_state(&self, character_id: u64, state: u8) -> anyhow::Result<()>;
    async fn update_welcome_flag(&self, account_id: AccountId, welcome: bool) -> anyhow::Result<()>;
    async fn update_partner_type(&self, character_id: u64, new_type: i32) -> anyhow::Result<()>;
    async fn update_partner_roster(
        &self,
        _character_id: u64,
        _partner_current_slot: u8,
        _partner_slots: Vec<odmo_types::PartnerSlotSnapshot>,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    // ---- Extended persistence (Onda completa) -----------------------------

    /// Replace the character's quest progress.
    async fn update_quest_progress(
        &self,
        _character_id: u64,
        _progress: odmo_types::QuestProgressSnapshot,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Replace the character's encyclopedia.
    async fn update_encyclopedia(
        &self,
        _character_id: u64,
        _encyclopedia: odmo_types::EncyclopediaSnapshot,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Replace the character's friend list.
    async fn update_friend_list(
        &self,
        _character_id: u64,
        _friends: Vec<odmo_types::FriendListEntry>,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Replace the character's cash shop history.
    async fn update_cash_shop_history(
        &self,
        _character_id: u64,
        _history: Vec<odmo_types::CashShopHistoryEntry>,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Replace the character's digimon archive (storage of dormant partners).
    async fn update_digimon_archive(
        &self,
        _character_id: u64,
        _archive: Vec<odmo_types::DigimonArchiveEntry>,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Replace the character's hatch state.
    async fn update_hatch_state(
        &self,
        _character_id: u64,
        _state: odmo_types::HatchState,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Set the character's damage skin id.
    async fn update_damage_skin(&self, _character_id: u64, _skin_id: i32) -> anyhow::Result<()> {
        Ok(())
    }

    /// Set the character's currently equipped title.
    async fn update_current_title(&self, _character_id: u64, _title_id: u16) -> anyhow::Result<()> {
        Ok(())
    }

    /// Set the character's owned titles.
    async fn update_owned_titles(&self, _character_id: u64, _owned: Vec<i16>) -> anyhow::Result<()> {
        Ok(())
    }

    /// Set the character's tamer model id.
    async fn update_tamer_model(&self, _character_id: u64, _model_id: i32) -> anyhow::Result<()> {
        Ok(())
    }

    /// Set the character's name.
    async fn update_tamer_name(&self, _character_id: u64, _new_name: &str) -> anyhow::Result<()> {
        Ok(())
    }

    /// Set the character's HP/DS state (current and max).
    async fn update_tamer_resources(
        &self,
        _character_id: u64,
        _current_hp: i32,
        _current_ds: i32,
        _current_xgauge: i32,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Persist the character's XAI gauge and crystal counters together.
    async fn update_tamer_xai_resources(
        &self,
        _character_id: u64,
        _current_xgauge: i32,
        _current_xcrystals: i16,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Replace the character's bits balance.
    async fn update_inventory_bits(&self, _character_id: u64, _bits: i64) -> anyhow::Result<()> {
        Ok(())
    }

    /// Replace the character's premium / silk balances.
    async fn update_currencies(
        &self,
        _character_id: u64,
        _premium: i32,
        _silk: i32,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Replace the character's seal list.
    async fn update_seal_list(
        &self,
        _character_id: u64,
        _seal_list: odmo_types::SealListSnapshot,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Replace the character's active buffs.
    async fn update_active_buffs(
        &self,
        _character_id: u64,
        _buffs: Vec<odmo_types::ActiveBuffSnapshot>,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Replace the character's deck buff id.
    async fn update_deck_buff(&self, _character_id: u64, _deck_buff_id: i32) -> anyhow::Result<()> {
        Ok(())
    }

    /// Replace the character's reward storage.
    async fn update_reward_storage(
        &self,
        _character_id: u64,
        _items: Vec<odmo_types::ItemRecord>,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Replace the character's gift storage.
    async fn update_gift_storage(
        &self,
        _character_id: u64,
        _items: Vec<odmo_types::ItemRecord>,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Atomically claim one item from the account cash warehouse into the first empty inventory slot.
    async fn claim_account_warehouse_item(
        &self,
        _character_id: u64,
        _warehouse_slot: usize,
    ) -> anyhow::Result<AccountWarehouseClaimOutcome> {
        Ok(AccountWarehouseClaimOutcome::EmptyOrInvalid)
    }

    /// Atomically claim one item from gift storage into the first empty inventory slot.
    async fn claim_gift_storage_item(
        &self,
        _character_id: u64,
        _gift_slot: usize,
    ) -> anyhow::Result<bool> {
        Ok(false)
    }

    /// Replace the character's NPC repurchase log.
    async fn update_npc_repurchase_log(
        &self,
        _character_id: u64,
        _items: Vec<odmo_types::ItemRecord>,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Replace the character's tamer-shop listings.
    async fn update_tamer_shop(
        &self,
        _character_id: u64,
        _listings: Vec<odmo_types::ConsignedShopListing>,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Atomically apply the seller side of a consigned tamer-shop purchase:
    /// when the seller holds a listing of `item_id` with at least `amount`
    /// stock, deduct that stock and credit `total_cost` bits to the seller in
    /// one atomic step. Returns false when stock is insufficient or the
    /// listing is gone, so concurrent buyers cannot double-spend one listing.
    /// The fail-closed default keeps a repository that does not override it
    /// from granting a purchase it cannot make atomic.
    async fn consign_buy_from_seller(
        &self,
        _seller_id: u64,
        _item_id: i32,
        _amount: i32,
        _total_cost: i64,
    ) -> anyhow::Result<bool> {
        Ok(false)
    }

    /// Replace the character's season pass state.
    async fn update_season_pass(
        &self,
        _character_id: u64,
        _state: odmo_types::SeasonPassState,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Replace the partner's HP/DS state.
    async fn update_partner_resources(
        &self,
        _character_id: u64,
        _current_hp: i32,
        _current_ds: i32,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Replace the partner's name.
    async fn update_partner_name(&self, _character_id: u64, _new_name: &str) -> anyhow::Result<()> {
        Ok(())
    }

    /// Replace the partner's memory skill at the given slot.
    async fn update_partner_memory_skills(
        &self,
        _character_id: u64,
        _skills: [i32; 4],
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Persist tamer and active partner level and experience totals.
    async fn update_character_experience(
        &self,
        _character_id: u64,
        _tamer_level: u8,
        _tamer_exp: i64,
        _partner_level: u8,
        _partner_exp: i64,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    /// Read the D-Unit (Union hacking tool) slots installed on a character.
    /// Each row represents one unlocked slot. New characters return an empty list.
    async fn union_hack_slots(
        &self,
        _character_id: u64,
    ) -> anyhow::Result<Vec<odmo_types::UnionHackSlotRow>> {
        Ok(Vec::new())
    }

    /// Replace the part installed in a D-Unit slot. Returns `true` if the row
    /// was created/updated, `false` if the slot index is out of range.
    async fn update_union_hack_slot(
        &self,
        _character_id: u64,
        _slot: u8,
        _part_id: i32,
        _grade: i16,
    ) -> anyhow::Result<bool> {
        Ok(false)
    }

    // ---- Cross-character lookups -----------------------------------------

    /// Search by partial name fragment for friend search.
    async fn search_characters_by_name(
        &self,
        _name_fragment: &str,
        _limit: u32,
    ) -> anyhow::Result<Vec<CharacterSummary>> {
        Ok(Vec::new())
    }
}

#[async_trait::async_trait]
pub trait CharacterAccountRepository: Send + Sync {
    async fn account_by_id(&self, account_id: AccountId) -> anyhow::Result<Option<Account>>;
}

#[derive(Clone)]
pub struct CharacterApplication {
    config: CharacterServiceConfig,
    portal_bridge: PortalBridge,
    repository: Arc<dyn CharacterRepository>,
    account_repository: Arc<dyn CharacterAccountRepository>,
    state: Arc<RwLock<CharacterState>>,
}

#[derive(Debug)]
struct CharacterState {
    authorized_accounts: HashSet<AccountId>,
}

impl CharacterApplication {
    pub fn new(
        config: CharacterServiceConfig,
        repository: Arc<dyn CharacterRepository>,
        account_repository: Arc<dyn CharacterAccountRepository>,
    ) -> Self {
        let portal_bridge = PortalBridge::from_json(config.portal_state_dir.clone())
            .expect("portal bridge should initialize");
        Self {
            portal_bridge,
            config,
            repository,
            account_repository,
            state: Arc::new(RwLock::new(CharacterState {
                authorized_accounts: HashSet::new(),
            })),
        }
    }

    pub fn with_portal_bridge(mut self, portal_bridge: PortalBridge) -> Self {
        self.portal_bridge = portal_bridge;
        self
    }

    pub async fn handle_request(
        &self,
        session: &mut CharacterSession,
        request: CharacterRequest,
    ) -> Result<Vec<Vec<u8>>, CharacterFlowError> {
        match request {
            CharacterRequest::Connection { .. } => Ok(vec![
                CharacterConnectionPacket {
                    handshake: session.handshake_seed ^ HANDSHAKE_DEGREE,
                }
                .encode(),
            ]),
            CharacterRequest::KeepConnection => Ok(Vec::new()),
            CharacterRequest::RequestCharacters {
                account_id,
                access_code,
            } => {
                self.authorize_account(account_id, access_code).await?;
                session.account_id = Some(account_id);
                session.access_code = Some(access_code);

                let characters = self
                    .repository
                    .list_characters_by_account(account_id).await
                    .map_err(|error| CharacterFlowError::Storage(error.to_string()))?;

                Ok(vec![CharacterListPacket { characters }.encode()])
            }
            CharacterRequest::CreateCharacter {
                slot,
                tamer_model,
                tamer_name,
                partner_model,
                partner_name,
            } => {
                let account_id = self.require_authorized(session)?;

                if slot >= 4
                    || !is_valid_character_name(&tamer_name)
                    || !is_valid_character_name(&partner_name)
                {
                    return Ok(vec![
                        CharacterCreationFailedPacket {
                            result: CharacterCreationFailure::Generic,
                        }
                        .encode(),
                    ]);
                }

                if !self
                    .repository
                    .is_name_available(&tamer_name).await
                    .map_err(|error| CharacterFlowError::Storage(error.to_string()))?
                {
                    return Ok(vec![
                        CharacterCreationFailedPacket {
                            result: CharacterCreationFailure::ConflictingTamerName,
                        }
                        .encode(),
                    ]);
                }

                let existing = self
                    .repository
                    .list_characters_by_account(account_id).await
                    .map_err(|error| CharacterFlowError::Storage(error.to_string()))?;
                let candidate_slot = if slot < 4 && !existing.iter().any(|c| c.slot == slot) {
                    Some(slot)
                } else {
                    (0_u8..4).find(|candidate| !existing.iter().any(|c| c.slot == *candidate))
                };
                let Some(effective_slot) = candidate_slot else {
                    return Ok(vec![
                        CharacterCreationFailedPacket {
                            result: CharacterCreationFailure::Generic,
                        }
                        .encode(),
                    ]);
                };

                let created = self
                    .repository
                    .create_character(
                        account_id,
                        effective_slot,
                        tamer_name,
                        tamer_model,
                        partner_name,
                        partner_model,
                    ).await
                    .map_err(|error| CharacterFlowError::Storage(error.to_string()))?;

                let handshake = (unix_timestamp() & HANDSHAKE_STAMP_MASK) as i16;
                Ok(vec![
                    CharacterCreatedPacket {
                        character: created,
                        handshake,
                    }
                    .encode(),
                ])
            }
            CharacterRequest::DeleteCharacter { slot, validation } => {
                let account_id = self.require_authorized(session)?;
                let account = self
                    .account_repository
                    .account_by_id(account_id)
                    .await
                    .map_err(|error| CharacterFlowError::Storage(error.to_string()))?
                    .ok_or(CharacterFlowError::Unauthenticated)?;

                let result = if slot >= 4 {
                    DeleteCharacterResult::Error
                } else if !validation.is_empty()
                    && (validation == account.email
                        || account.secondary_password.as_deref() == Some(validation.as_str()))
                {
                    if self
                        .repository
                        .delete_character(account_id, slot).await
                        .map_err(|error| CharacterFlowError::Storage(error.to_string()))?
                    {
                        DeleteCharacterResult::Deleted
                    } else {
                        DeleteCharacterResult::Error
                    }
                } else {
                    DeleteCharacterResult::ValidationFail
                };

                Ok(vec![CharacterDeletedPacket { result }.encode()])
            }
            CharacterRequest::GetCharacterPosition { slot } => {
                let account_id = self.require_authorized(session)?;
                let mut character = self
                    .repository
                    .character_by_slot(account_id, slot).await
                    .map_err(|error| CharacterFlowError::Storage(error.to_string()))?
                    .ok_or(CharacterFlowError::CharacterNotFound(slot))?;

                // Normalize legacy map positions: if character is on map 0 or 1, move to modern spawn.
                if character.map_id <= 1 {
                    character.map_id = DEFAULT_START_MAP_ID;
                    character.x = DEFAULT_START_X;
                    character.y = DEFAULT_START_Y;
                    self.repository
                        .update_character_map(
                            character.id,
                            DEFAULT_START_MAP_ID,
                            DEFAULT_START_X,
                            DEFAULT_START_Y,
                        ).await
                        .map_err(|error| CharacterFlowError::Storage(error.to_string()))?;
                }

                session.selected_character_id = Some(character.id);
                // The game service admits this client only with the same access code.
                let access_code = session
                    .access_code
                    .ok_or(CharacterFlowError::Unauthenticated)?;
                self.portal_bridge
                    .store_game_session_ticket(&GameSessionTicket {
                        token: access_code.to_string(),
                        account_id,
                        character_id: character.id,
                    })
                    .await
                    .map_err(|error| CharacterFlowError::Storage(error.to_string()))?;

                Ok(vec![ConnectGameServerInfoPacket {
                    address: self.config.game_server.address.clone(),
                    port: self.config.game_server.port,
                    map_id: character.map_id,
                }
                .encode()])
            }
            CharacterRequest::ConnectGameServer => {
                self.require_authorized(session)?;
                Ok(vec![ConnectGameServerPacket.encode()])
            }
            CharacterRequest::CheckNameDuplicity { name } => {
                let available = if !is_valid_character_name(&name) {
                    false
                } else {
                    self.repository
                        .is_name_available(&name)
                        .await
                        .map_err(|error| CharacterFlowError::Storage(error.to_string()))?
                };
                Ok(vec![AvailableNamePacket { available }.encode()])
            }
        }
    }

    async fn authorize_account(
        &self,
        account_id: AccountId,
        access_code: u32,
    ) -> Result<(), CharacterFlowError> {
        let Some(ticket) = self
            .portal_bridge
            .consume_transfer_ticket(account_id)
            .await
            .map_err(|_| CharacterFlowError::PortalBridgeUnavailable)?
        else {
            return Err(CharacterFlowError::MissingTransferTicket(account_id));
        };
        // Only the client the account service issued the ticket to knows its code. The
        // ticket is spent either way, so a wrong guess cannot be retried.
        if !crate::portal::access_code_matches(&ticket.token, access_code) {
            return Err(CharacterFlowError::MissingTransferTicket(account_id));
        }

        let mut state = self.write_state();
        state.authorized_accounts.insert(ticket.account_id);
        Ok(())
    }

    fn require_authorized(
        &self,
        session: &CharacterSession,
    ) -> Result<AccountId, CharacterFlowError> {
        let account_id = session
            .account_id
            .ok_or(CharacterFlowError::Unauthenticated)?;
        if !self.read_state().authorized_accounts.contains(&account_id) {
            return Err(CharacterFlowError::MissingTransferTicket(account_id));
        }
        Ok(account_id)
    }

    fn read_state(&self) -> std::sync::RwLockReadGuard<'_, CharacterState> {
        self.state.read().expect("character state poisoned")
    }

    fn write_state(&self) -> std::sync::RwLockWriteGuard<'_, CharacterState> {
        self.state.write().expect("character state poisoned")
    }
}

fn is_valid_character_name(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && trimmed.chars().count() <= 24
        && !trimmed.chars().any(|c| c.is_control())
}

#[derive(Debug)]
pub struct CharacterSessionFactory {
    next_seed: std::sync::atomic::AtomicI16,
}

impl Default for CharacterSessionFactory {
    fn default() -> Self {
        Self::new()
    }
}

impl CharacterSessionFactory {
    pub fn new() -> Self {
        Self {
            next_seed: std::sync::atomic::AtomicI16::new(2_000),
        }
    }

    pub fn create(&self) -> CharacterSession {
        let seed = self
            .next_seed
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        CharacterSession::new(seed)
    }
}

#[derive(Debug, Error)]
pub enum CharacterFlowError {
    #[error("request requires authenticated account")]
    Unauthenticated,
    #[error("missing transfer ticket for account {0}")]
    MissingTransferTicket(AccountId),
    #[error("portal bridge unavailable")]
    PortalBridgeUnavailable,
    #[error("character slot {0} not found")]
    CharacterNotFound(u8),
    #[error("storage error: {0}")]
    Storage(String),
}

fn unix_timestamp() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as u32
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        path::PathBuf,
        sync::{Arc, RwLock},
    };

    use super::*;
    use crate::portal::PortalBridge;
    use odmo_types::{
        AccessLevel, DEFAULT_GM_PARTNER_MODEL_ID, DEFAULT_GM_TAMER_MODEL_ID,
        DEFAULT_PARTNER_MODEL_ID, DEFAULT_TAMER_MODEL_ID, TransferTicket,
    };

    const TEST_SECONDARY_PASSWORD: &str = "4321";

    fn unique_test_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("odmo-{name}-{}", uuid::Uuid::new_v4()))
    }

    #[derive(Debug)]
    struct InMemoryCharacterRepository {
        characters_by_account: RwLock<HashMap<AccountId, Vec<CharacterSummary>>>,
    }

    impl InMemoryCharacterRepository {
        fn demo() -> Self {
            Self {
                characters_by_account: RwLock::new(HashMap::from([
                    (
                        1,
                        vec![CharacterSummary {
                            id: 100,
                            account_id: 1,
                            slot: 0,
                            name: "AdminTamer".to_string(),
                            partner_name: "Agumon".to_string(),
                            general_handler: 11_000,
                            partner_handler: 21_000,
                            model: DEFAULT_TAMER_MODEL_ID,
                            partner_model: DEFAULT_PARTNER_MODEL_ID,
                            ..CharacterSummary::default()
                        }],
                    ),
                    (
                        2,
                        vec![CharacterSummary {
                            id: 200,
                            account_id: 2,
                            slot: 0,
                            name: "GmTamer".to_string(),
                            partner_name: "Gabumon".to_string(),
                            general_handler: 12_000,
                            partner_handler: 22_000,
                            model: DEFAULT_GM_TAMER_MODEL_ID,
                            partner_model: DEFAULT_GM_PARTNER_MODEL_ID,
                            ..CharacterSummary::default()
                        }],
                    ),
                ])),
            }
        }
    }

    #[async_trait::async_trait]
    impl CharacterRepository for InMemoryCharacterRepository {
        async fn list_characters_by_account(
            &self,
            account_id: AccountId,
        ) -> anyhow::Result<Vec<CharacterSummary>> {
            Ok(self
                .characters_by_account
                .read()
                .expect("repo poisoned")
                .get(&account_id)
                .cloned()
                .unwrap_or_default())
        }

        async fn character_by_slot(
            &self,
            account_id: AccountId,
            slot: u8,
        ) -> anyhow::Result<Option<CharacterSummary>> {
            Ok(self
                .characters_by_account
                .read()
                .expect("repo poisoned")
                .get(&account_id)
                .and_then(|characters| characters.iter().find(|character| character.slot == slot))
                .cloned())
        }

        async fn character_by_id(&self, character_id: u64) -> anyhow::Result<Option<CharacterSummary>> {
            Ok(self
                .characters_by_account
                .read()
                .expect("repo poisoned")
                .values()
                .flatten()
                .find(|character| character.id == character_id)
                .cloned())
        }

        async fn character_by_name(&self, name: &str) -> anyhow::Result<Option<CharacterSummary>> {
            Ok(self
                .characters_by_account
                .read()
                .expect("repo poisoned")
                .values()
                .flatten()
                .find(|character| character.name.eq_ignore_ascii_case(name))
                .cloned())
        }

        async fn is_name_available(&self, name: &str) -> anyhow::Result<bool> {
            Ok(!self
                .characters_by_account
                .read()
                .expect("repo poisoned")
                .values()
                .flatten()
                .any(|character| character.name.eq_ignore_ascii_case(name)))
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
            let mut guard = self.characters_by_account.write().expect("repo poisoned");
            let next_id = guard
                .values()
                .flatten()
                .map(|character| character.id)
                .max()
                .unwrap_or(0)
                + 1;
            let character = CharacterSummary {
                id: next_id,
                account_id,
                slot,
                name: tamer_name,
                partner_current_slot: 1,
                partner_current_type: partner_model,
                partner_model,
                partner_name: partner_name.clone(),
                partner_slots: vec![odmo_types::PartnerSlotSnapshot {
                    slot: 1,
                    digimon_type: partner_model,
                    model: partner_model,
                    name: partner_name,
                    ..odmo_types::PartnerSlotSnapshot::default()
                }],
                general_handler: next_id as u32 + 10_000,
                partner_handler: next_id as u32 + 20_000,
                model: tamer_model,
                ..CharacterSummary::default()
            };
            guard.entry(account_id).or_default().push(character.clone());
            Ok(character)
        }

        async fn delete_character(&self, account_id: AccountId, slot: u8) -> anyhow::Result<bool> {
            let mut guard = self.characters_by_account.write().expect("repo poisoned");
            let Some(characters) = guard.get_mut(&account_id) else {
                return Ok(false);
            };
            let original_len = characters.len();
            characters.retain(|character| character.slot != slot);
            Ok(original_len != characters.len())
        }
        async fn update_character_position(
            &self,
            _character_id: u64,
            _x: i32,
            _y: i32,
            _z: f32,
        ) -> anyhow::Result<()> {
            Ok(())
        }
        async fn update_partner_position(
            &self,
            _character_id: u64,
            _x: i32,
            _y: i32,
            _z: f32,
        ) -> anyhow::Result<()> {
            Ok(())
        }
        async fn update_character_map(
            &self,
            _character_id: u64,
            _map_id: i16,
            _x: i32,
            _y: i32,
        ) -> anyhow::Result<()> {
            Ok(())
        }
        async fn update_character_channel(&self, character_id: u64, channel: u8) -> anyhow::Result<()> {
            let mut guard = self.characters_by_account.write().expect("repo poisoned");
            for characters in guard.values_mut() {
                if let Some(character) = characters.iter_mut().find(|c| c.id == character_id) {
                    character.channel = channel;
                    return Ok(());
                }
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
            let mut accounts = self.characters_by_account.write().expect("repo poisoned");
            let character = accounts
                .values_mut()
                .flatten()
                .find(|character| character.id == character_id)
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
            let mut accounts = self.characters_by_account.write().expect("repo poisoned");
            let character = accounts
                .values_mut()
                .flatten()
                .find(|character| character.id == character_id)
                .ok_or_else(|| anyhow::anyhow!("character {character_id} not found"))?;
            crate::map_departure::apply_channel_change(character, channel)?;
            Ok(character.clone())
        }
        async fn transition_character_jump_booster(
            &self,
            character_id: u64,
            request: crate::map_departure::JumpBoosterRequest,
        ) -> anyhow::Result<crate::map_departure::JumpBoosterCommit> {
            let mut accounts = self.characters_by_account.write().expect("repo poisoned");
            let character = accounts
                .values_mut()
                .flatten()
                .find(|character| character.id == character_id)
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
        async fn update_user_settings(
            &self,
            character_id: u64,
            settings: Vec<odmo_types::UserSettingEntry>,
        ) -> anyhow::Result<()> {
            let mut guard = self.characters_by_account.write().expect("repo poisoned");
            for characters in guard.values_mut() {
                if let Some(character) = characters.iter_mut().find(|c| c.id == character_id) {
                    character.user_settings = settings;
                    return Ok(());
                }
            }
            Ok(())
        }
        async fn switch_partner(
            &self,
            character_id: u64,
            slot: u8,
        ) -> anyhow::Result<Option<CharacterSummary>> {
            let mut guard = self.characters_by_account.write().expect("repo poisoned");
            for characters in guard.values_mut() {
                if let Some(character) = characters.iter_mut().find(|c| c.id == character_id) {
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
                    let mut previous = character.partner_slots[current_idx].clone();
                    previous.slot = slot;
                    let mut next = character.partner_slots[target_idx].clone();
                    next.slot = current_slot;
                    character.partner_slots[current_idx] = next.clone();
                    character.partner_slots[target_idx] = previous;
                    character.partner_current_slot = current_slot;
                    character.partner_current_type = next.digimon_type;
                    character.partner_model = next.model;
                    character.partner_name = next.name;
                    character.partner_level = next.level;
                    character.partner_hp = next.hp;
                    character.partner_ds = next.ds;
                    character.partner_current_hp = next.current_hp;
                    character.partner_current_ds = next.current_ds;
                    character.partner_active_buffs = next.active_buffs;
                    return Ok(Some(character.clone()));
                }
            }
            Ok(None)
        }
        async fn update_inventory(
            &self,
            _character_id: u64,
            _inventory: odmo_types::InventorySnapshot,
        ) -> anyhow::Result<()> {
            Ok(())
        }
        async fn update_equipment(&self, _character_id: u64, _equipment: Vec<u8>) -> anyhow::Result<()> {
            Ok(())
        }
        async fn update_extra_inventory(
            &self,
            _character_id: u64,
            _extra_inventory: odmo_types::InventorySnapshot,
        ) -> anyhow::Result<()> {
            Ok(())
        }
        async fn update_warehouse(
            &self,
            _character_id: u64,
            _warehouse: odmo_types::InventorySnapshot,
        ) -> anyhow::Result<()> {
            Ok(())
        }
        async fn update_account_warehouse(
            &self,
            _character_id: u64,
            _account_warehouse: odmo_types::InventorySnapshot,
        ) -> anyhow::Result<()> {
            Ok(())
        }
        async fn update_character_map_region(
            &self,
            _character_id: u64,
            _map_id: i16,
            _unlocked: bool,
        ) -> anyhow::Result<()> {
            Ok(())
        }
        async fn update_character_state(&self, _character_id: u64, _state: u8) -> anyhow::Result<()> {
            Ok(())
        }
        async fn update_welcome_flag(
            &self,
            _account_id: AccountId,
            _welcome: bool,
        ) -> anyhow::Result<()> {
            Ok(())
        }
        async fn update_partner_type(&self, _character_id: u64, _new_type: i32) -> anyhow::Result<()> {
            Ok(())
        }
    }

    #[derive(Debug)]
    struct InMemoryAccountRepository {
        accounts: HashMap<AccountId, Account>,
    }

    impl InMemoryAccountRepository {
        fn demo() -> Self {
            Self {
                accounts: HashMap::from([
                    (
                        1,
                        Account {
                            id: 1,
                            username: "admin".to_string(),
                            password_hash: "admin".to_string(),
                            email: "admin@odmo.local".to_string(),
                            access_level: AccessLevel::Administrator,
                            secondary_password: None,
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
                ]),
            }
        }
    }

    #[async_trait::async_trait]
    impl CharacterAccountRepository for InMemoryAccountRepository {
        async fn account_by_id(&self, account_id: AccountId) -> anyhow::Result<Option<Account>> {
            Ok(self.accounts.get(&account_id).cloned())
        }
    }

    #[tokio::test]
    async fn request_characters_requires_transfer_ticket() {
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: odmo_types::GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7003,
                },
                portal_state_dir: unique_test_dir("character-no-ticket"),
            },
            Arc::new(InMemoryCharacterRepository::demo()),
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = CharacterSession::new(1);
        let error = app
            .handle_request(
                &mut session,
                CharacterRequest::RequestCharacters {
                    account_id: 1,
                    access_code: TEST_ACCESS_CODE,
                },
            ).await
            .expect_err("ticket should be required");
        assert!(matches!(
            error,
            CharacterFlowError::MissingTransferTicket(1)
        ));
    }

    const TEST_ACCESS_CODE: u32 = 4_242;

    #[tokio::test]
    async fn request_characters_with_another_access_code_is_refused() {
        let portal_state_dir = unique_test_dir("character-wrong-code");
        let bridge =
            PortalBridge::from_json(portal_state_dir.clone()).expect("bridge should initialize");
        bridge
            .store_transfer_ticket(&TransferTicket {
                token: TEST_ACCESS_CODE.to_string(),
                account_id: 1,
                server_id: 1,
            }).await
            .expect("ticket should be stored");
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: odmo_types::GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7003,
                },
                portal_state_dir,
            },
            Arc::new(InMemoryCharacterRepository::demo()),
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = CharacterSession::new(1);
        let error = app
            .handle_request(
                &mut session,
                CharacterRequest::RequestCharacters {
                    account_id: 1,
                    access_code: TEST_ACCESS_CODE + 1,
                },
            ).await
            .expect_err("a guessed code is refused");
        assert!(matches!(
            error,
            CharacterFlowError::MissingTransferTicket(1)
        ));
        // The ticket is spent: the right code no longer works either.
        assert!(
            app.handle_request(
                &mut session,
                CharacterRequest::RequestCharacters {
                    account_id: 1,
                    access_code: TEST_ACCESS_CODE,
                },
            ).await
            .is_err()
        );
    }

    #[tokio::test]
    async fn request_characters_consumes_transfer_ticket_and_returns_list() {
        let portal_state_dir = unique_test_dir("character-with-ticket");
        let bridge =
            PortalBridge::from_json(portal_state_dir.clone()).expect("bridge should initialize");
        bridge
            .store_transfer_ticket(&TransferTicket {
                token: TEST_ACCESS_CODE.to_string(),
                account_id: 1,
                server_id: 1,
            }).await
            .expect("ticket should be stored");

        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: odmo_types::GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7003,
                },
                portal_state_dir,
            },
            Arc::new(InMemoryCharacterRepository::demo()),
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = CharacterSession::new(1);
        let responses = app
            .handle_request(
                &mut session,
                CharacterRequest::RequestCharacters {
                    account_id: 1,
                    access_code: TEST_ACCESS_CODE,
                },
            ).await
            .expect("ticketed request should succeed");
        assert_eq!(responses.len(), 1);
    }

    #[tokio::test]
    async fn create_character_returns_created_packet() {
        let portal_state_dir = unique_test_dir("character-create");
        let bridge =
            PortalBridge::from_json(portal_state_dir.clone()).expect("bridge should initialize");
        bridge
            .store_transfer_ticket(&TransferTicket {
                token: TEST_ACCESS_CODE.to_string(),
                account_id: 1,
                server_id: 1,
            }).await
            .expect("ticket should be stored");

        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: odmo_types::GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7003,
                },
                portal_state_dir,
            },
            Arc::new(InMemoryCharacterRepository::demo()),
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = CharacterSession::new(1);
        app.handle_request(
            &mut session,
            CharacterRequest::RequestCharacters {
                account_id: 1,
                access_code: TEST_ACCESS_CODE,
            },
        ).await
        .expect("authorization should succeed");
        let responses = app
            .handle_request(
                &mut session,
                CharacterRequest::CreateCharacter {
                    slot: 1,
                    tamer_model: odmo_types::DEFAULT_ALT_TAMER_MODEL_ID,
                    tamer_name: "NewTamer".to_string(),
                    partner_model: odmo_types::DEFAULT_ALT_PARTNER_MODEL_ID,
                    partner_name: "Patamon".to_string(),
                },
            ).await
            .expect("creation should succeed");
        assert_eq!(responses.len(), 1);
    }

    #[tokio::test]
    async fn create_character_rejects_when_all_four_slots_are_occupied() {
        let portal_state_dir = unique_test_dir("create-char-full-slots");
        let bridge =
            PortalBridge::from_json(portal_state_dir.clone()).expect("bridge should initialize");
        bridge
            .store_transfer_ticket(&TransferTicket {
                token: TEST_ACCESS_CODE.to_string(),
                account_id: 1,
                server_id: 1,
            })
            .await
            .expect("ticket should be stored");

        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: odmo_types::GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7003,
                },
                portal_state_dir,
            },
            repo.clone(),
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = CharacterSession::new(1);
        app.handle_request(
            &mut session,
            CharacterRequest::RequestCharacters {
                account_id: 1,
                access_code: TEST_ACCESS_CODE,
            },
        )
        .await
        .expect("authorization should succeed");

        // Demo account starts with slot 0 occupied; fill slots 1, 2, 3.
        for idx in 1..4u8 {
            let _ = app
                .handle_request(
                    &mut session,
                    CharacterRequest::CreateCharacter {
                        slot: idx,
                        tamer_model: odmo_types::DEFAULT_ALT_TAMER_MODEL_ID,
                        tamer_name: format!("SlotTamer{idx}"),
                        partner_model: odmo_types::DEFAULT_ALT_PARTNER_MODEL_ID,
                        partner_name: format!("Partner{idx}"),
                    },
                )
                .await
                .expect("slot creation should succeed");
        }
        assert_eq!(repo.list_characters_by_account(1).await.unwrap().len(), 4);

        // 5th character must be rejected cleanly with CharacterCreationFailedPacket.
        let responses = app
            .handle_request(
                &mut session,
                CharacterRequest::CreateCharacter {
                    slot: 4,
                    tamer_model: odmo_types::DEFAULT_ALT_TAMER_MODEL_ID,
                    tamer_name: "FifthTamer".to_string(),
                    partner_model: odmo_types::DEFAULT_ALT_PARTNER_MODEL_ID,
                    partner_name: "FifthPartner".to_string(),
                },
            )
            .await
            .expect("full-slot rejection should return failure packet");
        assert_eq!(
            responses[0],
            CharacterCreationFailedPacket {
                result: CharacterCreationFailure::Generic,
            }
            .encode()
        );
        assert_eq!(repo.list_characters_by_account(1).await.unwrap().len(), 4);
    }

    #[tokio::test]
    async fn pre_auth_character_mutations_are_rejected_without_ticket() {
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: odmo_types::GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7003,
                },
                portal_state_dir: unique_test_dir("char-pre-auth-isolation"),
            },
            Arc::new(InMemoryCharacterRepository::demo()),
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = CharacterSession::new(1);

        let blocked = vec![
            CharacterRequest::CreateCharacter {
                slot: 1,
                tamer_model: odmo_types::DEFAULT_ALT_TAMER_MODEL_ID,
                tamer_name: "UnauthTamer".to_string(),
                partner_model: odmo_types::DEFAULT_ALT_PARTNER_MODEL_ID,
                partner_name: "UnauthMon".to_string(),
            },
            CharacterRequest::DeleteCharacter {
                slot: 0,
                validation: "demo@example.com".to_string(),
            },
            CharacterRequest::GetCharacterPosition { slot: 0 },
            CharacterRequest::ConnectGameServer,
        ];
        for req in blocked {
            assert!(matches!(
                app.handle_request(&mut session, req).await,
                Err(CharacterFlowError::Unauthenticated)
            ));
        }
    }

    #[tokio::test]
    async fn create_and_delete_character_reject_oversized_names_empty_validation_and_oob_slots() {
        let portal_state_dir = unique_test_dir("char-sec-guards");
        let bridge =
            PortalBridge::from_json(portal_state_dir.clone()).expect("bridge should initialize");
        bridge
            .store_transfer_ticket(&TransferTicket {
                token: TEST_ACCESS_CODE.to_string(),
                account_id: 1,
                server_id: 1,
            })
            .await
            .expect("ticket should be stored");
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: odmo_types::GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7003,
                },
                portal_state_dir,
            },
            Arc::new(InMemoryCharacterRepository::demo()),
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = CharacterSession::new(7);
        app.handle_request(
            &mut session,
            CharacterRequest::RequestCharacters {
                account_id: 1,
                access_code: TEST_ACCESS_CODE,
            },
        )
        .await
        .expect("authorize session");

        // Oversized tamer name (> 24 chars) and control-char name must be rejected.
        for bad_name in ["A".repeat(25), "Bad\nName".to_string()] {
            let res = app
                .handle_request(
                    &mut session,
                    CharacterRequest::CreateCharacter {
                        slot: 1,
                        tamer_model: 80001,
                        tamer_name: bad_name,
                        partner_model: 31001,
                        partner_name: "Agumon".to_string(),
                    },
                )
                .await
                .unwrap();
            assert_eq!(
                res,
                vec![
                    CharacterCreationFailedPacket {
                        result: CharacterCreationFailure::Generic,
                    }
                    .encode()
                ]
            );
        }

        // Empty validation string must fail deletion, and out-of-range slot (>= 4) returns Error.
        let empty_val = app
            .handle_request(
                &mut session,
                CharacterRequest::DeleteCharacter {
                    slot: 0,
                    validation: String::new(),
                },
            )
            .await
            .unwrap();
        assert_eq!(
            empty_val,
            vec![
                CharacterDeletedPacket {
                    result: DeleteCharacterResult::ValidationFail,
                }
                .encode()
            ]
        );
        let oob_slot = app
            .handle_request(
                &mut session,
                CharacterRequest::DeleteCharacter {
                    slot: 9,
                    validation: "demo@example.com".to_string(),
                },
            )
            .await
            .unwrap();
        assert_eq!(
            oob_slot,
            vec![
                CharacterDeletedPacket {
                    result: DeleteCharacterResult::Error,
                }
                .encode()
            ]
        );
    }

    #[tokio::test]
    async fn create_character_rejects_out_of_range_slot_and_empty_partner_name() {
        let portal_state_dir = unique_test_dir("char-create-bounds");
        let bridge = PortalBridge::from_json(portal_state_dir.clone()).expect("portal bridge");
        bridge
            .store_transfer_ticket(&odmo_types::TransferTicket {
                token: TEST_ACCESS_CODE.to_string(),
                account_id: 1,
                server_id: 1,
            })
            .await
            .expect("ticket should be stored");
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: odmo_types::GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7003,
                },
                portal_state_dir,
            },
            repo.clone(),
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = CharacterSession::new(11);
        app.handle_request(
            &mut session,
            CharacterRequest::RequestCharacters {
                account_id: 1,
                access_code: TEST_ACCESS_CODE,
            },
        )
        .await
        .expect("authorize session");

        let before_count = repo.list_characters_by_account(1).await.unwrap().len();

        let oob = app
            .handle_request(
                &mut session,
                CharacterRequest::CreateCharacter {
                    slot: 4,
                    tamer_model: 80001,
                    tamer_name: "ValidTamer".to_string(),
                    partner_model: 31001,
                    partner_name: "Agumon".to_string(),
                },
            )
            .await
            .unwrap();
        assert_eq!(
            oob,
            vec![
                CharacterCreationFailedPacket {
                    result: CharacterCreationFailure::Generic,
                }
                .encode()
            ]
        );

        let empty_partner = app
            .handle_request(
                &mut session,
                CharacterRequest::CreateCharacter {
                    slot: 1,
                    tamer_model: 80001,
                    tamer_name: "ValidTamer".to_string(),
                    partner_model: 31001,
                    partner_name: String::new(),
                },
            )
            .await
            .unwrap();
        assert_eq!(
            empty_partner,
            vec![
                CharacterCreationFailedPacket {
                    result: CharacterCreationFailure::Generic,
                }
                .encode()
            ]
        );
        assert_eq!(
            repo.list_characters_by_account(1).await.unwrap().len(),
            before_count
        );
    }

    #[tokio::test]
    async fn unauthenticated_character_mutations_are_rejected_without_touching_repo() {
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: odmo_types::GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7003,
                },
                portal_state_dir: unique_test_dir("char-unauth-mut"),
            },
            repo.clone(),
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = CharacterSession::new(12);
        let before_count = repo.list_characters_by_account(1).await.unwrap().len();

        assert!(matches!(
            app.handle_request(
                &mut session,
                CharacterRequest::CreateCharacter {
                    slot: 1,
                    tamer_model: 80001,
                    tamer_name: "UnauthTamer".to_string(),
                    partner_model: 31001,
                    partner_name: "Agumon".to_string(),
                },
            )
            .await,
            Err(CharacterFlowError::Unauthenticated)
        ));
        assert!(matches!(
            app.handle_request(
                &mut session,
                CharacterRequest::DeleteCharacter {
                    slot: 0,
                    validation: "admin@odmo.local".to_string(),
                },
            )
            .await,
            Err(CharacterFlowError::Unauthenticated)
        ));
        assert_eq!(
            repo.list_characters_by_account(1).await.unwrap().len(),
            before_count
        );
    }

    #[tokio::test]
    async fn check_name_duplicity_rejects_empty_oversized_and_control_char_names() {
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: odmo_types::GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7003,
                },
                portal_state_dir: unique_test_dir("char-check-name"),
            },
            Arc::new(InMemoryCharacterRepository::demo()),
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = CharacterSession::new(20);

        for invalid in [
            String::new(),
            "   ".to_string(),
            "A".repeat(25),
            "Bad\nName".to_string(),
        ] {
            let res = app
                .handle_request(
                    &mut session,
                    CharacterRequest::CheckNameDuplicity { name: invalid },
                )
                .await
                .unwrap();
            assert_eq!(res, vec![AvailableNamePacket { available: false }.encode()]);
        }

        let valid = app
            .handle_request(
                &mut session,
                CharacterRequest::CheckNameDuplicity {
                    name: "FreshTamer".to_string(),
                },
            )
            .await
            .unwrap();
        assert_eq!(valid, vec![AvailableNamePacket { available: true }.encode()]);
    }

    #[tokio::test]
    async fn get_character_position_rejects_missing_slot_without_issuing_game_ticket() {
        let portal_state_dir = unique_test_dir("char-pos-missing");
        let bridge = PortalBridge::from_json(portal_state_dir.clone()).expect("portal bridge");
        bridge
            .store_transfer_ticket(&odmo_types::TransferTicket {
                token: TEST_ACCESS_CODE.to_string(),
                account_id: 1,
                server_id: 1,
            })
            .await
            .expect("ticket should be stored");
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: odmo_types::GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7003,
                },
                portal_state_dir,
            },
            Arc::new(InMemoryCharacterRepository::demo()),
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = CharacterSession::new(21);
        app.handle_request(
            &mut session,
            CharacterRequest::RequestCharacters {
                account_id: 1,
                access_code: TEST_ACCESS_CODE,
            },
        )
        .await
        .expect("authorize session");

        let err = app
            .handle_request(&mut session, CharacterRequest::GetCharacterPosition { slot: 3 })
            .await
            .expect_err("empty slot must return CharacterNotFound");
        assert!(matches!(err, CharacterFlowError::CharacterNotFound(3)));
        assert_eq!(session.selected_character_id, None);
        assert_eq!(bridge.consume_game_session_ticket(1).await.unwrap(), None);
    }

    #[tokio::test]
    async fn request_characters_rejects_missing_ticket_and_wrong_access_code() {
        let portal_state_dir = unique_test_dir("char-auth-reject");
        let bridge = PortalBridge::from_json(portal_state_dir.clone()).expect("portal bridge");
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: odmo_types::GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7003,
                },
                portal_state_dir,
            },
            Arc::new(InMemoryCharacterRepository::demo()),
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = CharacterSession::new(22);

        let missing = app
            .handle_request(
                &mut session,
                CharacterRequest::RequestCharacters {
                    account_id: 1,
                    access_code: TEST_ACCESS_CODE,
                },
            )
            .await
            .expect_err("missing ticket must fail");
        assert!(matches!(missing, CharacterFlowError::MissingTransferTicket(1)));
        assert_eq!(session.account_id, None);

        bridge
            .store_transfer_ticket(&odmo_types::TransferTicket {
                token: TEST_ACCESS_CODE.to_string(),
                account_id: 1,
                server_id: 1,
            })
            .await
            .expect("ticket should be stored");
        let wrong_code = app
            .handle_request(
                &mut session,
                CharacterRequest::RequestCharacters {
                    account_id: 1,
                    access_code: TEST_ACCESS_CODE.wrapping_add(1),
                },
            )
            .await
            .expect_err("wrong access code must fail");
        assert!(matches!(
            wrong_code,
            CharacterFlowError::Unauthenticated | CharacterFlowError::MissingTransferTicket(1)
        ));
        assert_eq!(session.account_id, None);
    }

    #[tokio::test]
    async fn create_character_rejects_fifth_character_when_all_four_slots_occupied() {
        let portal_state_dir = unique_test_dir("char-full-slots");
        let bridge = PortalBridge::from_json(portal_state_dir.clone()).expect("portal bridge");
        bridge
            .store_transfer_ticket(&odmo_types::TransferTicket {
                token: TEST_ACCESS_CODE.to_string(),
                account_id: 1,
                server_id: 1,
            })
            .await
            .expect("ticket should be stored");
        let repo = Arc::new(InMemoryCharacterRepository::demo());
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: odmo_types::GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7003,
                },
                portal_state_dir,
            },
            repo.clone(),
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = CharacterSession::new(23);
        app.handle_request(
            &mut session,
            CharacterRequest::RequestCharacters {
                account_id: 1,
                access_code: TEST_ACCESS_CODE,
            },
        )
        .await
        .expect("authorize session");

        // Demo repo starts with 1 character in slot 0; fill slots 1, 2, 3.
        for slot in 1_u8..4 {
            app.handle_request(
                &mut session,
                CharacterRequest::CreateCharacter {
                    slot,
                    tamer_model: 80001,
                    tamer_name: format!("SlotTamer{slot}"),
                    partner_model: 31001,
                    partner_name: "Agumon".to_string(),
                },
            )
            .await
            .expect("creating within 4-slot cap should succeed");
        }
        assert_eq!(repo.list_characters_by_account(1).await.unwrap().len(), 4);

        let fifth = app
            .handle_request(
                &mut session,
                CharacterRequest::CreateCharacter {
                    slot: 0,
                    tamer_model: 80001,
                    tamer_name: "OverflowTamer".to_string(),
                    partner_model: 31001,
                    partner_name: "Agumon".to_string(),
                },
            )
            .await
            .unwrap();
        assert_eq!(
            fifth,
            vec![
                CharacterCreationFailedPacket {
                    result: CharacterCreationFailure::Generic,
                }
                .encode()
            ]
        );
        assert_eq!(repo.list_characters_by_account(1).await.unwrap().len(), 4);
    }
}
