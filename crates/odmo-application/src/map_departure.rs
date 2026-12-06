use std::sync::Arc;

use odmo_types::CharacterSummary;

use crate::game::{GameFlowError, GameRepository};
use crate::portal::{PortalBridge, PortalStore};

#[derive(Debug, thiserror::Error)]
#[error("channel {0} is unavailable")]
pub struct ChannelUnavailable(pub u8);

pub fn validate_channel(
    character: &CharacterSummary,
    channel: u8,
) -> Result<(), ChannelUnavailable> {
    if character
        .available_channels
        .iter()
        .any(|entry| entry.channel == channel)
    {
        Ok(())
    } else {
        Err(ChannelUnavailable(channel))
    }
}

pub fn apply_channel_change(
    character: &mut CharacterSummary,
    channel: u8,
) -> Result<(), ChannelUnavailable> {
    validate_channel(character, channel)?;
    character.channel = channel;
    character.partner_x = character.x;
    character.partner_y = character.y;
    character.partner_z = 0.0;
    Ok(())
}

pub fn channel_change_error(error: anyhow::Error) -> GameFlowError {
    if let Some(ChannelUnavailable(channel)) = error.downcast_ref::<ChannelUnavailable>() {
        GameFlowError::ChannelUnavailable(*channel)
    } else {
        GameFlowError::Storage(error.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JumpBoosterMode {
    Vip,
    InventorySlot(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JumpBoosterRequest {
    pub mode: JumpBoosterMode,
    pub dest_map_id: i16,
    pub dest_x: i32,
    pub dest_y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("jump booster rejected with result code {result_code}")]
pub struct JumpBoosterRejected {
    pub result_code: u32,
}

#[derive(Debug, Clone)]
pub struct JumpBoosterCommit {
    pub character: CharacterSummary,
    pub consumed_inventory: bool,
    pub same_map: bool,
}

/// Validates and applies a JumpBooster inventory debit, destination move, and
/// bounded region-bit update against the locked/staged canonical character.
pub fn apply_jump_booster(
    character: &mut CharacterSummary,
    request: JumpBoosterRequest,
) -> Result<bool, JumpBoosterRejected> {
    let consumed_inventory = match request.mode {
        JumpBoosterMode::Vip => {
            if character.membership_seconds == 0 {
                return Err(JumpBoosterRejected { result_code: 1 });
            }
            match crate::jump_booster::check_jump_booster_item(
                crate::jump_booster::VIP_JUMP_BOOSTER_ITEM_ID,
                request.dest_map_id,
            ) {
                Some(true) => false,
                Some(false) | None => return Err(JumpBoosterRejected { result_code: 3 }),
            }
        }
        JumpBoosterMode::InventorySlot(slot) => {
            let slot_idx = usize::from(slot);
            let Some(item_id) = character
                .inventory
                .items
                .get(slot_idx)
                .filter(|item| item.item_id > 0 && item.amount > 0)
                .map(|item| item.item_id)
            else {
                return Err(JumpBoosterRejected { result_code: 1 });
            };
            match crate::jump_booster::check_jump_booster_item(item_id, request.dest_map_id) {
                Some(true) => {}
                Some(false) => return Err(JumpBoosterRejected { result_code: 3 }),
                None => return Err(JumpBoosterRejected { result_code: 1 }),
            }
            let Some(item) = character.inventory.items.get_mut(slot_idx) else {
                return Err(JumpBoosterRejected { result_code: 1 });
            };
            if item.item_id <= 0 || item.amount < 1 {
                return Err(JumpBoosterRejected { result_code: 1 });
            }
            item.amount -= 1;
            if item.amount <= 0 {
                *item = odmo_types::ItemRecord::default();
            } else {
                item.sync_record();
            }
            true
        }
    };

    character.map_id = request.dest_map_id;
    character.x = request.dest_x;
    character.y = request.dest_y;
    character.partner_x = request.dest_x;
    character.partner_y = request.dest_y;
    character.partner_z = 0.0;

    if character.map_region.len() < 319 {
        character.map_region.resize(319, 0);
    }
    if let Ok(idx) = usize::try_from(request.dest_map_id)
        && idx < 319
    {
        character.map_region[idx] |= 1;
    }

    Ok(consumed_inventory)
}

pub fn jump_booster_error(error: anyhow::Error) -> GameFlowError {
    if let Some(rejected) = error.downcast_ref::<JumpBoosterRejected>() {
        GameFlowError::JumpBoosterRejected(rejected.result_code)
    } else {
        GameFlowError::Storage(error.to_string())
    }
}

/// Returns only after committing location and removing previous map presence.
/// Sequential stores can retain a location commit when later cleanup fails.
#[async_trait::async_trait]
pub trait MapDeparture: Send + Sync {
    /// Preserve current position instead of replaying a caller's earlier snapshot.
    async fn change_channel(
        &self,
        character_id: u64,
        channel: u8,
    ) -> Result<CharacterSummary, GameFlowError>;
    async fn depart(
        &self,
        character_id: u64,
        map_id: i16,
        x: i32,
        y: i32,
    ) -> Result<CharacterSummary, GameFlowError>;
    /// Validates and commits inventory debit (or VIP check), destination move,
    /// bounded region-bit update, and previous map-presence removal together.
    async fn jump_booster(
        &self,
        character_id: u64,
        request: JumpBoosterRequest,
    ) -> Result<JumpBoosterCommit, GameFlowError>;
}

/// Keeps location, presence and departure operations bound to their owning stores.
pub struct GamePersistence {
    repository: Arc<dyn GameRepository>,
    portal_bridge: PortalBridge,
    departure: Arc<dyn MapDeparture>,
}

impl GamePersistence {
    /// Commits location before presence cleanup; cleanup failure does not roll it back.
    pub fn sequential(repository: Arc<dyn GameRepository>, portal_bridge: PortalBridge) -> Self {
        let departure = sequential_departure(repository.clone(), portal_bridge.clone());
        Self {
            repository,
            portal_bridge,
            departure,
        }
    }

    /// Uses one aggregate for character storage, presence and departure.
    pub fn unified<R>(repository: Arc<R>) -> Self
    where
        R: GameRepository + PortalStore + MapDeparture + 'static,
    {
        Self {
            repository: repository.clone(),
            portal_bridge: PortalBridge::from_shared_store(repository.clone()),
            departure: repository,
        }
    }

    pub(crate) fn repository(&self) -> &Arc<dyn GameRepository> {
        &self.repository
    }

    pub(crate) fn into_parts(
        self,
    ) -> (Arc<dyn GameRepository>, PortalBridge, Arc<dyn MapDeparture>) {
        (self.repository, self.portal_bridge, self.departure)
    }
}

struct SequentialMapDeparture {
    repository: Arc<dyn GameRepository>,
    portal_bridge: PortalBridge,
}

pub(crate) fn sequential_departure(
    repository: Arc<dyn GameRepository>,
    portal_bridge: PortalBridge,
) -> Arc<dyn MapDeparture> {
    Arc::new(SequentialMapDeparture {
        repository,
        portal_bridge,
    })
}

#[async_trait::async_trait]
impl MapDeparture for SequentialMapDeparture {
    async fn change_channel(
        &self,
        character_id: u64,
        channel: u8,
    ) -> Result<CharacterSummary, GameFlowError> {
        let before = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;
        let committed = self
            .repository
            .transition_character_channel(character_id, channel).await
            .map_err(channel_change_error)?;
        self.portal_bridge
            .remove_map_presence(before.map_id, before.channel, character_id)
            .await
            .map_err(|error| GameFlowError::PortalBridge(error.to_string()))?;
        Ok(committed)
    }

    async fn depart(
        &self,
        character_id: u64,
        map_id: i16,
        x: i32,
        y: i32,
    ) -> Result<CharacterSummary, GameFlowError> {
        let before = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;
        let committed = self
            .repository
            .transition_character_map(character_id, map_id, x, y).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?;
        self.portal_bridge
            .remove_map_presence(before.map_id, before.channel, character_id)
            .await
            .map_err(|error| GameFlowError::PortalBridge(error.to_string()))?;
        Ok(committed)
    }

    async fn jump_booster(
        &self,
        character_id: u64,
        request: JumpBoosterRequest,
    ) -> Result<JumpBoosterCommit, GameFlowError> {
        let before = self
            .repository
            .character_by_id(character_id).await
            .map_err(|error| GameFlowError::Storage(error.to_string()))?
            .ok_or(GameFlowError::CharacterNotFound(character_id))?;
        let committed = self
            .repository
            .transition_character_jump_booster(character_id, request)
            .await
            .map_err(jump_booster_error)?;
        self.portal_bridge
            .remove_map_presence(before.map_id, before.channel, character_id)
            .await
            .map_err(|error| GameFlowError::PortalBridge(error.to_string()))?;
        Ok(committed)
    }
}
