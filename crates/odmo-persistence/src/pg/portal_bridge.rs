use odmo_application::portal::{PortalStore, SocialNotification};
use odmo_types::{AccountId, CharacterId, CharacterSummary, GameSessionTicket, TransferTicket};
use sqlx::PgPool;

use super::PgRepository;
use super::convert::{decode_jsonb, i32_to_u32, i64_to_u64, u32_to_i32, u64_to_i64};

/// PostgreSQL-backed cross-service portal bridge for transfer tickets,
/// game session tickets, social notifications, and live map presence.
#[derive(Debug, Clone)]
pub struct PgPortalStore {
    pool: PgPool,
}

impl PgPortalStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn map_presence_row(
    map_id: i16,
    channel: u8,
    (cid, name, model, partner_model, x, y): (i64, String, i32, i32, i32, i32),
) -> anyhow::Result<CharacterSummary> {
    Ok(CharacterSummary {
        id: i64_to_u64(cid, "map_presence.character_id")?,
        map_id,
        channel,
        name,
        model,
        partner_model,
        x,
        y,
        ..CharacterSummary::default()
    })
}

#[async_trait::async_trait]
impl PortalStore for PgPortalStore {
    async fn store_transfer_ticket(&self, ticket: &TransferTicket) -> anyhow::Result<()> {
        let account_id_i64 = u64_to_i64(ticket.account_id, "transfer_tickets.account_id")?;
        let server_id_i32 = u32_to_i32(ticket.server_id, "transfer_tickets.server_id")?;
        sqlx::query!(
            "INSERT INTO transfer_tickets (account_id, token, server_id) \
             VALUES ($1, $2, $3) \
             ON CONFLICT (account_id) DO UPDATE \
             SET token = EXCLUDED.token, server_id = EXCLUDED.server_id, created_at = NOW()",
            account_id_i64,
            &ticket.token,
            server_id_i32
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn consume_transfer_ticket(
        &self,
        account_id: AccountId,
    ) -> anyhow::Result<Option<TransferTicket>> {
        let account_id_i64 = u64_to_i64(account_id, "transfer_tickets.account_id")?;
        let row = sqlx::query!(
            "DELETE FROM transfer_tickets WHERE account_id = $1 RETURNING token, server_id",
            account_id_i64
        )
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(TransferTicket {
                token: r.token,
                account_id,
                server_id: i32_to_u32(r.server_id, "transfer_tickets.server_id")?,
            })),
            None => Ok(None),
        }
    }

    async fn store_game_session_ticket(&self, ticket: &GameSessionTicket) -> anyhow::Result<()> {
        let account_id_i64 = u64_to_i64(ticket.account_id, "game_session_tickets.account_id")?;
        let character_id_i64 =
            u64_to_i64(ticket.character_id, "game_session_tickets.character_id")?;
        sqlx::query!(
            "INSERT INTO game_session_tickets (account_id, token, character_id) \
             VALUES ($1, $2, $3) \
             ON CONFLICT (account_id) DO UPDATE \
             SET token = EXCLUDED.token, character_id = EXCLUDED.character_id, created_at = NOW()",
            account_id_i64,
            &ticket.token,
            character_id_i64
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Reads the active game session ticket non-destructively (refreshing `created_at`
    /// so map-swap reconnects reuse the same access code until replaced or TTL-pruned).
    async fn consume_game_session_ticket(
        &self,
        account_id: AccountId,
    ) -> anyhow::Result<Option<GameSessionTicket>> {
        let account_id_i64 = u64_to_i64(account_id, "game_session_tickets.account_id")?;
        let row = sqlx::query!(
            "UPDATE game_session_tickets SET created_at = NOW() \
             WHERE account_id = $1 RETURNING token, character_id",
            account_id_i64
        )
        .fetch_optional(&self.pool)
        .await?;

        match row {
            Some(r) => Ok(Some(GameSessionTicket {
                token: r.token,
                account_id,
                character_id: i64_to_u64(r.character_id, "game_session_tickets.character_id")?,
            })),
            None => Ok(None),
        }
    }

    async fn enqueue_social_notification(
        &self,
        character_id: CharacterId,
        notification: SocialNotification,
    ) -> anyhow::Result<()> {
        let character_id_i64 = u64_to_i64(character_id, "social_notifications.character_id")?;
        let payload = serde_json::to_value(&notification)?;
        let kind = format!("{:?}", notification.kind);
        sqlx::query!(
            "INSERT INTO social_notifications (character_id, kind, payload) VALUES ($1, $2, $3)",
            character_id_i64,
            &kind,
            &payload
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn consume_social_notifications(
        &self,
        character_id: CharacterId,
    ) -> anyhow::Result<Vec<SocialNotification>> {
        let character_id_i64 = u64_to_i64(character_id, "social_notifications.character_id")?;
        let rows = sqlx::query!(
            "WITH drained AS ( \
                 DELETE FROM social_notifications \
                 WHERE character_id = $1 \
                 RETURNING id, payload, created_at \
             ) \
             SELECT id, payload FROM drained ORDER BY created_at ASC, id ASC",
            character_id_i64
        )
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter()
            .map(|r| {
                decode_jsonb::<SocialNotification>(
                    r.payload,
                    "social_notifications",
                    "payload",
                    r.id,
                )
            })
            .collect()
    }

    async fn load_map_presence(&self, map_id: i16, channel: u8) -> anyhow::Result<Vec<CharacterSummary>> {
        let ch = i16::from(channel);
        let rows = sqlx::query!(
            "SELECT character_id, name, model, partner_model, x, y \
             FROM map_presence WHERE map_id = $1 AND channel = $2 ORDER BY character_id",
            map_id,
            ch
        )
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter()
            .map(|r| {
                map_presence_row(
                    map_id,
                    channel,
                    (r.character_id, r.name, r.model, r.partner_model, r.x, r.y),
                )
            })
            .collect()
    }

    async fn upsert_map_presence(&self, character: &CharacterSummary) -> anyhow::Result<()> {
        let character_id_i64 = u64_to_i64(character.id, "map_presence.character_id")?;
        let ch = i16::from(character.channel);
        let map_id = character.map_id;
        let name = character.name.clone();
        let model = character.model;
        let partner_model = character.partner_model;
        let x = character.x;
        let y = character.y;
        let mut tx = self.pool.begin().await?;
        let character =
            super::character_repo::lock_character_conn(&mut tx, character_id_i64).await?;
        let canonical = (
            character.map_id,
            i16::from(character.channel),
            character.name,
            character.model,
            character.partner_model,
            character.x,
            character.y,
        );
        if canonical != (map_id, ch, name.clone(), model, partner_model, x, y) {
            anyhow::bail!("stale presence snapshot for character {character_id_i64}");
        }
        sqlx::query!(
            "INSERT INTO map_presence \
             (character_id, map_id, channel, name, model, partner_model, x, y, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, NOW()) \
             ON CONFLICT (character_id) DO UPDATE SET \
               map_id = EXCLUDED.map_id, channel = EXCLUDED.channel, name = EXCLUDED.name, \
               model = EXCLUDED.model, partner_model = EXCLUDED.partner_model, \
               x = EXCLUDED.x, y = EXCLUDED.y, updated_at = NOW()",
            character_id_i64,
            map_id,
            ch,
            &name,
            model,
            partner_model,
            x,
            y
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn remove_map_presence(
        &self,
        map_id: i16,
        channel: u8,
        character_id: CharacterId,
    ) -> anyhow::Result<Vec<CharacterSummary>> {
        let character_id_i64 = u64_to_i64(character_id, "map_presence.character_id")?;
        let ch = i16::from(channel);
        let rows = sqlx::query!(
            "WITH removed AS ( \
                 DELETE FROM map_presence \
                 WHERE character_id = $1 AND map_id = $2 AND channel = $3 \
             ) \
             SELECT character_id, name, model, partner_model, x, y \
             FROM map_presence \
             WHERE map_id = $2 AND channel = $3 AND character_id <> $1 \
             ORDER BY character_id",
            character_id_i64,
            map_id,
            ch
        )
        .fetch_all(&self.pool)
        .await?;

        rows.into_iter()
            .map(|r| {
                map_presence_row(
                    map_id,
                    channel,
                    (r.character_id, r.name, r.model, r.partner_model, r.x, r.y),
                )
            })
            .collect()
    }
}

#[async_trait::async_trait]
impl PortalStore for PgRepository {
    async fn store_transfer_ticket(&self, ticket: &TransferTicket) -> anyhow::Result<()> {
        self.portal_store().store_transfer_ticket(ticket).await
    }

    async fn consume_transfer_ticket(
        &self,
        account_id: AccountId,
    ) -> anyhow::Result<Option<TransferTicket>> {
        self.portal_store().consume_transfer_ticket(account_id).await
    }

    async fn store_game_session_ticket(&self, ticket: &GameSessionTicket) -> anyhow::Result<()> {
        self.portal_store().store_game_session_ticket(ticket).await
    }

    async fn consume_game_session_ticket(
        &self,
        account_id: AccountId,
    ) -> anyhow::Result<Option<GameSessionTicket>> {
        self.portal_store().consume_game_session_ticket(account_id).await
    }

    async fn enqueue_social_notification(
        &self,
        character_id: CharacterId,
        notification: SocialNotification,
    ) -> anyhow::Result<()> {
        self.portal_store()
            .enqueue_social_notification(character_id, notification)
            .await
    }

    async fn consume_social_notifications(
        &self,
        character_id: CharacterId,
    ) -> anyhow::Result<Vec<SocialNotification>> {
        self.portal_store()
            .consume_social_notifications(character_id)
            .await
    }

    async fn load_map_presence(&self, map_id: i16, channel: u8) -> anyhow::Result<Vec<CharacterSummary>> {
        self.portal_store().load_map_presence(map_id, channel).await
    }

    async fn upsert_map_presence(&self, character: &CharacterSummary) -> anyhow::Result<()> {
        self.portal_store().upsert_map_presence(character).await
    }

    async fn remove_map_presence(
        &self,
        map_id: i16,
        channel: u8,
        character_id: CharacterId,
    ) -> anyhow::Result<Vec<CharacterSummary>> {
        self.portal_store()
            .remove_map_presence(map_id, channel, character_id)
            .await
    }
}
