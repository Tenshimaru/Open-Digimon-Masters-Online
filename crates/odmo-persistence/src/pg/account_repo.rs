use odmo_application::account::AccountRepository;
use odmo_types::{Account, AccountSuspension, ServerDescriptor};

use super::PgRepository;
use super::convert::{i16_to_access_level, i16_to_u8, i32_to_u32, i64_to_u32, i64_to_u64, u64_to_i64};

impl AccountRepository for PgRepository {
    fn account_by_username(&self, username: &str) -> anyhow::Result<Option<Account>> {
        let pool = self.pool().clone();
        let username = username.to_string();
        self.block_on(async move {
            let row = sqlx::query_as!(
                AccountRow,
                "SELECT id, username, password_hash, email, access_level, secondary_password, \
                 suspension_remaining_seconds, suspension_reason \
                 FROM accounts WHERE LOWER(username) = LOWER($1)",
                &username
            )
            .fetch_optional(&pool)
            .await?;

            row.map(map_account).transpose()
        })
    }

    fn account_by_id(&self, account_id: odmo_types::AccountId) -> anyhow::Result<Option<Account>> {
        let pool = self.pool().clone();
        let account_id_i64 = u64_to_i64(account_id, "accounts.id")?;
        self.block_on(async move {
            let row = sqlx::query_as!(
                AccountRow,
                "SELECT id, username, password_hash, email, access_level, secondary_password, \
                 suspension_remaining_seconds, suspension_reason \
                 FROM accounts WHERE id = $1",
                account_id_i64
            )
            .fetch_optional(&pool)
            .await?;

            row.map(map_account).transpose()
        })
    }

    fn update_secondary_password(
        &self,
        account_id: odmo_types::AccountId,
        password: String,
    ) -> anyhow::Result<()> {
        let pool = self.pool().clone();
        let account_id_i64 = u64_to_i64(account_id, "accounts.id")?;
        self.block_on(async move {
            sqlx::query!(
                "UPDATE accounts SET secondary_password = $1 WHERE id = $2",
                &password,
                account_id_i64
            )
            .execute(&pool)
            .await?;
            Ok(())
        })
    }

    fn list_servers(&self) -> anyhow::Result<Vec<ServerDescriptor>> {
        let pool = self.pool().clone();
        self.block_on(async move {
            let rows = sqlx::query!(
                "SELECT id, name, maintenance, overloaded, is_new, character_count \
                 FROM servers ORDER BY id"
            )
            .fetch_all(&pool)
            .await?;

            rows.into_iter()
                .map(|r| {
                    Ok(ServerDescriptor {
                        id: i32_to_u32(r.id, "servers.id")?,
                        name: r.name,
                        maintenance: r.maintenance,
                        overloaded: r.overloaded,
                        is_new: r.is_new,
                        character_count: i16_to_u8(r.character_count, "servers.character_count")?,
                    })
                })
                .collect()
        })
    }

    fn resource_hash_hex(&self) -> anyhow::Result<Option<String>> {
        let pool = self.pool().clone();
        self.block_on(async move {
            let row = sqlx::query!(
                "SELECT value FROM server_config WHERE key = 'resource_hash_hex'"
            )
            .fetch_optional(&pool)
            .await?;

            Ok(row.map(|r| r.value))
        })
    }
}

struct AccountRow {
    id: i64,
    username: String,
    password_hash: String,
    email: String,
    access_level: i16,
    secondary_password: Option<String>,
    suspension_remaining_seconds: Option<i64>,
    suspension_reason: Option<String>,
}

fn map_account(row: AccountRow) -> anyhow::Result<Account> {
    let suspension = match row.suspension_remaining_seconds {
        Some(secs) => Some(AccountSuspension {
            remaining_seconds: i64_to_u32(secs, "accounts.suspension_remaining_seconds")?,
            reason: row.suspension_reason.unwrap_or_default(),
        }),
        None => None,
    };

    Ok(Account {
        id: i64_to_u64(row.id, "accounts.id")?,
        username: row.username,
        password_hash: row.password_hash,
        email: row.email,
        access_level: i16_to_access_level(row.access_level, row.id)?,
        secondary_password: row.secondary_password,
        suspension,
    })
}
