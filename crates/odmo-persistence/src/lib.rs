pub mod pg;

pub use pg::{PgPortalStore, RetentionConfig, RetentionSweepReport, ServiceRole};

use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc, RwLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::Context;
use odmo_application::{
    account::AccountRepository,
    character::{CharacterAccountRepository, CharacterRepository},
    game::{
        DigiCombineRepository, DigiSummonRepository, DigimonAssetRepository, DropCollectionResult,
        EvolutionAssetRepository, ExtraEvolutionRepository, GameRepository, GuildRepository,
        ItemAssetRepository, MailRepository, MapDropRepository, MapMobRepository,
        NpcShopDefinition, NpcShopItem, NpcShopRepository, PortalDefinition, PortalRepository,
        CashShopRepository, RandomBoxRepository, UnionCombineRepository,
    },
    portal::PortalBridge,
};
use odmo_types::{
    AccessLevel, Account, AccountId, AccountSuspension, ChannelAvailability, CharacterSummary,
    CombineCeilingEntry, DEFAULT_GM_PARTNER_MODEL_ID, DEFAULT_GM_TAMER_MODEL_ID,
    DEFAULT_PARTNER_MODEL_ID, DEFAULT_START_MAP_ID, DEFAULT_START_X, DEFAULT_START_Y,
    DEFAULT_TAMER_MODEL_ID, DetailEnchantEntry, DetailSkillEntry, DigiCombineCatalog,
    DigiCombineCeil, DigiCombineGroup, DigiCombineItem, DigiCombineRank, DigiCombineReward,
    DigiSummonProduct, DigiSummonReward, DigiSummonTicket, DigimonAsset, DropSummary,
    EvolutionAsset, ExtraEvolutionNpc, GuildSnapshot, ItemAsset, ItemRecord, MailRecord,
    MobSummary, PartnerSlotSnapshot, RandomBoxProduct, RandomBoxReward, ServerDescriptor,
    UnionCombineCatalog,
    UnionHackSlotRow, UserSettingEntry,
};
use serde::{Deserialize, Serialize};

fn map_key(map_id: i16, channel: u8) -> String {
    format!("{map_id}:{channel}")
}

const EVOLUTION_ASSET_CATALOG_PATH: &str = "data/server-assets/evolution_assets.json";
const ITEM_ASSET_CATALOG_PATH: &str = "data/server-assets/item_assets.json";
const DIGIMON_ASSET_CATALOG_PATH: &str = "data/server-assets/digimon_assets.json";
pub const DEMO_CATALOG_ITEM_A: i32 = 3;
pub const DEMO_CATALOG_ITEM_B: i32 = 4;
pub const DEMO_CATALOG_ITEM_C: i32 = 5;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .unwrap_or_else(|_| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("..")
        })
}

fn workspace_path(relative_path: &str) -> PathBuf {
    workspace_root().join(relative_path)
}

fn read_json_catalog<T>(relative_path: &str) -> anyhow::Result<T>
where
    T: for<'de> Deserialize<'de>,
{
    let path = workspace_path(relative_path);
    let payload =
        fs::read(&path).with_context(|| format!("failed to read catalog '{}'", path.display()))?;
    serde_json::from_slice(&payload)
        .with_context(|| format!("failed to parse catalog '{}'", path.display()))
}

pub(crate) fn load_evolution_asset_catalog() -> anyhow::Result<Vec<EvolutionAsset>> {
    read_json_catalog(EVOLUTION_ASSET_CATALOG_PATH)
}

pub(crate) fn load_item_asset_catalog() -> anyhow::Result<Vec<ItemAsset>> {
    read_json_catalog(ITEM_ASSET_CATALOG_PATH)
}

pub(crate) fn load_digimon_asset_catalog() -> anyhow::Result<Vec<DigimonAsset>> {
    read_json_catalog(DIGIMON_ASSET_CATALOG_PATH)
}

pub(crate) fn server_asset_catalogs_sha256() -> anyhow::Result<String> {
    let evo = fs::read(workspace_path(EVOLUTION_ASSET_CATALOG_PATH))
        .with_context(|| format!("failed to read '{EVOLUTION_ASSET_CATALOG_PATH}'"))?;
    let items = fs::read(workspace_path(ITEM_ASSET_CATALOG_PATH))
        .with_context(|| format!("failed to read '{ITEM_ASSET_CATALOG_PATH}'"))?;
    let digimons = fs::read(workspace_path(DIGIMON_ASSET_CATALOG_PATH))
        .with_context(|| format!("failed to read '{DIGIMON_ASSET_CATALOG_PATH}'"))?;
    Ok(pg::compute_catalog_sha256(&[&evo, &items, &digimons]))
}

pub(crate) fn demo_world_snapshot() -> WorldSnapshot {
    let mut snapshot = WorldSnapshot::demo();
    normalize_legacy_snapshot(&mut snapshot);
    snapshot
}

fn active_partner_snapshot(character: &CharacterSummary) -> PartnerSlotSnapshot {
    PartnerSlotSnapshot {
        slot: character.partner_current_slot,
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
        evolutions: character
            .partner_slots
            .iter()
            .find(|slot| slot.slot == character.partner_current_slot)
            .map(|slot| slot.evolutions.clone())
            .unwrap_or_default(),
        detail_skills: active_partner_detail_skills(character),
        detail_enchants: active_partner_detail_enchants(character),
    }
}

/// Digiclone attribute rows for the partner-detail enchant grid, in the fixed
/// order the detail view renders them: AT, CT, BL, HP, EV.
fn active_partner_detail_enchants(character: &CharacterSummary) -> Vec<DetailEnchantEntry> {
    vec![
        DetailEnchantEntry {
            kind: 0,
            value: i32::from(character.partner_clone_at_value),
        },
        DetailEnchantEntry {
            kind: 1,
            value: i32::from(character.partner_clone_ct_value),
        },
        DetailEnchantEntry {
            kind: 2,
            value: i32::from(character.partner_clone_bl_value),
        },
        DetailEnchantEntry {
            kind: 3,
            value: i32::from(character.partner_clone_hp_value),
        },
        DetailEnchantEntry {
            kind: 4,
            value: i32::from(character.partner_clone_ev_value),
        },
    ]
}

/// Skill rows for the active evolution, shown in the partner-detail skill grid.
/// Level comes from the evolution's per-slot skill levels; the slot index acts
/// as the skill id until the skill-asset table is wired in.
fn active_partner_detail_skills(character: &CharacterSummary) -> Vec<DetailSkillEntry> {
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
                .map(|(idx, &level)| DetailSkillEntry {
                    skill_id: idx as i32,
                    value: i32::from(level),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn apply_partner_snapshot(character: &mut CharacterSummary, partner: &PartnerSlotSnapshot) {
    character.partner_current_type = partner.digimon_type;
    character.partner_model = partner.model;
    character.partner_level = partner.level;
    character.partner_name = partner.name.clone();
    character.partner_size = partner.size;
    character.partner_hatch_grade = partner.hatch_grade;
    character.partner_hp = partner.hp;
    character.partner_ds = partner.ds;
    character.partner_current_hp = partner.current_hp;
    character.partner_current_ds = partner.current_ds;
    character.partner_de = partner.de;
    character.partner_at = partner.at;
    character.partner_fs = partner.fs;
    character.partner_ev = partner.ev;
    character.partner_cc = partner.cc;
    character.partner_ms = partner.ms;
    character.partner_as = partner.as_value;
    character.partner_ht = partner.ht;
    character.partner_ar = partner.ar;
    character.partner_bl = partner.bl;
    character.partner_clone_level = partner.clone_level;
    character.partner_clone_at_value = partner.clone_at_value;
    character.partner_clone_bl_value = partner.clone_bl_value;
    character.partner_clone_ct_value = partner.clone_ct_value;
    character.partner_clone_ev_value = partner.clone_ev_value;
    character.partner_clone_hp_value = partner.clone_hp_value;
    character.partner_clone_at_level = partner.clone_at_level;
    character.partner_clone_bl_level = partner.clone_bl_level;
    character.partner_clone_ct_level = partner.clone_ct_level;
    character.partner_clone_ev_level = partner.clone_ev_level;
    character.partner_clone_hp_level = partner.clone_hp_level;
    character.partner_active_buffs = partner.active_buffs.clone();
    if let Some(current_slot) = character
        .partner_slots
        .iter_mut()
        .find(|slot| slot.slot == partner.slot)
    {
        current_slot.evolutions = partner.evolutions.clone();
    }
}

/// Persistence backend selection.
pub enum PersistenceBackend {
    /// PostgreSQL — canonical production backend.
    Pg(Arc<pg::PgRepository>),
    /// JSON file — development/testing only. Requires ODMO_DEV_MODE=1.
    Json(Arc<JsonRepository>),
}

/// Initialize the persistence backend.
///
/// Priority:
/// 1. `ODMO_DATABASE_URL` → PostgreSQL (production)
/// 2. `ODMO_DEV_MODE=1` → JSON file (development)
/// 3. Neither set → error
///
/// For PostgreSQL, runs migrations and prepares the server-owned baseline
/// catalogs automatically. Demo world/account seeds are opt-in via
/// `ODMO_SEED_DEMO=1`.
pub async fn initialize_backend() -> anyhow::Result<PersistenceBackend> {
    initialize_backend_for(ServiceRole::Game).await
}

/// Initialize the persistence backend tailored to the calling service role.
///
/// Priority:
/// 1. `ODMO_DATABASE_URL` -> PostgreSQL (production)
/// 2. `ODMO_DEV_MODE=1` -> JSON file (development)
/// 3. Neither set -> explicit startup error
pub async fn initialize_backend_for(role: ServiceRole) -> anyhow::Result<PersistenceBackend> {
    if let Ok(database_url) = std::env::var("ODMO_DATABASE_URL")
        && !database_url.trim().is_empty()
    {
        tracing::info!(service = role.application_name(), "using PostgreSQL persistence");
            let pg = pg::PgRepository::open_for(&database_url, role)
                .await
                .context("failed to connect to PostgreSQL")?;
            pg.migrate().await.context("failed to run migrations")?;
            pg.prepare_runtime_for(role)
                .await
                .context("failed to prepare PostgreSQL runtime state")?;
            if demo_seed_enabled() {
                pg.seed_demo_world()
                    .await
                    .context("failed to seed PostgreSQL demo data")?;
            }
            return Ok(PersistenceBackend::Pg(Arc::new(pg)));
    }

    if std::env::var("ODMO_DEV_MODE").is_ok() {
        tracing::warn!(
            service = role.application_name(),
            "using JSON file persistence (dev mode — not for production)"
        );
        let repository_path = std::env::var("ODMO_REPOSITORY_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir().join("odmo-data").join("world.json"));
        let repo = JsonRepository::open_or_create(repository_path)
            .context("failed to initialize JSON repository")?;
        Ok(PersistenceBackend::Json(Arc::new(repo)))
    } else if std::env::var("DATABASE_URL").is_ok() {
        anyhow::bail!(
            "DATABASE_URL is set, but ODMO services require ODMO_DATABASE_URL for PostgreSQL \
             or ODMO_DEV_MODE=1 for JSON file persistence."
        )
    } else {
        anyhow::bail!(
            "no persistence backend configured. \
             Set ODMO_DATABASE_URL for PostgreSQL (production) \
             or ODMO_DEV_MODE=1 for JSON file (development)."
        )
    }
}

fn demo_seed_enabled() -> bool {
    std::env::var("ODMO_SEED_DEMO")
        .ok()
        .map(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
}

impl PersistenceBackend {
    /// Extract an `Arc<dyn AccountRepository>` from the backend.
    pub fn account_repository(self: &Arc<Self>) -> Arc<dyn AccountRepository> {
        match self.as_ref() {
            PersistenceBackend::Pg(pg) => pg.clone() as Arc<dyn AccountRepository>,
            PersistenceBackend::Json(json) => json.clone() as Arc<dyn AccountRepository>,
        }
    }

    /// Extract an `Arc<dyn CharacterRepository>` from the backend.
    pub fn character_repository(self: &Arc<Self>) -> Arc<dyn CharacterRepository> {
        match self.as_ref() {
            PersistenceBackend::Pg(pg) => pg.clone() as Arc<dyn CharacterRepository>,
            PersistenceBackend::Json(json) => json.clone() as Arc<dyn CharacterRepository>,
        }
    }

    /// Extract an `Arc<dyn CharacterAccountRepository>` from the backend.
    pub fn character_account_repository(self: &Arc<Self>) -> Arc<dyn CharacterAccountRepository> {
        match self.as_ref() {
            PersistenceBackend::Pg(pg) => pg.clone() as Arc<dyn CharacterAccountRepository>,
            PersistenceBackend::Json(json) => json.clone() as Arc<dyn CharacterAccountRepository>,
        }
    }

    /// Extract an `Arc<dyn GameRepository>` from the backend.
    pub fn game_repository(self: &Arc<Self>) -> Arc<dyn GameRepository> {
        match self.as_ref() {
            PersistenceBackend::Pg(pg) => pg.clone() as Arc<dyn GameRepository>,
            PersistenceBackend::Json(json) => json.clone() as Arc<dyn GameRepository>,
        }
    }

    pub fn game_persistence(
        &self,
        fallback_dir: PathBuf,
    ) -> anyhow::Result<odmo_application::map_departure::GamePersistence> {
        use odmo_application::map_departure::GamePersistence;
        match self {
            PersistenceBackend::Pg(pg) => Ok(GamePersistence::unified(pg.clone())),
            PersistenceBackend::Json(json) => Ok(GamePersistence::sequential(
                json.clone(),
                PortalBridge::from_json(fallback_dir)?,
            )),
        }
    }

    /// Build a cross-service `PortalBridge`: PostgreSQL-backed in production mode,
    /// JSON file-backed in `ODMO_DEV_MODE`.
    pub fn portal_bridge(&self, fallback_dir: PathBuf) -> anyhow::Result<PortalBridge> {
        match self {
            PersistenceBackend::Pg(pg) => Ok(PortalBridge::from_store(pg.portal_store())),
            PersistenceBackend::Json(_) => PortalBridge::from_json(fallback_dir),
        }
    }

    /// Access the underlying `PgRepository` when running in PostgreSQL mode
    /// (for background retention sweeps, pool health metrics, and graceful shutdown).
    pub fn pg_repository(&self) -> Option<Arc<pg::PgRepository>> {
        match self {
            PersistenceBackend::Pg(pg) => Some(pg.clone()),
            PersistenceBackend::Json(_) => None,
        }
    }
}

#[derive(Debug)]
pub struct JsonRepository {
    path: PathBuf,
    state: RwLock<WorldSnapshot>,
}

impl JsonRepository {
    pub fn open_or_create(path: PathBuf) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("failed to create repository directory {}", parent.display())
            })?;
        }

        let mut snapshot = if path.exists() {
            Self::read_snapshot(&path)?
        } else {
            let seed = WorldSnapshot::demo();
            fs::write(&path, serde_json::to_vec_pretty(&seed)?)
                .with_context(|| format!("failed to seed repository {}", path.display()))?;
            seed
        };

        if normalize_legacy_snapshot(&mut snapshot) {
            fs::write(&path, serde_json::to_vec_pretty(&snapshot)?).with_context(|| {
                format!("failed to persist normalized repository {}", path.display())
            })?;
        }

        Ok(Self {
            path,
            state: RwLock::new(snapshot),
        })
    }

    fn read_snapshot(path: &Path) -> anyhow::Result<WorldSnapshot> {
        let payload = fs::read(path)
            .with_context(|| format!("failed to read repository {}", path.display()))?;
        serde_json::from_slice(&payload)
            .with_context(|| format!("failed to decode repository {}", path.display()))
    }

    fn refresh_for_handoff(&self) -> anyhow::Result<()> {
        // Each local service has its own cache. Refresh only at session boundaries.
        let mut state = self.state.write().expect("repository poisoned");
        let mut snapshot = Self::read_snapshot(&self.path)?;
        normalize_legacy_snapshot(&mut snapshot);
        *state = snapshot;
        Ok(())
    }

    fn persist(&self, snapshot: &WorldSnapshot) -> anyhow::Result<()> {
        self.persist_atomically(snapshot)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn persist_atomically(&self, snapshot: &WorldSnapshot) -> anyhow::Result<()> {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let payload = serde_json::to_vec_pretty(snapshot)?;
        let staged_path = self.path.with_extension(format!(
            "transition-{}-{}.tmp",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staged_path)
            .with_context(|| format!("failed to stage repository {}", staged_path.display()))?;
        let result: anyhow::Result<()> = (|| {
            file.write_all(&payload)
                .context("failed to write staged repository")?;
            file.sync_all()
                .context("failed to synchronize staged repository")?;
            drop(file);
            fs::rename(&staged_path, &self.path)
                .with_context(|| format!("failed to replace repository {}", self.path.display()))?;
            Ok(())
        })();
        if let Err(error) = result {
            if let Err(cleanup_error) = fs::remove_file(&staged_path) {
                return Err(error.context(format!(
                    "staging cleanup also failed for {}: {cleanup_error}",
                    staged_path.display()
                )));
            }
            return Err(error);
        }
        Ok(())
    }

    /// Apply a mutation to the character with the given id and persist the world.
    /// Returns Ok(()) silently if the character is not found, mirroring the legacy
    /// repository behavior.
    fn mutate_character<F>(&self, character_id: u64, f: F) -> anyhow::Result<()>
    where
        F: FnOnce(&mut CharacterSummary),
    {
        let mut state = self.state.write().expect("repository poisoned");
        for characters in state.characters_by_account.values_mut() {
            if let Some(character) = characters.iter_mut().find(|c| c.id == character_id) {
                f(character);
                self.persist(&state)?;
                return Ok(());
            }
        }
        Ok(())
    }
}

#[async_trait::async_trait]
impl AccountRepository for JsonRepository {
    async fn account_by_username(&self, username: &str) -> anyhow::Result<Option<Account>> {
        let state = self.state.read().expect("repository poisoned");
        if let Some(exact) = state.accounts.get(username) {
            return Ok(Some(exact.clone()));
        }
        Ok(state
            .accounts
            .values()
            .find(|account| account.username.eq_ignore_ascii_case(username))
            .cloned())
    }

    async fn account_by_id(&self, account_id: AccountId) -> anyhow::Result<Option<Account>> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state
            .accounts
            .values()
            .find(|account| account.id == account_id)
            .cloned())
    }

    async fn update_secondary_password(
        &self,
        account_id: AccountId,
        password: String,
    ) -> anyhow::Result<()> {
        let mut state = self.state.write().expect("repository poisoned");
        if let Some(account) = state
            .accounts
            .values_mut()
            .find(|account| account.id == account_id)
        {
            account.secondary_password = Some(password);
        }
        self.persist(&state)
    }

    async fn list_servers(&self) -> anyhow::Result<Vec<ServerDescriptor>> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state.servers.clone())
    }

    async fn servers_for_account(
        &self,
        account_id: AccountId,
    ) -> anyhow::Result<Vec<ServerDescriptor>> {
        self.refresh_for_handoff()?;
        let state = self.state.read().expect("repository poisoned");
        // All local servers share the same account roster.
        let count = state.characters_by_account.get(&account_id).map_or(0, Vec::len);
        let mut servers = state.servers.clone();
        for server in &mut servers {
            server.character_count = u8::try_from(count).context("account roster exceeds u8")?;
        }
        Ok(servers)
    }

    async fn resource_hash_hex(&self) -> anyhow::Result<Option<String>> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state.resource_hash_hex.clone())
    }
}

#[async_trait::async_trait]
impl CharacterRepository for JsonRepository {
    async fn character_for_game_entry(
        &self,
        character_id: u64,
    ) -> anyhow::Result<Option<CharacterSummary>> {
        self.refresh_for_handoff()?;
        self.character_by_id(character_id).await
    }

    async fn list_characters_by_account(
        &self,
        account_id: AccountId,
    ) -> anyhow::Result<Vec<CharacterSummary>> {
        self.refresh_for_handoff()?;
        let state = self.state.read().expect("repository poisoned");
        Ok(state
            .characters_by_account
            .get(&account_id)
            .cloned()
            .unwrap_or_default())
    }

    async fn character_by_slot(
        &self,
        account_id: AccountId,
        slot: u8,
    ) -> anyhow::Result<Option<CharacterSummary>> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state
            .characters_by_account
            .get(&account_id)
            .and_then(|characters| characters.iter().find(|character| character.slot == slot))
            .cloned())
    }

    async fn character_by_id(&self, character_id: u64) -> anyhow::Result<Option<CharacterSummary>> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state
            .characters_by_account
            .values()
            .flatten()
            .find(|character| character.id == character_id)
            .cloned())
    }

    async fn character_by_name(&self, name: &str) -> anyhow::Result<Option<CharacterSummary>> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state
            .characters_by_account
            .values()
            .flat_map(|characters| characters.iter())
            .find(|character| character.name.eq_ignore_ascii_case(name))
            .cloned())
    }

    async fn is_name_available(&self, name: &str) -> anyhow::Result<bool> {
        let state = self.state.read().expect("repository poisoned");
        Ok(!state
            .characters_by_account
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
        let mut state = self.state.write().expect("repository poisoned");
        let next_id = state
            .characters_by_account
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
            partner_slots: vec![PartnerSlotSnapshot {
                slot: 1,
                digimon_type: partner_model,
                model: partner_model,
                name: partner_name,
                ..PartnerSlotSnapshot::default()
            }],
            general_handler: next_id as u32 + 10_000,
            partner_handler: next_id as u32 + 20_000,
            model: tamer_model,
            ..CharacterSummary::default()
        };

        state
            .characters_by_account
            .entry(account_id)
            .or_default()
            .retain(|existing| existing.slot != slot);
        state
            .characters_by_account
            .entry(account_id)
            .or_default()
            .push(character.clone());
        state
            .characters_by_account
            .get_mut(&account_id)
            .expect("character list must exist")
            .sort_by_key(|entry| entry.slot);
        self.persist(&state)?;
        Ok(character)
    }

    async fn delete_character(&self, account_id: AccountId, slot: u8) -> anyhow::Result<bool> {
        let mut state = self.state.write().expect("repository poisoned");
        let Some(characters) = state.characters_by_account.get_mut(&account_id) else {
            return Ok(false);
        };

        let mut removed_ids = Vec::new();
        characters.retain(|character| {
            if character.slot == slot {
                removed_ids.push(character.id);
                false
            } else {
                true
            }
        });
        let deleted = !removed_ids.is_empty();
        if deleted {
            state
                .mails
                .retain(|m| !removed_ids.contains(&m.recipient_character_id));
            for guild in state.guilds.values_mut() {
                guild
                    .members
                    .retain(|m| !removed_ids.contains(&m.character_id));
            }
            self.persist(&state)?;
        }
        Ok(deleted)
    }

    async fn update_character_position(
        &self,
        character_id: u64,
        x: i32,
        y: i32,
        z: f32,
    ) -> anyhow::Result<()> {
        let mut state = self.state.write().expect("repository poisoned");
        for characters in state.characters_by_account.values_mut() {
            if let Some(ch) = characters.iter_mut().find(|c| c.id == character_id) {
                ch.x = x;
                ch.y = y;
                ch.z = z;
                self.persist(&state)?;
                return Ok(());
            }
        }
        Ok(())
    }

    async fn update_partner_position(
        &self,
        character_id: u64,
        x: i32,
        y: i32,
        z: f32,
    ) -> anyhow::Result<()> {
        let mut state = self.state.write().expect("repository poisoned");
        for characters in state.characters_by_account.values_mut() {
            if let Some(ch) = characters.iter_mut().find(|c| c.id == character_id) {
                ch.partner_x = x;
                ch.partner_y = y;
                ch.partner_z = z;
                self.persist(&state)?;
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
        let mut state = self.state.write().expect("repository poisoned");
        let mut updated_character = None;
        for characters in state.characters_by_account.values_mut() {
            if let Some(ch) = characters.iter_mut().find(|c| c.id == character_id) {
                let current_slot = ch.partner_current_slot;
                if current_slot == slot {
                    return Ok(None);
                }

                let Some(current_index) = ch
                    .partner_slots
                    .iter()
                    .position(|partner| partner.slot == current_slot)
                else {
                    return Ok(None);
                };

                let Some(target_index) = ch
                    .partner_slots
                    .iter()
                    .position(|partner| partner.slot == slot)
                else {
                    return Ok(None);
                };

                let mut previous_active = active_partner_snapshot(ch);
                previous_active.slot = slot;

                let mut next_active = ch.partner_slots[target_index].clone();
                next_active.slot = current_slot;

                ch.partner_slots[current_index] = next_active.clone();
                ch.partner_slots[target_index] = previous_active;
                apply_partner_snapshot(ch, &next_active);
                ch.partner_current_slot = current_slot;
                updated_character = Some(ch.clone());
                break;
            }
        }
        if updated_character.is_some() {
            self.persist(&state)?;
        }
        Ok(updated_character)
    }

    async fn update_character_map(
        &self,
        character_id: u64,
        map_id: i16,
        x: i32,
        y: i32,
    ) -> anyhow::Result<()> {
        let mut state = self.state.write().expect("repository poisoned");
        for characters in state.characters_by_account.values_mut() {
            if let Some(ch) = characters.iter_mut().find(|c| c.id == character_id) {
                ch.map_id = map_id;
                ch.x = x;
                ch.y = y;
                ch.partner_x = x;
                ch.partner_y = y;
                self.persist(&state)?;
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
        let mut state = self.state.write().expect("repository poisoned");
        let mut staged = state.clone();
        let character = staged
            .characters_by_account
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
        let committed = character.clone();
        self.persist_atomically(&staged)?;
        *state = staged;
        Ok(committed)
    }

    async fn transition_character_channel(
        &self,
        character_id: u64,
        channel: u8,
    ) -> anyhow::Result<CharacterSummary> {
        let mut state = self.state.write().expect("repository poisoned");
        let mut staged = state.clone();
        let character = staged
            .characters_by_account
            .values_mut()
            .flatten()
            .find(|character| character.id == character_id)
            .ok_or_else(|| anyhow::anyhow!("character {character_id} not found"))?;
        odmo_application::map_departure::apply_channel_change(character, channel)?;
        let committed = character.clone();
        self.persist_atomically(&staged)?;
        *state = staged;
        Ok(committed)
    }

    async fn transition_character_jump_booster(
        &self,
        character_id: u64,
        request: odmo_application::map_departure::JumpBoosterRequest,
    ) -> anyhow::Result<odmo_application::map_departure::JumpBoosterCommit> {
        let mut state = self.state.write().expect("repository poisoned");
        let mut staged = state.clone();
        let character = staged
            .characters_by_account
            .values_mut()
            .flatten()
            .find(|character| character.id == character_id)
            .ok_or_else(|| anyhow::anyhow!("character {character_id} not found"))?;
        let same_map = request.dest_map_id == character.map_id;
        let consumed_inventory =
            odmo_application::map_departure::apply_jump_booster(character, request)?;
        let committed = character.clone();
        self.persist_atomically(&staged)?;
        *state = staged;
        Ok(odmo_application::map_departure::JumpBoosterCommit {
            character: committed,
            consumed_inventory,
            same_map,
        })
    }

    async fn world_boss_respawns(
        &self,
        map_id: i16,
        channel: u8,
    ) -> anyhow::Result<Vec<odmo_types::WorldBossRespawnEntry>> {
        let state = self.state.read().expect("repository poisoned");
        let mut rows: Vec<odmo_types::WorldBossRespawnEntry> = state
            .world_boss_respawns
            .iter()
            .copied()
            .filter(|entry| entry.map_id == map_id && entry.channel == channel)
            .collect();
        rows.sort_by_key(|entry| entry.source_mob_type);
        Ok(rows)
    }

    async fn upsert_world_boss_respawn(
        &self,
        entry: odmo_types::WorldBossRespawnEntry,
    ) -> anyhow::Result<()> {
        let mut state = self.state.write().expect("repository poisoned");
        if let Some(existing) = state.world_boss_respawns.iter_mut().find(|item| {
            item.map_id == entry.map_id
                && item.channel == entry.channel
                && item.source_mob_type == entry.source_mob_type
        }) {
            *existing = entry;
        } else {
            state.world_boss_respawns.push(entry);
        }
        self.persist(&state)?;
        Ok(())
    }

    async fn update_inventory(
        &self,
        character_id: u64,
        inventory: odmo_types::InventorySnapshot,
    ) -> anyhow::Result<()> {
        let mut state = self.state.write().expect("repository poisoned");
        for characters in state.characters_by_account.values_mut() {
            if let Some(ch) = characters.iter_mut().find(|c| c.id == character_id) {
                ch.inventory = inventory;
                self.persist(&state)?;
                return Ok(());
            }
        }
        Ok(())
    }

    async fn update_equipment(&self, character_id: u64, equipment: Vec<u8>) -> anyhow::Result<()> {
        let mut state = self.state.write().expect("repository poisoned");
        for characters in state.characters_by_account.values_mut() {
            if let Some(ch) = characters.iter_mut().find(|c| c.id == character_id) {
                ch.equipment = equipment;
                self.persist(&state)?;
                return Ok(());
            }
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
        let mut state = self.state.write().expect("repository poisoned");
        for characters in state.characters_by_account.values_mut() {
            if let Some(ch) = characters.iter_mut().find(|c| c.id == character_id) {
                ch.digivice = digivice;
                self.persist(&state)?;
                return Ok(());
            }
        }
        Ok(())
    }

    async fn update_extra_inventory(
        &self,
        character_id: u64,
        extra_inventory: odmo_types::InventorySnapshot,
    ) -> anyhow::Result<()> {
        let mut state = self.state.write().expect("repository poisoned");
        for characters in state.characters_by_account.values_mut() {
            if let Some(ch) = characters.iter_mut().find(|c| c.id == character_id) {
                ch.extra_inventory = extra_inventory;
                self.persist(&state)?;
                return Ok(());
            }
        }
        Ok(())
    }

    async fn update_warehouse(
        &self,
        character_id: u64,
        warehouse: odmo_types::InventorySnapshot,
    ) -> anyhow::Result<()> {
        let mut state = self.state.write().expect("repository poisoned");
        for characters in state.characters_by_account.values_mut() {
            if let Some(ch) = characters.iter_mut().find(|c| c.id == character_id) {
                ch.warehouse = warehouse;
                self.persist(&state)?;
                return Ok(());
            }
        }
        Ok(())
    }

    async fn update_account_warehouse(
        &self,
        character_id: u64,
        account_warehouse: odmo_types::InventorySnapshot,
    ) -> anyhow::Result<()> {
        let mut state = self.state.write().expect("repository poisoned");
        let target_account_id = state
            .characters_by_account
            .iter()
            .find_map(|(acc_id, chars)| {
                chars
                    .iter()
                    .any(|c| c.id == character_id)
                    .then_some(*acc_id)
            });
        if let Some(acc_id) = target_account_id
            && let Some(characters) = state.characters_by_account.get_mut(&acc_id)
        {
            for ch in characters.iter_mut() {
                ch.account_warehouse = Some(account_warehouse.clone());
                ch.account_warehouse_size = account_warehouse.size;
            }
            self.persist(&state)?;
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
        self.mutate_character(character_id, move |c| {
            if c.map_region.len() < 319 {
                c.map_region.resize(319, 0);
            }
            if let (Ok(idx), true) = (usize::try_from(map_id), region_idx < 8)
                && idx < c.map_region.len()
            {
                if unlocked {
                    c.map_region[idx] |= 1 << region_idx;
                } else {
                    c.map_region[idx] &= !(1 << region_idx);
                }
            }
        })
    }

    async fn update_character_channel(&self, character_id: u64, channel: u8) -> anyhow::Result<()> {
        self.mutate_character(character_id, move |c| c.channel = channel)
    }

    async fn update_user_settings(
        &self,
        character_id: u64,
        settings: Vec<UserSettingEntry>,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, move |c| c.user_settings = settings)
    }
    async fn update_character_state(&self, _character_id: u64, _state: u8) -> anyhow::Result<()> {
        Ok(())
    }
    async fn update_welcome_flag(&self, _account_id: AccountId, _welcome: bool) -> anyhow::Result<()> {
        Ok(())
    }
    async fn update_partner_type(&self, character_id: u64, new_type: i32) -> anyhow::Result<()> {
        self.mutate_character(character_id, move |c| {
            c.partner_current_type = new_type;
            c.partner_model = new_type;
            if let Some(slot) = c
                .partner_slots
                .iter_mut()
                .find(|p| p.slot == c.partner_current_slot)
            {
                slot.digimon_type = new_type;
                slot.model = new_type;
            }
        })
    }
    async fn update_partner_roster(
        &self,
        character_id: u64,
        partner_current_slot: u8,
        partner_slots: Vec<odmo_types::PartnerSlotSnapshot>,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| {
            c.partner_current_slot = partner_current_slot;
            c.partner_slots = partner_slots;
            if let Some(active_partner) = c
                .partner_slots
                .iter()
                .find(|partner| partner.slot == c.partner_current_slot)
                .cloned()
            {
                apply_partner_snapshot(c, &active_partner);
            }
        })
    }

    // ---- Extended persistence ---------------------------------------------

    async fn update_quest_progress(
        &self,
        character_id: u64,
        progress: odmo_types::QuestProgressSnapshot,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| c.quest_progress = progress)
    }

    async fn update_encyclopedia(
        &self,
        character_id: u64,
        encyclopedia: odmo_types::EncyclopediaSnapshot,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| c.encyclopedia = encyclopedia)
    }

    async fn update_friend_list(
        &self,
        character_id: u64,
        friends: Vec<odmo_types::FriendListEntry>,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| c.friend_list = friends)
    }

    async fn update_cash_shop_history(
        &self,
        character_id: u64,
        history: Vec<odmo_types::CashShopHistoryEntry>,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| c.cash_shop_history = history)
    }

    async fn update_digimon_archive(
        &self,
        character_id: u64,
        archive: Vec<odmo_types::DigimonArchiveEntry>,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| c.digimon_archive = archive)
    }

    async fn update_hatch_state(
        &self,
        character_id: u64,
        hatch: odmo_types::HatchState,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| c.hatch_state = hatch)
    }

    async fn update_damage_skin(&self, character_id: u64, skin_id: i32) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| c.damage_skin_id = skin_id)
    }

    async fn update_current_title(&self, character_id: u64, title_id: u16) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| c.current_title = title_id)
    }

    async fn update_owned_titles(&self, character_id: u64, owned: Vec<i16>) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| c.owned_titles = owned)
    }

    async fn update_tamer_model(&self, character_id: u64, model_id: i32) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| c.model = model_id)
    }

    async fn update_tamer_name(&self, character_id: u64, new_name: &str) -> anyhow::Result<()> {
        let new_name = new_name.to_string();
        self.mutate_character(character_id, move |c| c.name = new_name)
    }

    async fn update_tamer_resources(
        &self,
        character_id: u64,
        current_hp: i32,
        current_ds: i32,
        current_xgauge: i32,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| {
            c.current_hp = current_hp.clamp(0, c.hp);
            c.current_ds = current_ds.clamp(0, c.ds);
            c.current_xgauge = current_xgauge.max(0);
        })
    }

    async fn update_tamer_xai_resources(
        &self,
        character_id: u64,
        current_xgauge: i32,
        current_xcrystals: i16,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| {
            c.current_xgauge = current_xgauge.max(0);
            c.current_xcrystals = current_xcrystals.max(0);
        })
    }

    async fn update_inventory_bits(&self, character_id: u64, bits: i64) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| {
            c.inventory_bits = bits.max(0);
            c.inventory.bits = c.inventory_bits;
        })
    }

    async fn update_currencies(&self, character_id: u64, premium: i32, silk: i32) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| {
            c.premium = premium.max(0);
            c.silk = silk.max(0);
        })
    }

    async fn update_seal_list(
        &self,
        character_id: u64,
        seal_list: odmo_types::SealListSnapshot,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| c.seal_list = seal_list)
    }

    async fn update_active_buffs(
        &self,
        character_id: u64,
        buffs: Vec<odmo_types::ActiveBuffSnapshot>,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| c.active_buffs = buffs)
    }

    async fn update_deck_buff(&self, character_id: u64, deck_buff_id: i32) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| {
            c.active_deck_buff = deck_buff_id;
            c.deck_buff_id = deck_buff_id;
        })
    }

    async fn update_reward_storage(
        &self,
        character_id: u64,
        items: Vec<odmo_types::ItemRecord>,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| c.reward_storage = items)
    }

    async fn update_gift_storage(
        &self,
        character_id: u64,
        items: Vec<odmo_types::ItemRecord>,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| c.gift_storage = items)
    }

    async fn claim_account_warehouse_item(
        &self,
        character_id: u64,
        warehouse_slot: usize,
    ) -> anyhow::Result<odmo_application::character::AccountWarehouseClaimOutcome> {
        use odmo_application::character::AccountWarehouseClaimOutcome;
        let mut state = self.state.write().expect("repository poisoned");
        let target_account_id = state
            .characters_by_account
            .iter()
            .find_map(|(acc_id, chars)| {
                chars
                    .iter()
                    .any(|c| c.id == character_id)
                    .then_some(*acc_id)
            });
        let Some(acc_id) = target_account_id else {
            return Ok(AccountWarehouseClaimOutcome::EmptyOrInvalid);
        };
        let Some(characters) = state.characters_by_account.get_mut(&acc_id) else {
            return Ok(AccountWarehouseClaimOutcome::EmptyOrInvalid);
        };
        let Some(ch_pos) = characters.iter().position(|c| c.id == character_id) else {
            return Ok(AccountWarehouseClaimOutcome::EmptyOrInvalid);
        };
        let mut warehouse = characters[ch_pos]
            .account_warehouse
            .clone()
            .unwrap_or_else(|| odmo_types::InventorySnapshot {
                bits: 0,
                size: 49,
                items: Vec::new(),
            });
        if warehouse_slot >= warehouse.items.len() || warehouse.items[warehouse_slot].item_id <= 0 {
            return Ok(AccountWarehouseClaimOutcome::EmptyOrInvalid);
        }
        let Some(target_slot) = characters[ch_pos]
            .inventory
            .items
            .iter()
            .position(|i| i.item_id == 0)
        else {
            return Ok(AccountWarehouseClaimOutcome::InventoryFull);
        };
        let claimed = std::mem::replace(
            &mut warehouse.items[warehouse_slot],
            odmo_types::ItemRecord::new(0, 0),
        );
        characters[ch_pos].inventory.items[target_slot] = claimed.clone();
        for ch in characters.iter_mut() {
            ch.account_warehouse = Some(warehouse.clone());
            ch.account_warehouse_size = warehouse.size;
        }
        self.persist(&state)?;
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
        let mut state = self.state.write().expect("repository poisoned");
        for characters in state.characters_by_account.values_mut() {
            if let Some(ch) = characters.iter_mut().find(|c| c.id == character_id) {
                if gift_slot >= ch.gift_storage.len() || ch.gift_storage[gift_slot].item_id <= 0 {
                    return Ok(false);
                }
                let Some(target_slot) = ch.inventory.items.iter().position(|i| i.item_id == 0)
                else {
                    return Ok(false);
                };
                let claimed = std::mem::replace(
                    &mut ch.gift_storage[gift_slot],
                    odmo_types::ItemRecord::new(0, 0),
                );
                ch.inventory.items[target_slot] = claimed;
                self.persist(&state)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn update_npc_repurchase_log(
        &self,
        character_id: u64,
        items: Vec<odmo_types::ItemRecord>,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| c.npc_repurchase_log = items)
    }

    async fn update_tamer_shop(
        &self,
        character_id: u64,
        listings: Vec<odmo_types::ConsignedShopListing>,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| c.tamer_shop_listings = listings)
    }

    async fn consign_buy_from_seller(
        &self,
        seller_id: u64,
        item_id: i32,
        amount: i32,
        total_cost: i64,
    ) -> anyhow::Result<bool> {
        // One state acquisition spans the stock check, the listing deduction
        // and the seller bit credit, so two concurrent buyers cannot both
        // observe and spend the same listing stock.
        let mut state = self.state.write().expect("repository poisoned");
        for characters in state.characters_by_account.values_mut() {
            if let Some(character) = characters.iter_mut().find(|c| c.id == seller_id) {
                let Some(listing) = character
                    .tamer_shop_listings
                    .iter_mut()
                    .find(|l| l.item_id == item_id && i32::from(l.amount) >= amount)
                else {
                    return Ok(false);
                };
                listing.amount = (i32::from(listing.amount) - amount).max(0) as i16;
                character.tamer_shop_listings.retain(|l| l.amount > 0);
                character.inventory_bits = character.inventory_bits.saturating_add(total_cost);
                self.persist(&state)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn update_season_pass(
        &self,
        character_id: u64,
        state: odmo_types::SeasonPassState,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| c.season_pass = state)
    }

    async fn update_partner_resources(
        &self,
        character_id: u64,
        current_hp: i32,
        current_ds: i32,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| {
            c.partner_current_hp = current_hp.clamp(0, c.partner_hp);
            c.partner_current_ds = current_ds.clamp(0, c.partner_ds);
            if let Some(slot) = c
                .partner_slots
                .iter_mut()
                .find(|p| p.slot == c.partner_current_slot)
            {
                slot.current_hp = c.partner_current_hp;
                slot.current_ds = c.partner_current_ds;
            }
        })
    }

    async fn update_partner_name(&self, character_id: u64, new_name: &str) -> anyhow::Result<()> {
        let new_name = new_name.to_string();
        self.mutate_character(character_id, move |c| {
            c.partner_name = new_name.clone();
            if let Some(slot) = c
                .partner_slots
                .iter_mut()
                .find(|p| p.slot == c.partner_current_slot)
            {
                slot.name = new_name;
            }
        })
    }

    async fn update_partner_memory_skills(
        &self,
        character_id: u64,
        skills: [i32; 4],
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| c.partner_memory_skills = skills)
    }

    async fn update_character_experience(
        &self,
        character_id: u64,
        tamer_level: u8,
        tamer_exp: i64,
        partner_level: u8,
        partner_exp: i64,
    ) -> anyhow::Result<()> {
        self.mutate_character(character_id, |c| {
            c.level = tamer_level.max(1);
            c.current_experience = tamer_exp.max(0);
            c.partner_level = partner_level.max(1);
            c.partner_current_experience = partner_exp.max(0);
            if let Some(slot) = c
                .partner_slots
                .iter_mut()
                .find(|p| p.slot == c.partner_current_slot)
            {
                slot.level = c.partner_level;
            }
        })
    }

    async fn union_hack_slots(&self, character_id: u64) -> anyhow::Result<Vec<UnionHackSlotRow>> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state
            .characters_by_account
            .values()
            .flatten()
            .find(|c| c.id == character_id)
            .map(|c| c.union_hack_slots.clone())
            .unwrap_or_default())
    }

    async fn update_union_hack_slot(
        &self,
        character_id: u64,
        slot: u8,
        part_id: i32,
        grade: i16,
    ) -> anyhow::Result<bool> {
        let idx = usize::from(slot);
        let mut state = self.state.write().expect("repository poisoned");
        for characters in state.characters_by_account.values_mut() {
            if let Some(ch) = characters.iter_mut().find(|c| c.id == character_id) {
                if idx >= ch.union_hack_slots.len() {
                    if idx >= 16 {
                        return Ok(false);
                    }
                    ch.union_hack_slots
                        .resize_with(idx + 1, UnionHackSlotRow::default);
                }
                if ch.union_hack_slots[idx].locked {
                    anyhow::bail!(
                        "union hack slot {slot} is locked on character_id={character_id}"
                    );
                }
                ch.union_hack_slots[idx].part_id = part_id;
                ch.union_hack_slots[idx].grade = grade;
                self.persist(&state)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn search_characters_by_name(
        &self,
        name_fragment: &str,
        limit: u32,
    ) -> anyhow::Result<Vec<CharacterSummary>> {
        let state = self.state.read().expect("repository poisoned");
        let needle = name_fragment.to_ascii_lowercase();
        let limit = limit.max(1) as usize;
        Ok(state
            .characters_by_account
            .values()
            .flatten()
            .filter(|c| c.name.to_ascii_lowercase().contains(&needle))
            .take(limit)
            .cloned()
            .collect())
    }
}

#[async_trait::async_trait]
impl CharacterAccountRepository for JsonRepository {
    async fn account_by_id(&self, account_id: AccountId) -> anyhow::Result<Option<Account>> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state
            .accounts
            .values()
            .find(|account| account.id == account_id)
            .cloned())
    }
}

#[async_trait::async_trait]
impl MapMobRepository for JsonRepository {
    async fn mobs_by_map(&self, map_id: i16, channel: u8) -> anyhow::Result<Vec<MobSummary>> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state
            .mobs_by_map
            .get(&map_key(map_id, channel))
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
        let mut state = self.state.write().expect("repository poisoned");
        if let Some(mobs) = state.mobs_by_map.get_mut(&map_key(map_id, channel))
            && let Some(mob) = mobs.iter_mut().find(|mob| mob.handler == handler)
        {
            mob.current_hp = current_hp.max(0);
            self.persist(&state)?;
        }
        Ok(())
    }
}

#[async_trait::async_trait]
impl MapDropRepository for JsonRepository {
    async fn drops_by_map(&self, map_id: i16, channel: u8) -> anyhow::Result<Vec<DropSummary>> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state
            .drops_by_map
            .get(&map_key(map_id, channel))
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
        let mut state = self.state.write().expect("repository poisoned");
        let Some((account_id, character_index)) =
            state
                .characters_by_account
                .iter()
                .find_map(|(account_id, characters)| {
                    characters
                        .iter()
                        .position(|character| character.id == character_id)
                        .map(|index| (*account_id, index))
                })
        else {
            return Ok(DropCollectionResult::Missing);
        };
        let character_snapshot = state
            .characters_by_account
            .get(&account_id)
            .and_then(|characters| characters.get(character_index))
            .cloned()
            .expect("character should exist");
        let kind = drop_handler >> 16;
        let Some(drop_index) = state
            .drops_by_map
            .get(&map_key(map_id, channel))
            .and_then(|drops| {
                drops.iter().position(|drop| {
                    drop.handler == drop_handler
                        || ((kind == 3 || kind == 0)
                            && (drop.handler & 0xFFFF) == (drop_handler & 0xFFFF))
                })
            })
        else {
            return Ok(DropCollectionResult::Missing);
        };

        let drop = state
            .drops_by_map
            .get(&map_key(map_id, channel))
            .and_then(|drops| drops.get(drop_index))
            .cloned()
            .map(apply_runtime_drop_state)
            .expect("drop should exist");

        if drop.collected {
            state
                .drops_by_map
                .get_mut(&map_key(map_id, channel))
                .expect("drop map should exist")
                .remove(drop_index);
            self.persist(&state)?;
            return Ok(DropCollectionResult::Missing);
        }

        if map_distance(character_snapshot.x, character_snapshot.y, drop.x, drop.y) >= 18_001 {
            return Ok(DropCollectionResult::TooFarAway);
        }

        if drop.owner_id != 0 && drop.owner_id != character_id && !drop.no_owner {
            return Ok(DropCollectionResult::NotTheOwner);
        }

        if drop.bits_drop {
            let updated_character = {
                let character = state
                    .characters_by_account
                    .get_mut(&account_id)
                    .and_then(|characters| characters.get_mut(character_index))
                    .expect("character should exist");
                character.inventory.bits += i64::from(drop.amount.max(0));
                character.inventory_bits += i64::from(drop.amount.max(0));
                character.clone()
            };
            state
                .drops_by_map
                .get_mut(&map_key(map_id, channel))
                .expect("drop map should exist")
                .remove(drop_index);
            self.persist(&state)?;
            return Ok(DropCollectionResult::BitsCollected {
                drop: drop.clone(),
                amount: drop.amount,
                character: updated_character,
            });
        }

        let updated_character = {
            let character = state
                .characters_by_account
                .get_mut(&account_id)
                .and_then(|characters| characters.get_mut(character_index))
                .expect("character should exist");
            if !add_inventory_item(
                &mut character.inventory.items,
                character.inventory.size,
                &drop,
            ) {
                return Ok(DropCollectionResult::InventoryFull);
            }
            character.clone()
        };

        state
            .drops_by_map
            .get_mut(&map_key(map_id, channel))
            .expect("drop map should exist")
            .remove(drop_index);
        self.persist(&state)?;
        Ok(DropCollectionResult::ItemCollected {
            drop: drop.clone(),
            item_id: drop.item_id,
            amount: drop.amount.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            character: updated_character,
        })
    }

    async fn spawn_drop(&self, mut drop: DropSummary) -> anyhow::Result<DropSummary> {
        let mut state = self.state.write().expect("repository poisoned");
        let next_id = state
            .drops_by_map
            .values()
            .flatten()
            .map(|existing| existing.id)
            .max()
            .unwrap_or(500)
            .saturating_add(1);
        let key = map_key(drop.map_id, drop.channel);
        let entry = state.drops_by_map.entry(key).or_default();
        let next_handler = entry
            .iter()
            .map(|existing| existing.handler & 0xFFFF)
            .max()
            .map_or(49_200, |h| h.saturating_add(1).max(49_200));
        drop.id = next_id;
        drop.handler = if next_handler > 65_000 {
            49_200 + ((next_id % 15_000) as u32)
        } else {
            next_handler
        };
        entry.push(drop.clone());
        self.persist(&state)?;
        Ok(drop)
    }
}

#[async_trait::async_trait]
impl PortalRepository for JsonRepository {
    async fn portal_by_id(&self, portal_id: i32) -> anyhow::Result<Option<PortalDefinition>> {
        let state = self.state.read().expect("repository poisoned");
        let portals = if state.portals.is_empty() {
            get_portal_definitions()
        } else {
            state.portals.clone()
        };
        Ok(portals.into_iter().find(|p| p.id == portal_id))
    }
}

#[async_trait::async_trait]
impl MailRepository for JsonRepository {
    async fn list_mails_by_character(&self, character_id: u64) -> anyhow::Result<Vec<MailRecord>> {
        let state = self.state.read().expect("repository poisoned");
        let mut mails: Vec<MailRecord> = state
            .mails
            .iter()
            .filter(|m| m.recipient_character_id == character_id)
            .cloned()
            .collect();
        mails.sort_by(|a, b| {
            b.created_at_unix
                .cmp(&a.created_at_unix)
                .then_with(|| b.id.cmp(&a.id))
        });
        Ok(mails)
    }

    async fn mail_by_id(&self, character_id: u64, mail_id: u64) -> anyhow::Result<Option<MailRecord>> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state
            .mails
            .iter()
            .find(|m| m.id == mail_id && m.recipient_character_id == character_id)
            .cloned())
    }

    async fn create_mail(&self, mut mail: MailRecord) -> anyhow::Result<MailRecord> {
        let mut state = self.state.write().expect("repository poisoned");
        let max_existing = state.mails.iter().map(|m| m.id).max().unwrap_or(0);
        let next_id = state.next_mail_id.max(max_existing.saturating_add(1)).max(1);
        mail.id = next_id;
        state.next_mail_id = next_id.saturating_add(1);
        state.mails.push(mail.clone());
        self.persist(&state)?;
        Ok(mail)
    }

    async fn mark_mail_read(
        &self,
        character_id: u64,
        mail_id: u64,
    ) -> anyhow::Result<Option<MailRecord>> {
        let mut state = self.state.write().expect("repository poisoned");
        let mut found = None;
        let mut dirty = false;
        if let Some(mail) = state
            .mails
            .iter_mut()
            .find(|m| m.id == mail_id && m.recipient_character_id == character_id)
        {
            if !mail.is_read {
                mail.is_read = true;
                dirty = true;
            }
            found = Some(mail.clone());
        }
        if dirty {
            self.persist(&state)?;
        }
        Ok(found)
    }

    async fn withdraw_mail_attachments(
        &self,
        character_id: u64,
        mail_id: u64,
    ) -> anyhow::Result<Option<MailRecord>> {
        let mut state = self.state.write().expect("repository poisoned");
        let Some(mail) = state
            .mails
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
        self.persist(&state)?;
        Ok(Some(pre))
    }

    async fn delete_mails(
        &self,
        character_id: u64,
        mail_ids: &[u64],
    ) -> anyhow::Result<(Vec<u64>, Vec<u64>)> {
        let mut state = self.state.write().expect("repository poisoned");
        let mut removed = Vec::new();
        let mut failed = Vec::new();
        for &mail_id in mail_ids {
            if let Some(pos) = state
                .mails
                .iter()
                .position(|m| m.id == mail_id && m.recipient_character_id == character_id)
            {
                let rec = &state.mails[pos];
                if !rec.has_withdrawn && (rec.bits > 0 || !rec.items.is_empty()) {
                    failed.push(mail_id);
                } else {
                    state.mails.remove(pos);
                    removed.push(mail_id);
                }
            } else {
                failed.push(mail_id);
            }
        }
        if !removed.is_empty() {
            self.persist(&state)?;
        }
        Ok((removed, failed))
    }

    async fn purge_expired_mails(&self, character_id: u64, now_unix: u32) -> anyhow::Result<Vec<u64>> {
        let mut state = self.state.write().expect("repository poisoned");
        let mut expired = Vec::new();
        state.mails.retain(|m| {
            let drop = m.recipient_character_id == character_id
                && m.expires_at_unix > 0
                && m.expires_at_unix <= now_unix;
            if drop {
                expired.push(m.id);
            }
            !drop
        });
        if !expired.is_empty() {
            self.persist(&state)?;
        }
        Ok(expired)
    }
}

#[async_trait::async_trait]
impl odmo_application::Feature14Repository for JsonRepository {
    async fn upsert_damage_skin(
        &self,
        character_id: u64,
        _skin_type: i16,
        skin_id: i32,
        _equipped_slot: Option<i16>,
    ) -> anyhow::Result<()> {
        let mut state = self.state.write().expect("repository poisoned");
        for characters in state.characters_by_account.values_mut() {
            if let Some(character) = characters.iter_mut().find(|c| c.id == character_id) {
                character.damage_skin_id = skin_id;
                break;
            }
        }
        self.persist(&state)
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
impl GuildRepository for JsonRepository {
    async fn load_guilds(&self) -> anyhow::Result<Vec<GuildSnapshot>> {
        let state = self.state.read().expect("repository poisoned");
        let mut guilds: HashMap<u32, GuildSnapshot> = state.guilds.clone();
        for character in state.characters_by_account.values().flatten() {
            if let Some(guild) = &character.guild {
                guilds.entry(guild.id).or_insert_with(|| guild.clone());
            }
        }
        let mut sorted: Vec<GuildSnapshot> = guilds.into_values().collect();
        sorted.sort_by_key(|g| g.id);
        Ok(sorted)
    }

    async fn save_guild(&self, guild: &GuildSnapshot) -> anyhow::Result<()> {
        let mut state = self.state.write().expect("repository poisoned");
        state.guilds.insert(guild.id, guild.clone());
        let member_ids: std::collections::HashSet<u64> =
            guild.members.iter().map(|m| m.character_id).collect();
        for character in state.characters_by_account.values_mut().flatten() {
            if member_ids.contains(&character.id) {
                character.guild = Some(guild.clone());
            } else if character.guild.as_ref().is_some_and(|g| g.id == guild.id) {
                character.guild = None;
            }
        }
        self.persist(&state)?;
        Ok(())
    }

    async fn delete_guild(&self, guild_id: u32, member_ids: &[u64]) -> anyhow::Result<()> {
        let mut state = self.state.write().expect("repository poisoned");
        state.guilds.remove(&guild_id);
        for character in state.characters_by_account.values_mut().flatten() {
            if character.guild.as_ref().is_some_and(|g| g.id == guild_id)
                || member_ids.contains(&character.id)
            {
                character.guild = None;
            }
        }
        self.persist(&state)?;
        Ok(())
    }
}

pub(crate) fn get_portal_definitions() -> Vec<PortalDefinition> {
    vec![
        PortalDefinition {
            id: 3004,
            is_local: false,
            destination_map_id: 105,
            destination_x: 46_521,
            destination_y: 3_374,
        },
        PortalDefinition {
            id: 4001,
            is_local: false,
            destination_map_id: 105,
            destination_x: 39_375,
            destination_y: 30_935,
        },
        PortalDefinition {
            id: 10001,
            is_local: false,
            destination_map_id: 102,
            destination_x: 32_615,
            destination_y: 14_930,
        },
        PortalDefinition {
            id: 10002,
            is_local: false,
            destination_map_id: 3,
            destination_x: 18_086,
            destination_y: 18_874,
        },
        PortalDefinition {
            id: 20001,
            is_local: false,
            destination_map_id: 1303,
            destination_x: 68_321,
            destination_y: 39_426,
        },
        PortalDefinition {
            id: 20002,
            is_local: false,
            destination_map_id: 1303,
            destination_x: 68_321,
            destination_y: 39_426,
        },
        PortalDefinition {
            id: 105001,
            is_local: false,
            destination_map_id: 3,
            destination_x: 19_981,
            destination_y: 14_501,
        },
        PortalDefinition {
            id: 105002,
            is_local: false,
            destination_map_id: 110,
            destination_x: 8_802,
            destination_y: 20_706,
        },
        PortalDefinition {
            id: 110001,
            is_local: false,
            destination_map_id: 105,
            destination_x: 20_241,
            destination_y: 35_120,
        },
        PortalDefinition {
            id: 200002,
            is_local: false,
            destination_map_id: 105,
            destination_x: 14_776,
            destination_y: 9_719,
        },
    ]
}

#[async_trait::async_trait]
impl NpcShopRepository for JsonRepository {
    async fn shop_by_npc(&self, npc_id: i32, map_id: i16) -> anyhow::Result<Option<NpcShopDefinition>> {
        Ok(get_npc_shops()
            .into_iter()
            .find(|s| s.npc_id == npc_id && s.map_id == map_id))
    }
}

#[async_trait::async_trait]
impl DigiSummonRepository for JsonRepository {
    async fn digi_summon_products(&self) -> anyhow::Result<Vec<DigiSummonProduct>> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state.digi_summon_products.clone())
    }
}

#[async_trait::async_trait]
impl ExtraEvolutionRepository for JsonRepository {
    async fn extra_evolution_npcs(&self) -> anyhow::Result<Vec<ExtraEvolutionNpc>> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state.extra_evolution_npcs.clone())
    }
}

#[async_trait::async_trait]
impl EvolutionAssetRepository for JsonRepository {
    async fn evolution_assets(&self) -> anyhow::Result<Vec<EvolutionAsset>> {
        load_evolution_asset_catalog()
    }
}

#[async_trait::async_trait]
impl ItemAssetRepository for JsonRepository {
    async fn item_assets(&self) -> anyhow::Result<Vec<ItemAsset>> {
        load_item_asset_catalog()
    }
}

#[async_trait::async_trait]
impl DigimonAssetRepository for JsonRepository {
    async fn digimon_assets(&self) -> anyhow::Result<Vec<DigimonAsset>> {
        load_digimon_asset_catalog()
    }
}

#[async_trait::async_trait]
impl DigiCombineRepository for JsonRepository {
    async fn digi_combine_catalog(&self) -> anyhow::Result<DigiCombineCatalog> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state.digi_combine_catalog.clone())
    }
}

#[async_trait::async_trait]
impl UnionCombineRepository for JsonRepository {
    async fn union_combine_catalog(&self) -> anyhow::Result<UnionCombineCatalog> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state.union_combine_catalog.clone())
    }
}

#[async_trait::async_trait]
impl RandomBoxRepository for JsonRepository {
    async fn random_box_rewards(&self) -> anyhow::Result<Vec<RandomBoxReward>> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state.random_box_rewards.clone())
    }

    async fn random_box_products(&self) -> anyhow::Result<Vec<RandomBoxProduct>> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state.random_box_products.clone())
    }

    async fn random_box_product(&self, product_id: i32) -> anyhow::Result<Option<RandomBoxProduct>> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state
            .random_box_products
            .iter()
            .find(|product| product.product_id == product_id)
            .cloned())
    }
}

#[async_trait::async_trait]
impl CashShopRepository for JsonRepository {
    async fn cash_shop_real_price(&self, product_id: i32) -> anyhow::Result<Option<i32>> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state.cash_shop_prices.get(&product_id).copied())
    }

    async fn cash_shop_product_items(
        &self,
        product_id: i32,
    ) -> anyhow::Result<Vec<odmo_types::CashShopProductItem>> {
        let state = self.state.read().expect("repository poisoned");
        Ok(state
            .cash_shop_product_items
            .iter()
            .filter(|item| item.product_id == product_id)
            .cloned()
            .collect())
    }

    async fn try_consume_cash_shop_order(
        &self,
        character_id: u64,
        order_id: u64,
        _purchased_at_unix: u64,
    ) -> anyhow::Result<bool> {
        let mut state = self.state.write().expect("repository poisoned");
        Ok(state.cash_shop_consumed_orders.insert((character_id, order_id)))
    }
}

pub(crate) fn smoke_tamer_inventory() -> odmo_types::InventorySnapshot {
    let mut items = vec![odmo_types::ItemRecord::default(); 30];
    items[0] = odmo_types::ItemRecord::new(5101, 1);
    items[1] = odmo_types::ItemRecord::new(90_101, 1);
    items[2] = odmo_types::ItemRecord::new(5102, 5);
    items[3] = odmo_types::ItemRecord::new(4811, 5);
    items[4] = odmo_types::ItemRecord::new(5832, 1);
    let mut costume = odmo_types::ItemRecord::new(79_828, 1);
    // Pre-bind costume so equip choreography skips the client's bind-confirmation modal.
    costume.record[8] = 1;
    items[5] = costume;
    items[6] = odmo_types::ItemRecord::new(5101, 9);
    items[12] = odmo_types::ItemRecord::new(7001, 2);
    items[13] = odmo_types::ItemRecord::new(8101, 20);
    items[14] = odmo_types::ItemRecord::new(41_001, 1);
    items[15] = odmo_types::ItemRecord::new(41_001, 1);
    items[16] = odmo_types::ItemRecord::new(5061, 2);
    odmo_types::InventorySnapshot {
        bits: 500_000,
        size: 30,
        items,
    }
}

pub(crate) fn smoke_tamer_quest_progress() -> odmo_types::QuestProgressSnapshot {
    let mut progress = odmo_types::QuestProgressSnapshot::default();
    for quest_id in [4020i32, 4021, 4022, 4023, 361] {
        let bit_index = (quest_id - 1) as usize;
        progress.completed_data[bit_index / 32] |= 1i32 << (bit_index % 32);
    }
    progress
}

fn evo_unit(evolution_type: i32, unlocked: u8, with_starter_skills: bool) -> odmo_types::PartnerEvolutionSnapshot {
    odmo_types::PartnerEvolutionSnapshot {
        evolution_type,
        unlocked,
        skill_points: if with_starter_skills { 5 } else { 0 },
        skill_levels: if with_starter_skills {
            vec![1, 1, 1, 0, 0, 0, 0]
        } else {
            vec![0; 7]
        },
        max_skill_levels: if with_starter_skills {
            vec![15, 15, 15, 0, 0, 0, 0]
        } else {
            vec![0; 7]
        },
        ..odmo_types::PartnerEvolutionSnapshot::default()
    }
}

pub(crate) fn smoke_tamer_partner_slots() -> Vec<PartnerSlotSnapshot> {
    vec![
        PartnerSlotSnapshot {
            slot: 1,
            digimon_type: DEFAULT_PARTNER_MODEL_ID,
            model: DEFAULT_PARTNER_MODEL_ID,
            level: 11,
            name: "Agumon".to_string(),
            evolutions: vec![
                evo_unit(31_001, 1, true),
                evo_unit(41_004, 1, true),
                evo_unit(51_007, 0, false),
                evo_unit(61_011, 0, false),
                evo_unit(41_046, 0, false),
                evo_unit(51_047, 0, false),
                evo_unit(61_042, 0, false),
                evo_unit(51_024, 0, false),
                evo_unit(71_015, 0, false),
            ],
            ..PartnerSlotSnapshot::default()
        },
        PartnerSlotSnapshot {
            slot: 2,
            digimon_type: DEFAULT_GM_PARTNER_MODEL_ID,
            model: DEFAULT_GM_PARTNER_MODEL_ID,
            level: 11,
            name: "Gabumon".to_string(),
            evolutions: vec![
                evo_unit(31_002, 1, true),
                evo_unit(41_005, 1, true),
                evo_unit(51_009, 0, false),
                evo_unit(61_013, 0, false),
                evo_unit(31_041, 0, false),
            ],
            ..PartnerSlotSnapshot::default()
        },
    ]
}

fn shop_item(item_id: i32, buy_price: i32, sell_price: i32) -> NpcShopItem {
    NpcShopItem {
        item_id,
        buy_price,
        sell_price,
        item_index: 0,
        barter_item_id: 0,
        barter_count: 0,
    }
}

pub(crate) fn get_npc_shops() -> Vec<NpcShopDefinition> {
    vec![
        NpcShopDefinition {
            npc_id: 90921,
            map_id: DEFAULT_START_MAP_ID,
            shop_type: 1,
            items: vec![shop_item(40001, 100, 10)],
        },
        NpcShopDefinition {
            npc_id: 90924,
            map_id: DEFAULT_START_MAP_ID,
            shop_type: 1,
            items: vec![
                shop_item(12001, 1000, 100),
                shop_item(12008, 1000, 100),
                shop_item(12015, 1000, 100),
                shop_item(12022, 1000, 100),
                shop_item(12029, 1000, 100),
                shop_item(12036, 1000, 100),
                shop_item(14001, 1000, 100),
                shop_item(14007, 1000, 100),
                shop_item(14013, 1000, 100),
                shop_item(14019, 1000, 100),
                shop_item(14025, 1000, 100),
                shop_item(14031, 1000, 100),
                shop_item(102, 200, 20),
                shop_item(104, 400, 40),
                shop_item(106, 800, 80),
                shop_item(111, 4000, 400),
                shop_item(203, 400, 40),
                shop_item(205, 800, 80),
                shop_item(207, 4000, 400),
                shop_item(302, 200, 20),
                shop_item(304, 400, 40),
                shop_item(306, 800, 80),
                shop_item(311, 4000, 400),
                shop_item(401, 1000, 100),
                shop_item(501, 400, 40),
                shop_item(503, 800, 80),
                shop_item(508, 4000, 400),
            ],
        },
        NpcShopDefinition {
            npc_id: 90927,
            map_id: DEFAULT_START_MAP_ID,
            shop_type: 1,
            items: vec![
                shop_item(9000, 2000, 100),
                shop_item(19999, 1000, 1),
                shop_item(47759, 10000, 1),
                shop_item(47761, 10000, 1),
                shop_item(47757, 10000, 1),
            ],
        },
        NpcShopDefinition {
            npc_id: 90932,
            map_id: DEFAULT_START_MAP_ID,
            shop_type: 1,
            items: vec![
                shop_item(9000, 2000, 100),
                shop_item(19999, 1000, 1),
                shop_item(47759, 10000, 1),
                shop_item(47761, 10000, 1),
                shop_item(47757, 10000, 1),
            ],
        },
        NpcShopDefinition {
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
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct WorldSnapshot {
    pub(crate) accounts: HashMap<String, Account>,
    pub(crate) servers: Vec<ServerDescriptor>,
    pub(crate) characters_by_account: HashMap<AccountId, Vec<CharacterSummary>>,
    #[serde(default)]
    pub(crate) world_boss_respawns: Vec<odmo_types::WorldBossRespawnEntry>,
    pub(crate) mobs_by_map: HashMap<String, Vec<MobSummary>>,
    pub(crate) drops_by_map: HashMap<String, Vec<DropSummary>>,
    pub(crate) digi_summon_products: Vec<DigiSummonProduct>,
    pub(crate) extra_evolution_npcs: Vec<ExtraEvolutionNpc>,
    pub(crate) digi_combine_catalog: DigiCombineCatalog,
    pub(crate) union_combine_catalog: UnionCombineCatalog,
    pub(crate) random_box_rewards: Vec<RandomBoxReward>,
    #[serde(default)]
    pub(crate) random_box_products: Vec<RandomBoxProduct>,
    #[serde(default)]
    pub(crate) cash_shop_prices: HashMap<i32, i32>,
    #[serde(default)]
    pub(crate) cash_shop_consumed_orders: HashSet<(u64, u64)>,
    #[serde(default)]
    pub(crate) cash_shop_product_items: Vec<odmo_types::CashShopProductItem>,
    pub(crate) resource_hash_hex: Option<String>,
    #[serde(default)]
    pub(crate) mails: Vec<MailRecord>,
    #[serde(default)]
    pub(crate) next_mail_id: u64,
    #[serde(default)]
    pub(crate) guilds: HashMap<u32, GuildSnapshot>,
    #[serde(default)]
    pub(crate) portals: Vec<PortalDefinition>,
}

impl WorldSnapshot {
    fn demo() -> Self {
        let now = current_unix_timestamp();
        let mut accounts = HashMap::new();
        accounts.insert(
            "admin".to_string(),
            Account {
                id: 1,
                username: "admin".to_string(),
                password_hash: "admin".to_string(),
                email: "admin@odmo.local".to_string(),
                access_level: AccessLevel::Administrator,
                secondary_password: Some("4321".to_string()),
                suspension: None,
            },
        );
        accounts.insert(
            "gm".to_string(),
            Account {
                id: 2,
                username: "gm".to_string(),
                password_hash: "gm".to_string(),
                email: "gm@odmo.local".to_string(),
                access_level: AccessLevel::GameMaster,
                secondary_password: Some("4321".to_string()),
                suspension: None,
            },
        );
        accounts.insert(
            "banned".to_string(),
            Account {
                id: 3,
                username: "banned".to_string(),
                password_hash: "banned".to_string(),
                email: "banned@odmo.local".to_string(),
                access_level: AccessLevel::Player,
                secondary_password: None,
                suspension: Some(AccountSuspension {
                    remaining_seconds: 3_600,
                    reason: "Policy violation".to_string(),
                }),
            },
        );
        // Default smoke account used by Tools/client-testing/Run-ClientSmokeTest.ps1
        // (its -Username default is "ODMO" / "123456"). Ships with a bound partner
        // so the native auto-login + direct-character-select gate passes.
        accounts.insert(
            "ODMO".to_string(),
            Account {
                id: 4,
                username: "ODMO".to_string(),
                password_hash: "123456".to_string(),
                email: "smoke@odmo.local".to_string(),
                access_level: AccessLevel::Player,
                secondary_password: None,
                suspension: None,
            },
        );

        Self {
            accounts,
            servers: vec![
                ServerDescriptor {
                    id: 1,
                    name: "ODMO Alpha".to_string(),
                    maintenance: false,
                    overloaded: false,
                    is_new: true,
                    character_count: 0,
                },
                ServerDescriptor {
                    id: 2,
                    name: "ODMO Beta".to_string(),
                    maintenance: false,
                    overloaded: false,
                    is_new: false,
                    character_count: 0,
                },
            ],
            world_boss_respawns: Vec::new(),
            characters_by_account: HashMap::from([
                (
                    1,
                    vec![CharacterSummary {
                        id: 100,
                        account_id: 1,
                        slot: 0,
                        name: "AdminTamer".to_string(),
                        partner_current_slot: 1,
                        partner_current_type: DEFAULT_PARTNER_MODEL_ID,
                        partner_name: "Agumon".to_string(),
                        partner_slots: vec![
                            PartnerSlotSnapshot {
                                slot: 1,
                                digimon_type: DEFAULT_PARTNER_MODEL_ID,
                                model: DEFAULT_PARTNER_MODEL_ID,
                                name: "Agumon".to_string(),
                                ..PartnerSlotSnapshot::default()
                            },
                            PartnerSlotSnapshot {
                                slot: 2,
                                digimon_type: 31_002,
                                model: 31_002,
                                name: "Greymon".to_string(),
                                level: 11,
                                hp: 1_400,
                                ds: 1_200,
                                current_hp: 1_400,
                                current_ds: 1_200,
                                at: 150,
                                de: 120,
                                fs: 120,
                                ms: 260,
                                as_value: 950,
                                ..PartnerSlotSnapshot::default()
                            },
                        ],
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
                        partner_current_slot: 1,
                        partner_current_type: DEFAULT_GM_PARTNER_MODEL_ID,
                        partner_name: "Gabumon".to_string(),
                        partner_slots: vec![PartnerSlotSnapshot {
                            slot: 1,
                            digimon_type: DEFAULT_GM_PARTNER_MODEL_ID,
                            model: DEFAULT_GM_PARTNER_MODEL_ID,
                            name: "Gabumon".to_string(),
                            ..PartnerSlotSnapshot::default()
                        }],
                        general_handler: 12_000,
                        partner_handler: 22_000,
                        model: DEFAULT_GM_TAMER_MODEL_ID,
                        partner_model: DEFAULT_GM_PARTNER_MODEL_ID,
                        ..CharacterSummary::default()
                    }],
                ),
                (
                    4,
                    vec![CharacterSummary {
                        id: 300,
                        account_id: 4,
                        slot: 0,
                        name: "SmokeTamer".to_string(),
                        partner_current_slot: 1,
                        partner_current_type: DEFAULT_PARTNER_MODEL_ID,
                        partner_level: 11,
                        partner_name: "Agumon".to_string(),
                        partner_slots: smoke_tamer_partner_slots(),
                        general_handler: 13_000,
                        partner_handler: 23_000,
                        model: DEFAULT_TAMER_MODEL_ID,
                        partner_model: DEFAULT_PARTNER_MODEL_ID,
                        inventory_bits: 500_000,
                        inventory_size: 30,
                        inventory: smoke_tamer_inventory(),
                        quest_progress: smoke_tamer_quest_progress(),
                        ..CharacterSummary::default()
                    }],
                ),
            ]),
            mobs_by_map: HashMap::from([(
                map_key(DEFAULT_START_MAP_ID, 0),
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
                        x: DEFAULT_START_X + 225,
                        y: DEFAULT_START_Y + 125,
                        previous_x: DEFAULT_START_X + 205,
                        previous_y: DEFAULT_START_Y + 105,
                        current_hp: 3_000,
                        max_hp: 3_000,
                        ..MobSummary::default()
                    },
                    MobSummary {
                        id: 401,
                        map_id: DEFAULT_START_MAP_ID,
                        channel: 0,
                        handler: 34_001,
                        type_id: 40_391,
                        model: 41_039,
                        name: "Woodmon".to_string(),
                        level: 12,
                        x: DEFAULT_START_X + 416,
                        y: DEFAULT_START_Y + 225,
                        previous_x: DEFAULT_START_X + 386,
                        previous_y: DEFAULT_START_Y + 195,
                        ..MobSummary::default()
                    },
                ],
            )]),
            drops_by_map: HashMap::from([(
                map_key(DEFAULT_START_MAP_ID, 0),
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
                        x: DEFAULT_START_X + 76,
                        y: DEFAULT_START_Y + 55,
                        owner_expires_at_unix: now + 60,
                        expires_at_unix: now + 90,
                        bits_drop: true,
                        ..DropSummary::default()
                    },
                    DropSummary {
                        id: 501,
                        map_id: DEFAULT_START_MAP_ID,
                        channel: 0,
                        handler: 49_201,
                        owner_id: 0,
                        owner_handler: 0,
                        item_id: 5101,
                        amount: 1,
                        x: DEFAULT_START_X + 286,
                        y: DEFAULT_START_Y + 145,
                        owner_expires_at_unix: now.saturating_sub(5),
                        expires_at_unix: now + 30,
                        no_owner: true,
                        ..DropSummary::default()
                    },
                ],
            )]),
            digi_summon_products: vec![DigiSummonProduct {
                product_id: 9001,
                string_id: 10001,
                draw_count: 1,
                rank: 1,
                remaining_daily_limit: 0,
                icon: "digi_summon/sample_box.tga".to_string(),
                name: "Sample DigiSummon Box".to_string(),
                description: "Demo DigiSummon product used by the Rust smoke environment."
                    .to_string(),
                tickets: vec![
                    DigiSummonTicket {
                        item_id: DEMO_CATALOG_ITEM_A,
                        cost: 1,
                    },
                    DigiSummonTicket {
                        item_id: DEMO_CATALOG_ITEM_B,
                        cost: 10,
                    },
                ],
                rewards: vec![
                    DigiSummonReward {
                        item_list_id: 1,
                        item_id: 5101,
                        grade: 1,
                        amount: 1,
                        weight: 80,
                        group: 0,
                        group_code: 0,
                    },
                    DigiSummonReward {
                        item_list_id: 2,
                        item_id: 5102,
                        grade: 2,
                        amount: 1,
                        weight: 20,
                        group: 0,
                        group_code: 0,
                    },
                ],
            }],
            extra_evolution_npcs: vec![ExtraEvolutionNpc {
                npc_id: 91001,
                recipes: vec![
                    odmo_types::ExtraEvolutionRecipe {
                        exchange_type: 1,
                        object_id: 31_004,
                        material_type: 2,
                        need_material_value: 0,
                        price: 500,
                        way_type: 1,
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
                        exchange_type: 2,
                        object_id: 81_003,
                        material_type: 1,
                        need_material_value: 10,
                        price: 250,
                        way_type: 1,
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
            digi_combine_catalog: demo_combine_catalog(),
            union_combine_catalog: demo_combine_catalog(),
            random_box_rewards: vec![
                RandomBoxReward {
                    item_id: 5201,
                    amount: 1,
                    weight: 70,
                },
                RandomBoxReward {
                    item_id: 5202,
                    amount: 1,
                    weight: 25,
                },
                RandomBoxReward {
                    item_id: 5203,
                    amount: 2,
                    weight: 5,
                },
            ],
            random_box_products: demo_random_box_products(),
            cash_shop_prices: demo_cash_shop_prices(),
            cash_shop_consumed_orders: HashSet::new(),
            cash_shop_product_items: demo_cash_shop_product_items(),
            resource_hash_hex: Some("0123456789ABCDEF".to_string()),
            mails: Vec::new(),
            next_mail_id: 1,
            guilds: HashMap::new(),
            portals: get_portal_definitions(),
        }
    }
}

/// Demo cash shop prices with known entries so the offline JSON fallback
/// charges a server price instead of a client total.
fn demo_cash_shop_prices() -> HashMap<i32, i32> {
    let mut prices = HashMap::new();
    prices.insert(31_030_042, 185);
    prices.insert(21_020_001, 27);
    prices
}

/// Demo cash shop package contents for the offline JSON fallback. The box item
/// keeps the gacha flow exercisable without a database.
fn demo_cash_shop_product_items() -> Vec<odmo_types::CashShopProductItem> {
    vec![
        odmo_types::CashShopProductItem { product_id: 31_030_042, item_id: 79567, amount: 1 },
        odmo_types::CashShopProductItem { product_id: 21_020_001, item_id: 5004, amount: 1 },
    ]
}

/// Demo random box product catalog seeded from the byte-exact client box list
/// table so the offline JSON fallback matches the PG catalog row-for-row.
fn demo_random_box_products() -> Vec<RandomBoxProduct> {
    vec![
        RandomBoxProduct { product_id: 101, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 102, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 103, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 256 },
        RandomBoxProduct { product_id: 104, box_item_id: 151417, field_u16: 1, rate: 10, group_id: 256 },
        RandomBoxProduct { product_id: 105, box_item_id: 79567, field_u16: 2, rate: 130, group_id: 256 },
        RandomBoxProduct { product_id: 106, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 107, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 108, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 109, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 110, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 111, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 112, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 113, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 114, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 118, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 119, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 120, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 121, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 122, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 256 },
        RandomBoxProduct { product_id: 123, box_item_id: 79567, field_u16: 2, rate: 130, group_id: 256 },
        RandomBoxProduct { product_id: 124, box_item_id: 79567, field_u16: 2, rate: 130, group_id: 256 },
        RandomBoxProduct { product_id: 125, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 126, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 127, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 256 },
        RandomBoxProduct { product_id: 128, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 129, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 130, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 131, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 132, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 133, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 134, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 135, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 136, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 137, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 138, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 139, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 140, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 256 },
        RandomBoxProduct { product_id: 141, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 256 },
        RandomBoxProduct { product_id: 142, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 143, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 144, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 145, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 146, box_item_id: 79567, field_u16: 2, rate: 130, group_id: 256 },
        RandomBoxProduct { product_id: 147, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 148, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 149, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 150, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 151, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 256 },
        RandomBoxProduct { product_id: 152, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 153, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 154, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 155, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 156, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 157, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 256 },
        RandomBoxProduct { product_id: 158, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 159, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 160, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 161, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 162, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 163, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 164, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 165, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 166, box_item_id: 79568, field_u16: 1, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 167, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 168, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 169, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 170, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 171, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 256 },
        RandomBoxProduct { product_id: 172, box_item_id: 79567, field_u16: 2, rate: 130, group_id: 256 },
        RandomBoxProduct { product_id: 173, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 174, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 175, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 176, box_item_id: 79568, field_u16: 1, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 177, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 256 },
        RandomBoxProduct { product_id: 178, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 179, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 180, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 181, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 182, box_item_id: 79567, field_u16: 2, rate: 130, group_id: 256 },
        RandomBoxProduct { product_id: 183, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 184, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 185, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 186, box_item_id: 79568, field_u16: 1, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 187, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 188, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 189, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 190, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 191, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 192, box_item_id: 79567, field_u16: 2, rate: 130, group_id: 512 },
        RandomBoxProduct { product_id: 193, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 194, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 195, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 196, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 197, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 198, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 199, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 200, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 201, box_item_id: 151912, field_u16: 1, rate: 20, group_id: 256 },
        RandomBoxProduct { product_id: 202, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 203, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 204, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 205, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 206, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 207, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 208, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 209, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 210, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 211, box_item_id: 79567, field_u16: 2, rate: 130, group_id: 512 },
        RandomBoxProduct { product_id: 212, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 213, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 214, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 215, box_item_id: 79568, field_u16: 1, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 216, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 217, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 218, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 219, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 220, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 221, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 222, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 223, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 224, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 225, box_item_id: 79570, field_u16: 1, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 230, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 231, box_item_id: 79567, field_u16: 2, rate: 130, group_id: 512 },
        RandomBoxProduct { product_id: 232, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 233, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 234, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 235, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 236, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 237, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 238, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 239, box_item_id: 79568, field_u16: 1, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 240, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 241, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 242, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 243, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 244, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 245, box_item_id: 79567, field_u16: 2, rate: 130, group_id: 512 },
        RandomBoxProduct { product_id: 246, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 247, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 248, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 249, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 250, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 251, box_item_id: 79570, field_u16: 1, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 252, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 253, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 254, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 255, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 256, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 257, box_item_id: 79567, field_u16: 2, rate: 130, group_id: 512 },
        RandomBoxProduct { product_id: 258, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 259, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 260, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 261, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 262, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 263, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 264, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 265, box_item_id: 79568, field_u16: 1, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 266, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 267, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 268, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 269, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 270, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 271, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 272, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 273, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 274, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 275, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 276, box_item_id: 79567, field_u16: 2, rate: 130, group_id: 512 },
        RandomBoxProduct { product_id: 277, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 278, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 279, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 280, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 281, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 282, box_item_id: 79568, field_u16: 1, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 283, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 284, box_item_id: 79569, field_u16: 1, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 285, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 286, box_item_id: 79569, field_u16: 1, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 287, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 288, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 289, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 290, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 291, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 292, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 293, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 294, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 295, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 296, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 297, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 298, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 299, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 300, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 256 },
        RandomBoxProduct { product_id: 301, box_item_id: 79569, field_u16: 1, rate: 100, group_id: 256 },
        RandomBoxProduct { product_id: 302, box_item_id: 79568, field_u16: 1, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 303, box_item_id: 79567, field_u16: 2, rate: 130, group_id: 512 },
        RandomBoxProduct { product_id: 304, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 305, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 306, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 307, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 308, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 309, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 310, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 311, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 312, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 313, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 314, box_item_id: 79567, field_u16: 2, rate: 130, group_id: 512 },
        RandomBoxProduct { product_id: 315, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 316, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 317, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 318, box_item_id: 79568, field_u16: 1, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 319, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 322, box_item_id: 79570, field_u16: 1, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 323, box_item_id: 79569, field_u16: 1, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 324, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 325, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 326, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 327, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 328, box_item_id: 79567, field_u16: 2, rate: 130, group_id: 512 },
        RandomBoxProduct { product_id: 329, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 330, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 331, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 332, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 333, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 334, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 335, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 336, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 337, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 338, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 339, box_item_id: 79570, field_u16: 1, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 340, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 341, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 342, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 343, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 344, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 345, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 346, box_item_id: 79567, field_u16: 2, rate: 130, group_id: 512 },
        RandomBoxProduct { product_id: 347, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 348, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 349, box_item_id: 79570, field_u16: 1, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 350, box_item_id: 79569, field_u16: 1, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 351, box_item_id: 79569, field_u16: 1, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 352, box_item_id: 79568, field_u16: 1, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 353, box_item_id: 79568, field_u16: 1, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 354, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 355, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 356, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 357, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 358, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 359, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 360, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 361, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 362, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 363, box_item_id: 79569, field_u16: 1, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 364, box_item_id: 79567, field_u16: 2, rate: 130, group_id: 512 },
        RandomBoxProduct { product_id: 365, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 366, box_item_id: 79567, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 367, box_item_id: 79567, field_u16: 2, rate: 70, group_id: 512 },
        RandomBoxProduct { product_id: 368, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 369, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 370, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 371, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 372, box_item_id: 79567, field_u16: 1, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 373, box_item_id: 79569, field_u16: 1, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 374, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 375, box_item_id: 153290, field_u16: 1, rate: 20, group_id: 512 },
        RandomBoxProduct { product_id: 376, box_item_id: 79569, field_u16: 1, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 377, box_item_id: 79569, field_u16: 1, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 378, box_item_id: 79567, field_u16: 2, rate: 50, group_id: 512 },
        RandomBoxProduct { product_id: 379, box_item_id: 79568, field_u16: 1, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 380, box_item_id: 1310763, field_u16: 1, rate: 150, group_id: 268 },
        RandomBoxProduct { product_id: 381, box_item_id: 79570, field_u16: 1, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 382, box_item_id: 1310781, field_u16: 1, rate: 20, group_id: 256 },
        RandomBoxProduct { product_id: 383, box_item_id: 1310782, field_u16: 1, rate: 20, group_id: 256 },
        RandomBoxProduct { product_id: 384, box_item_id: 1310783, field_u16: 1, rate: 20, group_id: 256 },
        RandomBoxProduct { product_id: 385, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 386, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 387, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 388, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 389, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 390, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 391, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 392, box_item_id: 1310781, field_u16: 1, rate: 20, group_id: 256 },
        RandomBoxProduct { product_id: 393, box_item_id: 1310782, field_u16: 1, rate: 20, group_id: 256 },
        RandomBoxProduct { product_id: 394, box_item_id: 1310783, field_u16: 1, rate: 20, group_id: 256 },
        RandomBoxProduct { product_id: 395, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 396, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 397, box_item_id: 1320008, field_u16: 1, rate: 50, group_id: 512 },
        RandomBoxProduct { product_id: 398, box_item_id: 79570, field_u16: 1, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 399, box_item_id: 1320008, field_u16: 1, rate: 50, group_id: 512 },
        RandomBoxProduct { product_id: 400, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 401, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 402, box_item_id: 1310763, field_u16: 1, rate: 150, group_id: 267 },
        RandomBoxProduct { product_id: 403, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 404, box_item_id: 79747, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 405, box_item_id: 79567, field_u16: 1, rate: 30, group_id: 512 },
        RandomBoxProduct { product_id: 406, box_item_id: 79567, field_u16: 1, rate: 30, group_id: 512 },
        RandomBoxProduct { product_id: 407, box_item_id: 1320008, field_u16: 1, rate: 50, group_id: 512 },
        RandomBoxProduct { product_id: 408, box_item_id: 79567, field_u16: 1, rate: 30, group_id: 512 },
        RandomBoxProduct { product_id: 409, box_item_id: 79569, field_u16: 1, rate: 40, group_id: 512 },
        RandomBoxProduct { product_id: 410, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 411, box_item_id: 79747, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 412, box_item_id: 79747, field_u16: 2, rate: 120, group_id: 512 },
        RandomBoxProduct { product_id: 413, box_item_id: 79747, field_u16: 2, rate: 120, group_id: 512 },
        RandomBoxProduct { product_id: 414, box_item_id: 79747, field_u16: 2, rate: 120, group_id: 512 },
        RandomBoxProduct { product_id: 415, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 416, box_item_id: 79747, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 417, box_item_id: 79567, field_u16: 1, rate: 30, group_id: 512 },
        RandomBoxProduct { product_id: 418, box_item_id: 79567, field_u16: 1, rate: 30, group_id: 512 },
        RandomBoxProduct { product_id: 419, box_item_id: 1320008, field_u16: 1, rate: 25, group_id: 512 },
        RandomBoxProduct { product_id: 420, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 421, box_item_id: 79747, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 422, box_item_id: 1320008, field_u16: 1, rate: 50, group_id: 512 },
        RandomBoxProduct { product_id: 423, box_item_id: 155199, field_u16: 1, rate: 10, group_id: 256 },
        RandomBoxProduct { product_id: 424, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 425, box_item_id: 79747, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 426, box_item_id: 79567, field_u16: 1, rate: 15, group_id: 512 },
        RandomBoxProduct { product_id: 427, box_item_id: 79567, field_u16: 1, rate: 15, group_id: 512 },
        RandomBoxProduct { product_id: 428, box_item_id: 79747, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 429, box_item_id: 79747, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 430, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 431, box_item_id: 79747, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 432, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 433, box_item_id: 79747, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 434, box_item_id: 1320008, field_u16: 1, rate: 50, group_id: 512 },
        RandomBoxProduct { product_id: 435, box_item_id: 79747, field_u16: 2, rate: 75, group_id: 512 },
        RandomBoxProduct { product_id: 436, box_item_id: 181264, field_u16: 1, rate: 30, group_id: 512 },
        RandomBoxProduct { product_id: 437, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 438, box_item_id: 79747, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 439, box_item_id: 1320008, field_u16: 1, rate: 50, group_id: 512 },
        RandomBoxProduct { product_id: 440, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 512 },
        RandomBoxProduct { product_id: 441, box_item_id: 79747, field_u16: 2, rate: 100, group_id: 512 },
        RandomBoxProduct { product_id: 442, box_item_id: 181327, field_u16: 1, rate: 50, group_id: 512 },
        RandomBoxProduct { product_id: 443, box_item_id: 79747, field_u16: 2, rate: 150, group_id: 513 },
        RandomBoxProduct { product_id: 444, box_item_id: 79747, field_u16: 2, rate: 100, group_id: 514 },
    ]
}

/// Minimal non-empty combine catalog shared by the Digi Combine and Union
/// Combine demo seeds, which use byte-identical node layouts.
fn demo_combine_catalog() -> DigiCombineCatalog {
    DigiCombineCatalog {
        rank_rows: vec![
            DigiCombineRank {
                ceiling_type: 1,
                weight: 80,
                rewards: vec![DigiCombineReward {
                    item_id: 5101,
                    amount: 1,
                    grade: 1,
                }],
            },
            DigiCombineRank {
                ceiling_type: 1,
                weight: 20,
                rewards: vec![DigiCombineReward {
                    item_id: 5102,
                    amount: 1,
                    grade: 2,
                }],
            },
        ],
        item_list: vec![
            DigiCombineItem {
                item_id: DEMO_CATALOG_ITEM_A,
                group_id: 1,
            },
            DigiCombineItem {
                item_id: DEMO_CATALOG_ITEM_B,
                group_id: 1,
            },
        ],
        item_groups: vec![DigiCombineGroup {
            group_id: 1,
            members: vec![DEMO_CATALOG_ITEM_A, DEMO_CATALOG_ITEM_B],
        }],
        ceil_groups: vec![DigiCombineCeil {
            ceiling_type: 1,
            entries: vec![CombineCeilingEntry {
                tier: 1,
                value_a: 1,
                value_b: 100,
            }],
        }],
    }
}

impl Default for WorldSnapshot {
    fn default() -> Self {
        Self::demo()
    }
}

fn normalize_legacy_snapshot(snapshot: &mut WorldSnapshot) -> bool {
    let mut changed = false;

    for (account_id, characters) in snapshot.characters_by_account.iter_mut() {
        let fallback_model = if *account_id == 2 {
            DEFAULT_GM_TAMER_MODEL_ID
        } else {
            DEFAULT_TAMER_MODEL_ID
        };

        for character in characters.iter_mut() {
            changed |= normalize_legacy_character(character, fallback_model);
        }
    }

    if let std::collections::hash_map::Entry::Vacant(e) =
        snapshot.mobs_by_map.entry(map_key(DEFAULT_START_MAP_ID, 0))
    {
        e.insert(
            WorldSnapshot::demo()
                .mobs_by_map
                .remove(&map_key(DEFAULT_START_MAP_ID, 0))
                .unwrap_or_default(),
        );
        changed = true;
    }

    if let std::collections::hash_map::Entry::Vacant(e) = snapshot
        .drops_by_map
        .entry(map_key(DEFAULT_START_MAP_ID, 0))
    {
        e.insert(
            WorldSnapshot::demo()
                .drops_by_map
                .remove(&map_key(DEFAULT_START_MAP_ID, 0))
                .unwrap_or_default(),
        );
        changed = true;
    }

    let expected_portals = get_portal_definitions();
    if snapshot.portals.is_empty()
        || expected_portals
            .iter()
            .any(|p| snapshot.portals.iter().find(|s| s.id == p.id) != Some(p))
    {
        snapshot.portals = expected_portals;
        changed = true;
    }

    changed
}

fn normalize_legacy_character(character: &mut CharacterSummary, fallback_model: i32) -> bool {
    const LEGACY_START_X: i32 = 14_834;
    const LEGACY_START_Y: i32 = 9_895;

    let mut changed = false;

    if character.map_id == 0 || character.map_id == 8101 {
        character.map_id = DEFAULT_START_MAP_ID;
        character.x = DEFAULT_START_X;
        character.y = DEFAULT_START_Y;
        character.z = 0.0;
        character.partner_x = DEFAULT_START_X;
        character.partner_y = DEFAULT_START_Y;
        character.partner_z = 0.0;
        changed = true;
    }

    if character.map_id == DEFAULT_START_MAP_ID
        && matches!(
            (character.x, character.y),
            (LEGACY_START_X, LEGACY_START_Y) | (4_471, 5_432) | (4_800, 5_200)
        )
    {
        character.x = DEFAULT_START_X;
        character.y = DEFAULT_START_Y;
        character.z = 0.0;
        character.partner_x = DEFAULT_START_X;
        character.partner_y = DEFAULT_START_Y;
        character.partner_z = 0.0;
        changed = true;
    }

    if matches!(character.model, 1001..=1003) || character.model < 80_000 {
        character.model = fallback_model;
        changed = true;
    }

    if character.partner_model <= 0 {
        character.partner_model = DEFAULT_PARTNER_MODEL_ID;
        changed = true;
    }

    if character.general_handler == 0 {
        character.general_handler = character.id as u32 + 10_000;
        changed = true;
    }

    if character.partner_handler == 0 {
        character.partner_handler = character.id as u32 + 20_000;
        changed = true;
    }

    if character.map_region.len() < 319 {
        character.map_region.resize(319, 0);
        changed = true;
    }

    if character.id <= 300 && character.available_channels.len() < 3 {
        character.available_channels = vec![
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
        changed = true;
    }

    if character.id <= 300 {
        if character.partner_clone_level == 0 {
            character.partner_clone_level = 1;
            changed = true;
        }
        for partner in &mut character.partner_slots {
            if partner.clone_level == 0 {
                partner.clone_level = 1;
                changed = true;
            }
        }
    }

    if character.id == 300
        && character
            .inventory
            .items
            .get(3)
            .is_some_and(|item| item.item_id == 0)
    {
        character.inventory.items[3] = ItemRecord::new(4811, 5);
        changed = true;
    }

    changed
}

fn current_unix_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn apply_runtime_drop_state(mut drop: DropSummary) -> DropSummary {
    let now = current_unix_timestamp();
    if drop.expires_at_unix > 0 && now >= drop.expires_at_unix {
        drop.collected = true;
    }
    if !drop.collected && drop.owner_expires_at_unix > 0 && now >= drop.owner_expires_at_unix {
        drop.no_owner = true;
    }
    drop
}

fn map_distance(xa: i32, ya: i32, xb: i32, yb: i32) -> i64 {
    let dx = (xb as i64 - xa as i64) as f64;
    let dy = (yb as i64 - ya as i64) as f64;
    dx.hypot(dy) as i64
}

fn add_inventory_item(items: &mut Vec<ItemRecord>, size: u16, drop: &DropSummary) -> bool {
    let limit = usize::from(size);
    let safe_amount = drop.amount.max(1);
    if let Some(existing) = items
        .iter_mut()
        .take(limit)
        .find(|item| item.item_id == drop.item_id && item.amount > 0)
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
        *empty = ItemRecord::new(drop.item_id, safe_amount);
        return true;
    }

    if items.len() >= limit {
        return false;
    }

    let record = ItemRecord::new(drop.item_id, safe_amount);
    items.push(record);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn game_entry_sees_a_partner_created_by_another_service() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("odmo-handoff-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let path = dir.join("world.json");
        let game = JsonRepository::open_or_create(path.clone())?;
        let account = JsonRepository::open_or_create(path.clone())?;
        let before = account.servers_for_account(1).await?;
        assert!(!before.is_empty());
        let select = JsonRepository::open_or_create(path)?;
        let created = select
            .create_character(
                1,
                1,
                "Handoff".into(),
                DEFAULT_TAMER_MODEL_ID,
                "Solaryn".into(),
                31001,
            )
            .await?;
        let after = account.servers_for_account(1).await?;
        assert_eq!(after.len(), before.len());
        for (old, new) in before.iter().zip(after) {
            assert_eq!(new.character_count, old.character_count + 1);
        }
        let found = game.character_for_game_entry(created.id).await?;
        fs::remove_file(dir.join("world.json"))?;
        fs::remove_dir(dir)?;
        let found = found.expect("new character must be visible without restarting the game service");
        assert_eq!(found.partner_name, "Solaryn");
        assert_eq!(found.partner_slots[0].model, 31001);
        Ok(())
    }

    #[test]
    fn normalize_legacy_character_upgrades_demo_channels_below_three() {
        for initial_count in 0..3 {
            let mut demo = CharacterSummary {
                id: 300,
                available_channels: (0..initial_count)
                    .map(|ch| ChannelAvailability {
                        channel: ch as u8,
                        load: 1,
                    })
                    .collect(),
                ..CharacterSummary::default()
            };

            assert!(normalize_legacy_character(&mut demo, DEFAULT_TAMER_MODEL_ID));
            assert_eq!(
                demo.available_channels
                    .iter()
                    .map(|c| c.channel)
                    .collect::<Vec<_>>(),
                vec![0, 1, 2]
            );
        }

        let mut custom = CharacterSummary {
            id: 301,
            general_handler: 10_301,
            partner_handler: 20_301,
            available_channels: vec![ChannelAvailability {
                channel: 0,
                load: 1,
            }],
            ..CharacterSummary::default()
        };
        assert!(!normalize_legacy_character(
            &mut custom,
            DEFAULT_TAMER_MODEL_ID
        ));
        assert_eq!(custom.available_channels.len(), 1);
    }
}
