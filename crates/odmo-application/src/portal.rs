use std::{fs, path::PathBuf, sync::Arc};

/// A fresh access code for one login. The account service hands it to the client with
/// the character server address; the client presents it to the character and game
/// services, which accept it only when it matches the ticket issued with it. Never 0.
pub fn new_access_code() -> u32 {
    let bytes = uuid::Uuid::new_v4().into_bytes();
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]).max(1)
}

/// Whether `access_code` is the one a ticket with `token` was issued for.
pub fn access_code_matches(token: &str, access_code: u32) -> bool {
    token == access_code.to_string()
}

use anyhow::Context;
use odmo_types::{AccountId, CharacterId, CharacterSummary, GameSessionTicket, TransferTicket};
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Shared types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SocialNotification {
    pub kind: SocialNotificationKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SocialNotificationKind {
    FriendConnect { name: String },
    MapTamerSpawn { character: CharacterSummary },
    MapTamerUnload { character: CharacterSummary },
}

// ---------------------------------------------------------------------------
// Trait — the contract every backend must implement
// ---------------------------------------------------------------------------

#[async_trait::async_trait]
pub trait PortalStore: Send + Sync + 'static {
    // Transfer tickets (account → character)
    async fn store_transfer_ticket(&self, ticket: &TransferTicket) -> anyhow::Result<()>;
    async fn consume_transfer_ticket(
        &self,
        account_id: AccountId,
    ) -> anyhow::Result<Option<TransferTicket>>;

    // Game session tickets (character → game)
    async fn store_game_session_ticket(&self, ticket: &GameSessionTicket) -> anyhow::Result<()>;
    async fn consume_game_session_ticket(
        &self,
        account_id: AccountId,
    ) -> anyhow::Result<Option<GameSessionTicket>>;

    // Social notifications
    async fn enqueue_social_notification(
        &self,
        character_id: CharacterId,
        notification: SocialNotification,
    ) -> anyhow::Result<()>;
    async fn consume_social_notifications(
        &self,
        character_id: CharacterId,
    ) -> anyhow::Result<Vec<SocialNotification>>;

    // Map presence
    async fn load_map_presence(&self, map_id: i16, channel: u8) -> anyhow::Result<Vec<CharacterSummary>>;
    async fn upsert_map_presence(&self, character: &CharacterSummary) -> anyhow::Result<()>;
    async fn remove_map_presence(
        &self,
        map_id: i16,
        channel: u8,
        character_id: CharacterId,
    ) -> anyhow::Result<Vec<CharacterSummary>>;
}

// ---------------------------------------------------------------------------
// JSON file-based implementation (dev mode)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct JsonPortalBridge {
    root: PathBuf,
}

impl JsonPortalBridge {
    pub fn new(root: PathBuf) -> anyhow::Result<Self> {
        fs::create_dir_all(&root).with_context(|| {
            format!(
                "failed to create portal bridge directory {}",
                root.display()
            )
        })?;
        Ok(Self { root })
    }

    fn ticket_path(&self, account_id: AccountId) -> PathBuf {
        self.root.join(format!("account-{account_id}.json"))
    }

    fn game_ticket_path(&self, account_id: AccountId) -> PathBuf {
        self.root.join(format!("game-account-{account_id}.json"))
    }

    fn social_inbox_path(&self, character_id: CharacterId) -> PathBuf {
        self.root
            .join(format!("social-character-{character_id}.json"))
    }

    fn map_presence_path(&self, map_id: i16, channel: u8) -> PathBuf {
        self.root
            .join(format!("map-{map_id}-channel-{channel}.json"))
    }

    fn load_social_notifications(
        &self,
        character_id: CharacterId,
    ) -> anyhow::Result<Vec<SocialNotification>> {
        let path = self.social_inbox_path(character_id);
        if !path.exists() {
            return Ok(Vec::new());
        }
        let payload = fs::read(&path)
            .with_context(|| format!("failed to read social inbox {}", path.display()))?;
        let notifications = serde_json::from_slice(&payload)
            .with_context(|| format!("failed to decode social inbox {}", path.display()))?;
        Ok(notifications)
    }
}

#[async_trait::async_trait]
impl PortalStore for JsonPortalBridge {
    async fn store_transfer_ticket(&self, ticket: &TransferTicket) -> anyhow::Result<()> {
        let path = self.ticket_path(ticket.account_id);
        let payload = serde_json::to_vec_pretty(ticket)?;
        fs::write(&path, payload)
            .with_context(|| format!("failed to write transfer ticket {}", path.display()))?;
        Ok(())
    }

    async fn consume_transfer_ticket(
        &self,
        account_id: AccountId,
    ) -> anyhow::Result<Option<TransferTicket>> {
        let path = self.ticket_path(account_id);
        if !path.exists() {
            return Ok(None);
        }
        let payload = fs::read(&path)
            .with_context(|| format!("failed to read transfer ticket {}", path.display()))?;
        let ticket = serde_json::from_slice(&payload)
            .with_context(|| format!("failed to decode transfer ticket {}", path.display()))?;
        fs::remove_file(&path)
            .with_context(|| format!("failed to remove consumed ticket {}", path.display()))?;
        Ok(Some(ticket))
    }

    async fn store_game_session_ticket(&self, ticket: &GameSessionTicket) -> anyhow::Result<()> {
        let path = self.game_ticket_path(ticket.account_id);
        let payload = serde_json::to_vec_pretty(ticket)?;
        fs::write(&path, payload)
            .with_context(|| format!("failed to write game session ticket {}", path.display()))?;
        Ok(())
    }

    async fn consume_game_session_ticket(
        &self,
        account_id: AccountId,
    ) -> anyhow::Result<Option<GameSessionTicket>> {
        let path = self.game_ticket_path(account_id);
        if !path.exists() {
            return Ok(None);
        }
        let payload = fs::read(&path)
            .with_context(|| format!("failed to read game session ticket {}", path.display()))?;
        let ticket = serde_json::from_slice(&payload)
            .with_context(|| format!("failed to decode game session ticket {}", path.display()))?;
        fs::remove_file(&path)
            .with_context(|| format!("failed to remove consumed game session ticket {}", path.display()))?;
        Ok(Some(ticket))
    }

    async fn enqueue_social_notification(
        &self,
        character_id: CharacterId,
        notification: SocialNotification,
    ) -> anyhow::Result<()> {
        let mut notifications = self.load_social_notifications(character_id)?;
        notifications.push(notification);
        let path = self.social_inbox_path(character_id);
        let payload = serde_json::to_vec_pretty(&notifications)?;
        fs::write(&path, payload)
            .with_context(|| format!("failed to write social inbox {}", path.display()))?;
        Ok(())
    }

    async fn consume_social_notifications(
        &self,
        character_id: CharacterId,
    ) -> anyhow::Result<Vec<SocialNotification>> {
        let notifications = self.load_social_notifications(character_id)?;
        let path = self.social_inbox_path(character_id);
        if path.exists() {
            fs::remove_file(&path)
                .with_context(|| format!("failed to remove social inbox {}", path.display()))?;
        }
        Ok(notifications)
    }

    async fn load_map_presence(&self, map_id: i16, channel: u8) -> anyhow::Result<Vec<CharacterSummary>> {
        let path = self.map_presence_path(map_id, channel);
        if !path.exists() {
            return Ok(Vec::new());
        }
        let payload = fs::read(&path)
            .with_context(|| format!("failed to read map presence {}", path.display()))?;
        match serde_json::from_slice(&payload) {
            Ok(entries) => Ok(entries),
            Err(err) => {
                tracing::warn!(
                    path = %path.display(),
                    error = %err,
                    "discarding stale or corrupted map presence file"
                );
                let _ = fs::remove_file(&path);
                Ok(Vec::new())
            }
        }
    }

    async fn upsert_map_presence(&self, character: &CharacterSummary) -> anyhow::Result<()> {
        let mut entries = self.load_map_presence(character.map_id, character.channel).await?;
        entries.retain(|entry| entry.id != character.id);
        entries.push(character.clone());
        let path = self.map_presence_path(character.map_id, character.channel);
        let payload = serde_json::to_vec_pretty(&entries)?;
        fs::write(&path, payload)
            .with_context(|| format!("failed to write map presence {}", path.display()))?;
        Ok(())
    }

    async fn remove_map_presence(
        &self,
        map_id: i16,
        channel: u8,
        character_id: CharacterId,
    ) -> anyhow::Result<Vec<CharacterSummary>> {
        let mut entries = self.load_map_presence(map_id, channel).await?;
        let before_len = entries.len();
        entries.retain(|entry| entry.id != character_id);
        let path = self.map_presence_path(map_id, channel);
        if entries.is_empty() {
            if path.exists() {
                fs::remove_file(&path).with_context(|| {
                    format!("failed to remove empty map presence {}", path.display())
                })?;
            }
        } else if entries.len() != before_len {
            let payload = serde_json::to_vec_pretty(&entries)?;
            fs::write(&path, payload)
                .with_context(|| format!("failed to update map presence {}", path.display()))?;
        }
        Ok(entries)
    }
}

// ---------------------------------------------------------------------------
// PortalBridge — thin wrapper that holds an Arc<dyn PortalStore>
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub struct PortalBridge {
    inner: Arc<dyn PortalStore>,
}

impl std::fmt::Debug for PortalBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PortalBridge").finish_non_exhaustive()
    }
}

impl PortalBridge {
    pub fn from_shared_store(store: Arc<dyn PortalStore>) -> Self {
        Self { inner: store }
    }

    pub fn from_store(store: impl PortalStore) -> Self {
        Self {
            inner: Arc::new(store),
        }
    }

    pub fn from_json(root: PathBuf) -> anyhow::Result<Self> {
        Ok(Self::from_store(JsonPortalBridge::new(root)?))
    }

    pub async fn store_transfer_ticket(&self, ticket: &TransferTicket) -> anyhow::Result<()> {
        self.inner.store_transfer_ticket(ticket).await
    }

    pub async fn consume_transfer_ticket(
        &self,
        account_id: AccountId,
    ) -> anyhow::Result<Option<TransferTicket>> {
        self.inner.consume_transfer_ticket(account_id).await
    }

    pub async fn store_game_session_ticket(&self, ticket: &GameSessionTicket) -> anyhow::Result<()> {
        self.inner.store_game_session_ticket(ticket).await
    }

    pub async fn consume_game_session_ticket(
        &self,
        account_id: AccountId,
    ) -> anyhow::Result<Option<GameSessionTicket>> {
        self.inner.consume_game_session_ticket(account_id).await
    }

    pub async fn enqueue_social_notification(
        &self,
        character_id: CharacterId,
        notification: SocialNotification,
    ) -> anyhow::Result<()> {
        self.inner
            .enqueue_social_notification(character_id, notification)
            .await
    }

    pub async fn consume_social_notifications(
        &self,
        character_id: CharacterId,
    ) -> anyhow::Result<Vec<SocialNotification>> {
        self.inner.consume_social_notifications(character_id).await
    }

    pub async fn load_map_presence(
        &self,
        map_id: i16,
        channel: u8,
    ) -> anyhow::Result<Vec<CharacterSummary>> {
        self.inner.load_map_presence(map_id, channel).await
    }

    pub async fn upsert_map_presence(&self, character: &CharacterSummary) -> anyhow::Result<()> {
        self.inner.upsert_map_presence(character).await
    }

    pub async fn remove_map_presence(
        &self,
        map_id: i16,
        channel: u8,
        character_id: CharacterId,
    ) -> anyhow::Result<Vec<CharacterSummary>> {
        self.inner
            .remove_map_presence(map_id, channel, character_id)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_portal_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "odmo-portal-{tag}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ))
    }

    #[tokio::test]
    async fn json_portal_bridge_ticket_and_notification_consumption_is_one_shot()
    -> anyhow::Result<()> {
        let dir = unique_portal_dir("oneshot");
        let bridge = PortalBridge::from_json(dir.clone())?;

        let code = new_access_code();
        assert_ne!(code, 0);
        let token = code.to_string();
        assert!(access_code_matches(&token, code));
        assert!(!access_code_matches(&token, code.wrapping_add(1)));

        let transfer = TransferTicket {
            token: token.clone(),
            account_id: 42,
            server_id: 1,
        };
        bridge.store_transfer_ticket(&transfer).await?;
        assert_eq!(bridge.consume_transfer_ticket(42).await?, Some(transfer));
        assert_eq!(bridge.consume_transfer_ticket(42).await?, None);

        let game_ticket = GameSessionTicket {
            token,
            account_id: 42,
            character_id: 1001,
        };
        bridge.store_game_session_ticket(&game_ticket).await?;
        assert_eq!(
            bridge.consume_game_session_ticket(42).await?,
            Some(game_ticket)
        );
        // Game session tickets are one-shot and must be re-issued explicitly on map swaps.
        assert_eq!(bridge.consume_game_session_ticket(42).await?, None);
        assert_eq!(bridge.consume_game_session_ticket(999).await?, None);

        let n1 = SocialNotification {
            kind: SocialNotificationKind::FriendConnect {
                name: "Tai".to_string(),
            },
        };
        let n2 = SocialNotification {
            kind: SocialNotificationKind::FriendConnect {
                name: "Matt".to_string(),
            },
        };
        bridge.enqueue_social_notification(1001, n1.clone()).await?;
        bridge.enqueue_social_notification(1001, n2.clone()).await?;
        assert_eq!(
            bridge.consume_social_notifications(1001).await?,
            vec![n1, n2]
        );
        assert!(bridge.consume_social_notifications(1001).await?.is_empty());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[tokio::test]
    async fn json_portal_bridge_map_presence_upsert_deduplicates_and_cleans_empty_file()
    -> anyhow::Result<()> {
        let dir = unique_portal_dir("presence");
        let bridge = PortalBridge::from_json(dir.clone())?;

        let mut tamer = CharacterSummary {
            id: 77,
            account_id: 7,
            map_id: 3,
            channel: 0,
            x: 100,
            y: 200,
            name: "Alpha".to_string(),
            ..CharacterSummary::default()
        };
        bridge.upsert_map_presence(&tamer).await?;

        tamer.x = 350;
        tamer.y = 450;
        bridge.upsert_map_presence(&tamer).await?;

        let loaded = bridge.load_map_presence(3, 0).await?;
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].x, 350);
        assert_eq!(loaded[0].y, 450);

        let after_missing = bridge.remove_map_presence(3, 0, 999).await?;
        assert_eq!(after_missing.len(), 1);

        let after_remove = bridge.remove_map_presence(3, 0, 77).await?;
        assert!(after_remove.is_empty());
        assert!(bridge.load_map_presence(3, 0).await?.is_empty());

        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }
}
