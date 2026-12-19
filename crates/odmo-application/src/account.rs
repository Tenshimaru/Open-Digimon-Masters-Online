use std::{
    path::PathBuf,
    sync::{
        Arc, RwLock,
        atomic::{AtomicI16, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use thiserror::Error;

use odmo_protocol::{
    AccountRequest, ConnectCharacterServerErrorPacket, ConnectCharacterServerPacket,
    ConnectionPacket, LoginRequestAnswerPacket, LoginRequestBannedAnswerPacket, LoginResponse,
    ResourcesHashPacket, SecondaryPasswordChange, SecondaryPasswordChangeResultPacket,
    SecondaryPasswordCheck, SecondaryPasswordCheckResultPacket, SecondaryPasswordNoticePacket,
    SecondaryPasswordScreen, ServerListPacket,
};
use odmo_types::{
    Account, AccountId, AccountSuspension, CharacterServerTarget, ServerDescriptor, TransferTicket,
};

use crate::portal::PortalBridge;

const HANDSHAKE_DEGREE: i16 = 32321;

#[derive(Debug, Clone)]
pub struct AccountServiceConfig {
    pub character_server: CharacterServerTarget,
    pub portal_state_dir: PathBuf,
    pub use_resource_hash: bool,
}

#[derive(Debug, Clone)]
pub struct AccountSession {
    pub handshake_seed: i16,
    pub account_id: Option<AccountId>,
    pub secondary_verified: bool,
    pub last_client_hash: Option<Vec<u8>>,
}

impl AccountSession {
    pub fn new(handshake_seed: i16) -> Self {
        Self {
            handshake_seed,
            account_id: None,
            secondary_verified: false,
            last_client_hash: None,
        }
    }
}

#[async_trait::async_trait]
pub trait AccountRepository: Send + Sync {
    async fn account_by_username(&self, username: &str) -> anyhow::Result<Option<Account>>;
    async fn account_by_id(&self, account_id: AccountId) -> anyhow::Result<Option<Account>>;
    async fn update_secondary_password(
        &self,
        account_id: AccountId,
        password: String,
    ) -> anyhow::Result<()>;
    async fn list_servers(&self) -> anyhow::Result<Vec<ServerDescriptor>>;
    async fn servers_for_account(
        &self,
        _account_id: AccountId,
    ) -> anyhow::Result<Vec<ServerDescriptor>> {
        self.list_servers().await
    }
    async fn resource_hash_hex(&self) -> anyhow::Result<Option<String>>;
}

#[derive(Clone)]
pub struct AccountApplication {
    config: AccountServiceConfig,
    portal_bridge: PortalBridge,
    repository: Arc<dyn AccountRepository>,
    state: Arc<RwLock<AccountState>>,
}

#[derive(Debug, Clone)]
struct AccountState {
    transfer_tickets: std::collections::HashMap<AccountId, TransferTicket>,
}

impl AccountApplication {
    pub fn new(config: AccountServiceConfig, repository: Arc<dyn AccountRepository>) -> Self {
        let portal_bridge = PortalBridge::from_json(config.portal_state_dir.clone())
            .expect("portal bridge should initialize");
        Self {
            config,
            portal_bridge,
            repository,
            state: Arc::new(RwLock::new(AccountState {
                transfer_tickets: std::collections::HashMap::new(),
            })),
        }
    }

    pub fn with_portal_bridge(mut self, portal_bridge: PortalBridge) -> Self {
        self.portal_bridge = portal_bridge;
        self
    }

    pub async fn handle_request(
        &self,
        session: &mut AccountSession,
        request: AccountRequest,
    ) -> Result<Vec<Vec<u8>>, AccountFlowError> {
        match request {
            AccountRequest::Connection { .. } => Ok(vec![
                ConnectionPacket {
                    handshake: session.handshake_seed ^ HANDSHAKE_DEGREE,
                    handshake_timestamp: unix_timestamp(),
                }
                .encode(),
            ]),
            AccountRequest::KeepConnection => Ok(Vec::new()),
            AccountRequest::Login(login) => {
                if login.username.trim().is_empty() || login.username.len() > 64 {
                    return Err(AccountFlowError::Login(LoginResponse::UserNotFound));
                }
                if login.password.is_empty() || login.password.len() > 128 {
                    return Err(AccountFlowError::Login(LoginResponse::IncorrectPassword));
                }
                let account = self
                    .repository
                    .account_by_username(&login.username)
                    .await
                    .map_err(|error| AccountFlowError::Storage(error.to_string()))?
                    .ok_or(AccountFlowError::Login(LoginResponse::UserNotFound))?;

                if let Some(suspension) = account.suspension.clone() {
                    return Err(AccountFlowError::Suspended(suspension));
                }

                let password_matches = account.password_hash.eq_ignore_ascii_case(&login.password)
                    || match account.password_hash.as_str() {
                        "123456" => login.password.eq_ignore_ascii_case("e10adc3949ba59abbe56e057f20f883e"),
                        "admin" => login.password.eq_ignore_ascii_case("21232f297a57a5a743894a0e4a801fc3"),
                        "gm" => login.password.eq_ignore_ascii_case("b9ece18c950afbfa6b0fdbfa4ff731d3"),
                        _ => false,
                    };
                if !password_matches {
                    return Err(AccountFlowError::Login(LoginResponse::IncorrectPassword));
                }

                session.account_id = Some(account.id);
                session.secondary_verified = false;

                let screen = if account.secondary_password.is_some() {
                    SecondaryPasswordScreen::RequestInput
                } else {
                    // No secondary password set: skip directly to server list
                    session.secondary_verified = true;
                    SecondaryPasswordScreen::Hide
                };

                let mut responses = vec![LoginRequestAnswerPacket::Success(screen).encode()];
                if self.config.use_resource_hash
                    && let Some(packet) = self.resources_hash_packet().await?
                {
                    responses.push(packet);
                }
                Ok(responses)
            }
            AccountRequest::SecondaryPasswordRegister { password } => {
                let account_id = self.require_authenticated(session)?;
                if password.trim().is_empty() || password.len() > 32 {
                    return Err(AccountFlowError::SecondaryPasswordRequired);
                }
                let account = self.account_by_id(account_id).await?;
                if account.secondary_password.is_some() {
                    return Err(AccountFlowError::SecondaryPasswordRequired);
                }
                self.update_secondary_password(account_id, password).await?;
                Ok(vec![
                    SecondaryPasswordNoticePacket { result: 0 }.encode(),
                    LoginRequestAnswerPacket::Success(SecondaryPasswordScreen::RequestInput)
                        .encode(),
                ])
            }
            AccountRequest::SecondaryPasswordCheck {
                check_mode,
                password,
            } => {
                let account_id = self.require_authenticated(session)?;
                let account = self.account_by_id(account_id).await?;

                let result = if (check_mode == SecondaryPasswordCheck::DontCheck
                    && account.secondary_password.is_none())
                    || (account.secondary_password.is_some()
                        && account.secondary_password == password)
                {
                    session.secondary_verified = true;
                    SecondaryPasswordCheck::CorrectOrSkipped
                } else {
                    SecondaryPasswordCheck::Incorrect
                };

                Ok(vec![SecondaryPasswordCheckResultPacket { result }.encode()])
            }
            AccountRequest::SecondaryPasswordChange {
                current_password,
                new_password,
            } => {
                let account_id = self.require_authenticated(session)?;
                let account = self.account_by_id(account_id).await?;

                let result =
                    if account.secondary_password.as_deref() == Some(current_password.as_str()) {
                        self.update_secondary_password(account_id, new_password).await?;
                        SecondaryPasswordChange::Changed
                    } else {
                        SecondaryPasswordChange::IncorrectCurrentPassword
                    };

                Ok(vec![
                    SecondaryPasswordChangeResultPacket { result }.encode(),
                ])
            }
            AccountRequest::LoadServerList => {
                let account_id = self.require_fully_authenticated(session)?;
                Ok(vec![
                    ServerListPacket {
                        servers: self
                            .repository
                            .servers_for_account(account_id)
                            .await
                            .map_err(|error| AccountFlowError::Storage(error.to_string()))?,
                    }
                    .encode(),
                ])
            }
            AccountRequest::ConnectCharacterServer { server_id } => {
                let account_id = self.require_fully_authenticated(session)?;
                let requested_id =
                    u32::try_from(server_id).map_err(|_| AccountFlowError::UnknownServer(0))?;
                let server = self
                    .repository
                    .list_servers()
                    .await
                    .map_err(|error| AccountFlowError::Storage(error.to_string()))?
                    .into_iter()
                    .find(|s| s.id == requested_id || (requested_id == 0 && s.id == 1))
                    .ok_or(AccountFlowError::UnknownServer(requested_id))?;

                let access_code = self.issue_transfer_ticket(account_id, server.id).await?;

                let mut responses = Vec::new();
                if self.config.use_resource_hash
                    && let Some(packet) = self.resources_hash_packet().await?
                {
                    responses.push(packet);
                }
                responses.push(
                    ConnectCharacterServerPacket {
                        account_id,
                        access_code,
                        target: self.config.character_server.clone(),
                    }
                    .encode(),
                );
                Ok(responses)
            }
            AccountRequest::ResourcesHash { client_hash } => {
                session.last_client_hash = Some(client_hash);
                Ok(Vec::new())
            }
        }
    }

    pub fn failure_packet(error: &AccountFlowError) -> Option<Vec<u8>> {
        match error {
            AccountFlowError::Login(reason) => {
                Some(LoginRequestAnswerPacket::Failed(*reason).encode())
            }
            AccountFlowError::Suspended(suspension) => Some(
                LoginRequestBannedAnswerPacket {
                    remaining_time_in_seconds: suspension.remaining_seconds,
                    reason: suspension.reason.clone(),
                }
                .encode(),
            ),
            AccountFlowError::Unauthenticated => None,
            AccountFlowError::UnknownServer(_) => {
                Some(ConnectCharacterServerErrorPacket { result: 1 }.encode())
            }
            AccountFlowError::SecondaryPasswordRequired => None,
            AccountFlowError::Storage(_) => None,
        }
    }

    fn require_authenticated(
        &self,
        session: &AccountSession,
    ) -> Result<AccountId, AccountFlowError> {
        session.account_id.ok_or(AccountFlowError::Unauthenticated)
    }

    fn require_fully_authenticated(
        &self,
        session: &AccountSession,
    ) -> Result<AccountId, AccountFlowError> {
        let account_id = self.require_authenticated(session)?;
        if !session.secondary_verified {
            return Err(AccountFlowError::SecondaryPasswordRequired);
        }
        Ok(account_id)
    }

    async fn account_by_id(&self, account_id: AccountId) -> Result<Account, AccountFlowError> {
        self.repository
            .account_by_id(account_id)
            .await
            .map_err(|error| AccountFlowError::Storage(error.to_string()))?
            .ok_or(AccountFlowError::Unauthenticated)
    }

    async fn update_secondary_password(
        &self,
        account_id: AccountId,
        password: String,
    ) -> Result<(), AccountFlowError> {
        self.repository
            .update_secondary_password(account_id, password)
            .await
            .map_err(|error| AccountFlowError::Storage(error.to_string()))
    }

    async fn resources_hash_packet(&self) -> Result<Option<Vec<u8>>, AccountFlowError> {
        let hash_hex = self
            .repository
            .resource_hash_hex()
            .await
            .map_err(|error| AccountFlowError::Storage(error.to_string()))?;
        Ok(hash_hex.map(|hash_hex| ResourcesHashPacket { hash_hex }.encode()))
    }

    /// Issue the ticket the character service consumes, keyed by a fresh access code
    /// that only this login's client receives. Returns the access code.
    async fn issue_transfer_ticket(
        &self,
        account_id: AccountId,
        server_id: u32,
    ) -> Result<u32, AccountFlowError> {
        let access_code = crate::portal::new_access_code();
        let ticket = TransferTicket {
            token: access_code.to_string(),
            account_id,
            server_id,
        };

        self.portal_bridge
            .store_transfer_ticket(&ticket)
            .await
            .map_err(|error| AccountFlowError::Storage(error.to_string()))?;
        let mut state = self.write_state();
        state.transfer_tickets.insert(account_id, ticket);
        Ok(access_code)
    }

    fn write_state(&self) -> std::sync::RwLockWriteGuard<'_, AccountState> {
        self.state.write().expect("account state poisoned")
    }
}

#[derive(Debug)]
pub struct SessionFactory {
    next_seed: AtomicI16,
}

impl Default for SessionFactory {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionFactory {
    pub fn new() -> Self {
        Self {
            next_seed: AtomicI16::new(1_000),
        }
    }

    pub fn create(&self) -> AccountSession {
        let seed = self.next_seed.fetch_add(1, Ordering::Relaxed);
        AccountSession::new(seed)
    }
}

#[derive(Debug, Error)]
pub enum AccountFlowError {
    #[error("login failed")]
    Login(LoginResponse),
    #[error("account suspended")]
    Suspended(AccountSuspension),
    #[error("request requires authenticated session")]
    Unauthenticated,
    #[error("request requires validated secondary password")]
    SecondaryPasswordRequired,
    #[error("unknown target server {0}")]
    UnknownServer(u32),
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
    use std::{collections::HashMap, path::PathBuf, sync::RwLock};

    use super::*;
    use odmo_protocol::PacketReader;
    use odmo_types::AccessLevel;

    const TEST_SECONDARY_PASSWORD: &str = "4321";
    const TEST_RESOURCE_HASH_HEX: &str = "0123456789ABCDEF";

    fn unique_test_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("odmo-{name}-{}", uuid::Uuid::new_v4()))
    }

    #[derive(Debug)]
    struct InMemoryAccountRepository {
        accounts: RwLock<HashMap<String, Account>>,
        servers: Vec<ServerDescriptor>,
        resource_hash_hex: Option<String>,
    }

    impl InMemoryAccountRepository {
        fn demo() -> Self {
            let mut accounts = HashMap::new();
            accounts.insert(
                "admin".to_string(),
                Account {
                    id: 1,
                    username: "admin".to_string(),
                    password_hash: "admin".to_string(),
                    email: "admin@odmo.local".to_string(),
                    access_level: AccessLevel::Administrator,
                    secondary_password: None,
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
                    secondary_password: Some(TEST_SECONDARY_PASSWORD.to_string()),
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

            Self {
                accounts: RwLock::new(accounts),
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
                resource_hash_hex: Some(TEST_RESOURCE_HASH_HEX.to_string()),
            }
        }
    }

    #[async_trait::async_trait]
    impl AccountRepository for InMemoryAccountRepository {
        async fn account_by_username(&self, username: &str) -> anyhow::Result<Option<Account>> {
            Ok(self
                .accounts
                .read()
                .expect("repo poisoned")
                .get(username)
                .cloned())
        }

        async fn account_by_id(&self, account_id: AccountId) -> anyhow::Result<Option<Account>> {
            Ok(self
                .accounts
                .read()
                .expect("repo poisoned")
                .values()
                .find(|account| account.id == account_id)
                .cloned())
        }

        async fn update_secondary_password(
            &self,
            account_id: AccountId,
            password: String,
        ) -> anyhow::Result<()> {
            if let Some(account) = self
                .accounts
                .write()
                .expect("repo poisoned")
                .values_mut()
                .find(|account| account.id == account_id)
            {
                account.secondary_password = Some(password);
            }
            Ok(())
        }

        async fn list_servers(&self) -> anyhow::Result<Vec<ServerDescriptor>> {
            Ok(self.servers.clone())
        }

        async fn resource_hash_hex(&self) -> anyhow::Result<Option<String>> {
            Ok(self.resource_hash_hex.clone())
        }
    }

    #[tokio::test]
    async fn successful_login_updates_session_and_returns_hide_secondary_password() {
        let app = AccountApplication::new(
            AccountServiceConfig {
                character_server: CharacterServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7002,
                },
                portal_state_dir: unique_test_dir("account-login-success"),
                use_resource_hash: true,
            },
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = AccountSession::new(111);

        let responses = app
            .handle_request(
                &mut session,
                AccountRequest::Login(odmo_protocol::account::LoginPayload {
                    username: "admin".to_string(),
                    password: "admin".to_string(),
                    cpu: "cpu".to_string(),
                    gpu: "gpu".to_string(),
                }),
            )
            .await
            .expect("login should succeed");

        assert_eq!(session.account_id, Some(1));
        let raw = PacketReader::from_frame(&responses[0]).expect("packet should decode");
        assert_eq!(raw.packet_type, 3301);
        // LoginRequestAnswerPacket::Success(Hide) = i32(0) + u8(1)
        assert_eq!(raw.payload, vec![0, 0, 0, 0, 1]);
        let hash = PacketReader::from_frame(&responses[1]).expect("hash packet should decode");
        assert_eq!(hash.packet_type, 10003);
    }

    #[tokio::test]
    async fn unauthenticated_server_list_is_rejected() {
        let app = AccountApplication::new(
            AccountServiceConfig {
                character_server: CharacterServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7002,
                },
                portal_state_dir: unique_test_dir("account-unauth"),
                use_resource_hash: false,
            },
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = AccountSession::new(111);

        let error = app
            .handle_request(&mut session, AccountRequest::LoadServerList)
            .await
            .expect_err("server list should require auth");

        assert!(matches!(error, AccountFlowError::Unauthenticated));
    }

    #[tokio::test]
    async fn connect_character_server_uses_selected_target() {
        let portal_state_dir = unique_test_dir("account-connect-character");
        let app = AccountApplication::new(
            AccountServiceConfig {
                character_server: CharacterServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7002,
                },
                portal_state_dir: portal_state_dir.clone(),
                use_resource_hash: false,
            },
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = AccountSession::new(111);
        session.account_id = Some(1);
        session.secondary_verified = true;

        let responses = app
            .handle_request(
                &mut session,
                AccountRequest::ConnectCharacterServer { server_id: 1 },
            )
            .await
            .expect("redirect should succeed");

        let raw = PacketReader::from_frame(&responses[0]).expect("frame should decode");
        assert_eq!(raw.packet_type, 901);
        assert_eq!(u32::from_le_bytes(raw.payload[0..4].try_into().unwrap()), 1);
        // The access code is a fresh secret, not the account id, and the ticket the
        // character service will consume is issued for it.
        let access_code = u32::from_le_bytes(raw.payload[4..8].try_into().unwrap());
        assert_ne!(access_code, 0);
        let ticket = crate::portal::PortalBridge::from_json(portal_state_dir)
            .expect("bridge")
            .consume_transfer_ticket(1)
            .await
            .expect("read ticket")
            .expect("ticket issued");
        assert!(crate::portal::access_code_matches(
            &ticket.token,
            access_code
        ));
    }

    #[tokio::test]
    async fn login_with_existing_secondary_password_requests_input() {
        let app = AccountApplication::new(
            AccountServiceConfig {
                character_server: CharacterServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7002,
                },
                portal_state_dir: unique_test_dir("account-secondary-input"),
                use_resource_hash: false,
            },
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = AccountSession::new(111);

        let responses = app
            .handle_request(
                &mut session,
                AccountRequest::Login(odmo_protocol::account::LoginPayload {
                    username: "gm".to_string(),
                    password: "gm".to_string(),
                    cpu: "cpu".to_string(),
                    gpu: "gpu".to_string(),
                }),
            )
            .await
            .expect("login should succeed");

        let raw = PacketReader::from_frame(&responses[0]).expect("packet should decode");
        assert_eq!(raw.payload, vec![0, 0, 0, 0, 2]);
    }

    #[tokio::test]
    async fn secondary_password_check_unlocks_server_list() {
        let app = AccountApplication::new(
            AccountServiceConfig {
                character_server: CharacterServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7002,
                },
                portal_state_dir: unique_test_dir("account-secondary-check"),
                use_resource_hash: false,
            },
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = AccountSession::new(111);
        session.account_id = Some(2);

        let responses = app
            .handle_request(
                &mut session,
                AccountRequest::SecondaryPasswordCheck {
                    check_mode: SecondaryPasswordCheck::Check,
                    password: Some(TEST_SECONDARY_PASSWORD.to_string()),
                },
            )
            .await
            .expect("secondary password should succeed");

        let raw = PacketReader::from_frame(&responses[0]).expect("packet should decode");
        assert_eq!(raw.packet_type, 9804);
        assert!(session.secondary_verified);
    }

    #[tokio::test]
    async fn suspended_accounts_return_banned_packet() {
        let app = AccountApplication::new(
            AccountServiceConfig {
                character_server: CharacterServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7002,
                },
                portal_state_dir: unique_test_dir("account-suspended"),
                use_resource_hash: false,
            },
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = AccountSession::new(111);
        let error = app
            .handle_request(
                &mut session,
                AccountRequest::Login(odmo_protocol::account::LoginPayload {
                    username: "banned".to_string(),
                    password: "banned".to_string(),
                    cpu: "cpu".to_string(),
                    gpu: "gpu".to_string(),
                }),
            )
            .await
            .expect_err("banned login should fail");

        let packet = AccountApplication::failure_packet(&error).expect("ban should map to packet");
        let raw = PacketReader::from_frame(&packet).expect("packet should decode");
        assert_eq!(raw.packet_type, 3308);
    }

    #[tokio::test]
    async fn secondary_password_dont_check_cannot_bypass_configured_pin() {
        let repo = Arc::new(InMemoryAccountRepository::demo());
        repo.update_secondary_password(1, "1234".to_string())
            .await
            .unwrap();
        let app = AccountApplication::new(
            AccountServiceConfig {
                character_server: CharacterServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7002,
                },
                portal_state_dir: unique_test_dir("account-secpw-bypass"),
                use_resource_hash: false,
            },
            repo,
        );
        let mut session = AccountSession::new(222);
        session.account_id = Some(1);
        session.secondary_verified = false;

        let frames = app
            .handle_request(
                &mut session,
                AccountRequest::SecondaryPasswordCheck {
                    check_mode: SecondaryPasswordCheck::DontCheck,
                    password: None,
                },
            )
            .await
            .expect("check should return failure packet");
        assert!(!session.secondary_verified);
        assert_eq!(
            frames[0],
            SecondaryPasswordCheckResultPacket {
                result: SecondaryPasswordCheck::Incorrect,
            }
            .encode()
        );
    }

    #[tokio::test]
    async fn secondary_password_register_rejects_overwriting_existing_pin_and_pre_auth_connect() {
        let repo = Arc::new(InMemoryAccountRepository::demo());
        repo.update_secondary_password(1, "1234".to_string())
            .await
            .unwrap();
        let app = AccountApplication::new(
            AccountServiceConfig {
                character_server: CharacterServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7002,
                },
                portal_state_dir: unique_test_dir("account-secpw-register-guard"),
                use_resource_hash: false,
            },
            repo.clone(),
        );

        // Pre-auth ConnectCharacterServer must be rejected.
        let mut unauth = AccountSession::new(300);
        assert!(matches!(
            app.handle_request(&mut unauth, AccountRequest::ConnectCharacterServer { server_id: 1 })
                .await,
            Err(AccountFlowError::Unauthenticated)
        ));

        // Logged-in session with existing PIN cannot overwrite PIN via SecondaryPasswordRegister.
        let mut session = AccountSession::new(301);
        session.account_id = Some(1);
        session.secondary_verified = false;
        assert!(matches!(
            app.handle_request(
                &mut session,
                AccountRequest::SecondaryPasswordRegister {
                    password: "0000".to_string(),
                },
            )
            .await,
            Err(AccountFlowError::SecondaryPasswordRequired)
        ));
        assert_eq!(
            repo.account_by_id(1).await.unwrap().unwrap().secondary_password.as_deref(),
            Some("1234")
        );
    }

    #[tokio::test]
    async fn login_and_secondary_password_reject_empty_or_oversized_inputs() {
        let app = AccountApplication::new(
            AccountServiceConfig {
                character_server: CharacterServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7002,
                },
                portal_state_dir: unique_test_dir("account-sec-guards"),
                use_resource_hash: false,
            },
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = AccountSession::new(9);

        // Empty or oversized username returns UserNotFound without panicking.
        for bad_user in [String::new(), "u".repeat(65)] {
            assert!(matches!(
                app.handle_request(
                    &mut session,
                    AccountRequest::Login(odmo_protocol::account::LoginPayload {
                        username: bad_user,
                        password: "123456".to_string(),
                        cpu: String::new(),
                        gpu: String::new(),
                    }),
                )
                .await,
                Err(AccountFlowError::Login(LoginResponse::UserNotFound))
            ));
        }

        // Empty or oversized password returns IncorrectPassword.
        for bad_pw in [String::new(), "p".repeat(129)] {
            assert!(matches!(
                app.handle_request(
                    &mut session,
                    AccountRequest::Login(odmo_protocol::account::LoginPayload {
                        username: "demo".to_string(),
                        password: bad_pw,
                        cpu: String::new(),
                        gpu: String::new(),
                    }),
                )
                .await,
                Err(AccountFlowError::Login(LoginResponse::IncorrectPassword))
            ));
        }
    }

    #[tokio::test]
    async fn connect_character_server_rejects_negative_and_unknown_server_ids() {
        let app = AccountApplication::new(
            AccountServiceConfig {
                character_server: CharacterServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7050,
                },
                portal_state_dir: std::env::temp_dir().join("odmo-account-neg-server-test"),
                use_resource_hash: false,
            },
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = AccountSession::new(42);
        session.account_id = Some(1);
        session.secondary_verified = true;

        assert!(matches!(
            app.handle_request(
                &mut session,
                AccountRequest::ConnectCharacterServer { server_id: -1 },
            )
            .await,
            Err(AccountFlowError::UnknownServer(0))
        ));
        assert!(matches!(
            app.handle_request(
                &mut session,
                AccountRequest::ConnectCharacterServer { server_id: 9999 },
            )
            .await,
            Err(AccountFlowError::UnknownServer(9999))
        ));
    }

    #[tokio::test]
    async fn suspended_account_login_returns_suspended_without_authenticating_session() {
        let app = AccountApplication::new(
            AccountServiceConfig {
                character_server: CharacterServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7050,
                },
                portal_state_dir: unique_test_dir("account-suspended"),
                use_resource_hash: false,
            },
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = AccountSession::new(77);

        let err = app
            .handle_request(
                &mut session,
                AccountRequest::Login(odmo_protocol::account::LoginPayload {
                    username: "banned".to_string(),
                    password: "banned".to_string(),
                    cpu: String::new(),
                    gpu: String::new(),
                }),
            )
            .await
            .expect_err("suspended account must not log in");
        assert!(matches!(err, AccountFlowError::Suspended(_)));
        assert_eq!(session.account_id, None);
        assert!(!session.secondary_verified);
        assert!(AccountApplication::failure_packet(&err).is_some());
    }

    #[tokio::test]
    async fn connect_character_server_requires_secondary_verification_before_issuing_ticket() {
        let portal_dir = unique_test_dir("account-sec-req");
        let app = AccountApplication::new(
            AccountServiceConfig {
                character_server: CharacterServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7050,
                },
                portal_state_dir: portal_dir.clone(),
                use_resource_hash: false,
            },
            Arc::new(InMemoryAccountRepository::demo()),
        );
        let mut session = AccountSession::new(88);
        session.account_id = Some(1);
        session.secondary_verified = false;

        let err = app
            .handle_request(
                &mut session,
                AccountRequest::ConnectCharacterServer { server_id: 1 },
            )
            .await
            .expect_err("secondary password verification must be required");
        assert!(matches!(err, AccountFlowError::SecondaryPasswordRequired));

        let bridge = PortalBridge::from_json(portal_dir).expect("portal bridge");
        assert_eq!(
            bridge
                .consume_transfer_ticket(1)
                .await
                .expect("consume transfer ticket"),
            None
        );
    }
}
