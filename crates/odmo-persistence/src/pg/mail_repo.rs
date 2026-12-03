use std::collections::HashMap;

use odmo_application::game::MailRepository;
use odmo_types::{ItemRecord, MailRecord};

use super::PgRepository;
use super::convert::{decode_jsonb, i32_to_u16, i64_to_u32, i64_to_u64, u64_to_i64};

#[derive(sqlx::FromRow)]
struct MailDbRow {
    id: i64,
    recipient_character_id: i64,
    sender_name: String,
    mail_type: i32,
    is_read: bool,
    has_withdrawn: bool,
    title: String,
    message: String,
    bits: i64,
    items: serde_json::Value,
    created_at_unix: i64,
    expires_at_unix: i64,
}

fn row_to_mail(row: MailDbRow) -> anyhow::Result<MailRecord> {
    let items: Vec<ItemRecord> = decode_jsonb(row.items, "mails", "items", row.id)?;
    Ok(MailRecord {
        id: i64_to_u64(row.id, "mails.id")?,
        recipient_character_id: i64_to_u64(
            row.recipient_character_id,
            "mails.recipient_character_id",
        )?,
        sender_name: row.sender_name,
        mail_type: i32_to_u16(row.mail_type, "mails.mail_type")?,
        is_read: row.is_read,
        has_withdrawn: row.has_withdrawn,
        title: row.title,
        message: row.message,
        bits: i64_to_u64(row.bits, "mails.bits")?,
        items,
        created_at_unix: i64_to_u32(row.created_at_unix, "mails.created_at_unix")?,
        expires_at_unix: i64_to_u32(row.expires_at_unix, "mails.expires_at_unix")?,
    })
}

impl MailRepository for PgRepository {
    fn list_mails_by_character(&self, character_id: u64) -> anyhow::Result<Vec<MailRecord>> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "mails.recipient_character_id")?;
        self.block_on(async move {
            let rows = sqlx::query_as!(
                MailDbRow,
                "SELECT id, recipient_character_id, sender_name, mail_type, is_read, \
                 has_withdrawn, title, message, bits, items, created_at_unix, expires_at_unix \
                 FROM mails WHERE recipient_character_id = $1 \
                 ORDER BY created_at_unix DESC, id DESC",
                character_id_i64
            )
            .fetch_all(&pool)
            .await
            .map_err(|e| anyhow::anyhow!("list_mails_by_character: {e}"))?;

            rows.into_iter().map(row_to_mail).collect()
        })
    }

    fn mail_by_id(&self, character_id: u64, mail_id: u64) -> anyhow::Result<Option<MailRecord>> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "mails.recipient_character_id")?;
        let mail_id_i64 = u64_to_i64(mail_id, "mails.id")?;
        self.block_on(async move {
            let row = sqlx::query_as!(
                MailDbRow,
                "SELECT id, recipient_character_id, sender_name, mail_type, is_read, \
                 has_withdrawn, title, message, bits, items, created_at_unix, expires_at_unix \
                 FROM mails WHERE id = $1 AND recipient_character_id = $2",
                mail_id_i64,
                character_id_i64
            )
            .fetch_optional(&pool)
            .await
            .map_err(|e| anyhow::anyhow!("mail_by_id: {e}"))?;

            row.map(row_to_mail).transpose()
        })
    }

    fn create_mail(&self, mail: MailRecord) -> anyhow::Result<MailRecord> {
        let pool = self.pool().clone();
        let recipient_i64 = u64_to_i64(mail.recipient_character_id, "mails.recipient_character_id")?;
        let bits_i64 = u64_to_i64(mail.bits, "mails.bits")?;
        let items_json = serde_json::to_value(&mail.items)?;
        self.block_on(async move {
            let row = sqlx::query_as!(
                MailDbRow,
                "INSERT INTO mails (recipient_character_id, sender_name, mail_type, is_read, \
                 has_withdrawn, title, message, bits, items, created_at_unix, expires_at_unix) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) \
                 RETURNING id, recipient_character_id, sender_name, mail_type, is_read, \
                 has_withdrawn, title, message, bits, items, created_at_unix, expires_at_unix",
                recipient_i64,
                &mail.sender_name,
                i32::from(mail.mail_type),
                mail.is_read,
                mail.has_withdrawn,
                &mail.title,
                &mail.message,
                bits_i64,
                &items_json,
                i64::from(mail.created_at_unix),
                i64::from(mail.expires_at_unix)
            )
            .fetch_one(&pool)
            .await
            .map_err(|e| anyhow::anyhow!("create_mail: {e}"))?;

            row_to_mail(row)
        })
    }

    fn mark_mail_read(&self, character_id: u64, mail_id: u64) -> anyhow::Result<Option<MailRecord>> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "mails.recipient_character_id")?;
        let mail_id_i64 = u64_to_i64(mail_id, "mails.id")?;
        self.block_on(async move {
            let row = sqlx::query_as!(
                MailDbRow,
                "UPDATE mails SET is_read = TRUE \
                 WHERE id = $1 AND recipient_character_id = $2 \
                 RETURNING id, recipient_character_id, sender_name, mail_type, is_read, \
                 has_withdrawn, title, message, bits, items, created_at_unix, expires_at_unix",
                mail_id_i64,
                character_id_i64
            )
            .fetch_optional(&pool)
            .await
            .map_err(|e| anyhow::anyhow!("mark_mail_read: {e}"))?;

            row.map(row_to_mail).transpose()
        })
    }

    fn withdraw_mail_attachments(
        &self,
        character_id: u64,
        mail_id: u64,
    ) -> anyhow::Result<Option<MailRecord>> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "mails.recipient_character_id")?;
        let mail_id_i64 = u64_to_i64(mail_id, "mails.id")?;
        self.block_on(async move {
            let mut tx = pool.begin().await?;
            let row = sqlx::query_as!(
                MailDbRow,
                "SELECT id, recipient_character_id, sender_name, mail_type, is_read, \
                 has_withdrawn, title, message, bits, items, created_at_unix, expires_at_unix \
                 FROM mails WHERE id = $1 AND recipient_character_id = $2 FOR UPDATE",
                mail_id_i64,
                character_id_i64
            )
            .fetch_optional(&mut *tx)
            .await?;

            let Some(row) = row else {
                return Ok(None);
            };
            let record = row_to_mail(row)?;
            if record.has_withdrawn || (record.bits == 0 && record.items.is_empty()) {
                return Ok(None);
            }

            sqlx::query!(
                "UPDATE mails SET has_withdrawn = TRUE, bits = 0, items = '[]'::jsonb \
                 WHERE id = $1 AND recipient_character_id = $2",
                mail_id_i64,
                character_id_i64
            )
            .execute(&mut *tx)
            .await?;

            tx.commit().await?;
            Ok(Some(record))
        })
    }

    fn delete_mails(
        &self,
        character_id: u64,
        mail_ids: &[u64],
    ) -> anyhow::Result<(Vec<u64>, Vec<u64>)> {
        if mail_ids.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "mails.recipient_character_id")?;
        let requested_ids: Vec<i64> = mail_ids
            .iter()
            .map(|id| u64_to_i64(*id, "mails.id"))
            .collect::<anyhow::Result<Vec<_>>>()?;
        let requested_copy = mail_ids.to_vec();

        self.block_on(async move {
            let mut tx = pool.begin().await?;
            let rows = sqlx::query_as!(
                MailDbRow,
                "SELECT id, recipient_character_id, sender_name, mail_type, is_read, \
                 has_withdrawn, title, message, bits, items, created_at_unix, expires_at_unix \
                 FROM mails WHERE recipient_character_id = $1 AND id = ANY($2) FOR UPDATE",
                character_id_i64,
                &requested_ids
            )
            .fetch_all(&mut *tx)
            .await?;

            let mut by_id: HashMap<u64, MailRecord> = HashMap::with_capacity(rows.len());
            for r in rows {
                let rec = row_to_mail(r)?;
                by_id.insert(rec.id, rec);
            }

            let mut removed = Vec::new();
            let mut failed = Vec::new();
            let mut deletable_i64 = Vec::new();

            for mail_id in requested_copy {
                match by_id.get(&mail_id) {
                    Some(rec) if !rec.has_withdrawn && (rec.bits > 0 || !rec.items.is_empty()) => {
                        failed.push(mail_id);
                    }
                    Some(_) => {
                        removed.push(mail_id);
                        deletable_i64.push(u64_to_i64(mail_id, "mails.id")?);
                    }
                    None => {
                        failed.push(mail_id);
                    }
                }
            }

            if !deletable_i64.is_empty() {
                sqlx::query!(
                    "DELETE FROM mails WHERE recipient_character_id = $1 AND id = ANY($2)",
                    character_id_i64,
                    &deletable_i64
                )
                .execute(&mut *tx)
                .await?;
            }
            tx.commit().await?;
            Ok((removed, failed))
        })
    }

    fn purge_expired_mails(&self, character_id: u64, now_unix: u32) -> anyhow::Result<Vec<u64>> {
        let pool = self.pool().clone();
        let character_id_i64 = u64_to_i64(character_id, "mails.recipient_character_id")?;
        self.block_on(async move {
            let ids = sqlx::query_scalar!(
                "DELETE FROM mails \
                 WHERE recipient_character_id = $1 AND expires_at_unix > 0 AND expires_at_unix <= $2 \
                 RETURNING id",
                character_id_i64,
                i64::from(now_unix)
            )
            .fetch_all(&pool)
            .await
            .map_err(|e| anyhow::anyhow!("purge_expired_mails: {e}"))?;

            ids.into_iter()
                .map(|id| i64_to_u64(id, "mails.id"))
                .collect()
        })
    }
}
