use odmo_application::account::AccountRepository;
use odmo_types::{Account, AccountSuspension, ServerDescriptor};

use super::PgRepository;
use super::convert::{i16_to_access_level, i16_to_u8, i32_to_u32, i64_to_u32, i64_to_u64, u64_to_i64};

impl AccountRepository for PgRepository {
    fn account_by_username(&self, username: &str) -> anyhow::Result<Option<Account>> {
        let pool = self.pool().clone();
        let username = username.to_string();
        self.block_on(async move {
            let row: Option<AccountRow> = sqlx::query_as(
                "SELECT id, username, password_hash, email, access_level, secondary_password, \
                 suspension_remaining_seconds, suspension_reason \
                 FROM accounts WHERE LOWER(username) = LOWER($1)",
            )
            .bind(&username)
            .fetch_optional(&pool)
            .await?;

            row.map(map_account).transpose()
        })
    }

    fn account_by_id(&self, account_id: odmo_types::AccountId) -> anyhow::Result<Option<Account>> {
        let pool = self.pool().clone();
        let account_id_i64 = u64_to_i64(account_id, "accounts.id")?;
        self.block_on(async move {
            let row: Option<AccountRow> = sqlx::query_as(
                "SELECT id, username, password_hash, email, access_level, secondary_password, \
                 suspension_remaining_seconds, suspension_reason \
                 FROM accounts WHERE id = $1",
            )
            .bind(account_id_i64)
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
            sqlx::query("UPDATE accounts SET secondary_password = $1 WHERE id = $2")
                .bind(&password)
                .bind(account_id_i64)
                .execute(&pool)
                .await?;
            Ok(())
        })
    }

    fn list_servers(&self) -> anyhow::Result<Vec<ServerDescriptor>> {
        let pool = self.pool().clone();
        self.block_on(async move {
            let rows: Vec<(i32, String, bool, bool, bool, i16)> = sqlx::query_as(
                "SELECT id, name, maintenance, overloaded, is_new, character_count \
                 FROM servers ORDER BY id",
            )
            .fetch_all(&pool)
            .await?;

            rows.into_iter()
                .map(|(id, name, maintenance, overloaded, is_new, character_count)| {
                    Ok(ServerDescriptor {
                        id: i32_to_u32(id, "servers.id")?,
                        name,
                        maintenance,
                        overloaded,
                        is_new,
                        character_count: i16_to_u8(character_count, "servers.character_count")?,
                    })
                })
                .collect()
        })
    }

    fn resource_hash_hex(&self) -> anyhow::Result<Option<String>> {
        let pool = self.pool().clone();
        self.block_on(async move {
            let row: Option<(String,)> =
                sqlx::query_as("SELECT value FROM server_config WHERE key = 'resource_hash_hex'")
                    .fetch_optional(&pool)
                    .await?;

            Ok(row.map(|(v,)| v))
        })
    }
}

type AccountRow = (
    i64,
    String,
    String,
    String,
    i16,
    Option<String>,
    Option<i64>,
    Option<String>,
);

fn map_account(row: AccountRow) -> anyhow::Result<Account> {
    let (
        id,
        username,
        password_hash,
        email,
        access_level,
        secondary_password,
        susp_secs,
        susp_reason,
    ) = row;
    let suspension = match susp_secs {
        Some(secs) => Some(AccountSuspension {
            remaining_seconds: i64_to_u32(secs, "accounts.suspension_remaining_seconds")?,
            reason: susp_reason.unwrap_or_default(),
        }),
        None => None,
    };

    Ok(Account {
        id: i64_to_u64(id, "accounts.id")?,
        username,
        password_hash,
        email,
        access_level: i16_to_access_level(access_level, id)?,
        secondary_password,
        suspension,
    })
}
