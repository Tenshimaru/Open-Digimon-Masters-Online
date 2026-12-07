#[allow(dead_code)]
mod support;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use odmo_application::{
    BroadcastSink,
    account::{AccountApplication, AccountFlowError, AccountServiceConfig, AccountSession},
    character::{
        CharacterApplication, CharacterFlowError, CharacterRepository, CharacterServiceConfig,
        CharacterSession,
    },
    game::{GameApplication, GameFlowError, GameServiceConfig, GameSession},
    portal::{PortalBridge, PortalStore},
};
use odmo_protocol::{
    AccountRequest, CharacterRequest, GameRequest, MultiSellEntry, account::LoginPayload,
};
use odmo_types::{
    CharacterServerTarget, ConsignedShopListing, GameServerTarget, GameSessionTicket, ItemRecord,
    TransferTicket,
};
use support::TestDb;

fn dummy_portal_dir() -> PathBuf {
    std::env::temp_dir().join(format!("odmo-unused-portal-{}", std::process::id()))
}

struct RecordingBroadcast {
    online: HashSet<u64>,
    sent: Mutex<Vec<(u64, Vec<u8>)>>,
}

impl RecordingBroadcast {
    fn new(online: impl IntoIterator<Item = u64>) -> Self {
        Self {
            online: online.into_iter().collect(),
            sent: Mutex::new(Vec::new()),
        }
    }
}

impl BroadcastSink for RecordingBroadcast {
    fn send_to(&self, character_id: u64, packet: &[u8]) -> anyhow::Result<()> {
        self.sent
            .lock()
            .expect("broadcast lock")
            .push((character_id, packet.to_vec()));
        Ok(())
    }

    fn is_online(&self, character_id: u64) -> bool {
        self.online.contains(&character_id)
    }

    fn send_to_visible(
        &self,
        _map_id: i16,
        _channel: u8,
        _exclude_character_id: u64,
        _packet: &[u8],
    ) -> anyhow::Result<()> {
        Ok(())
    }

    fn send_to_all_except(
        &self,
        _exclude_character_id: u64,
        _packet: &[u8],
    ) -> anyhow::Result<()> {
        Ok(())
    }

    fn update_location(&self, _character_id: u64, _map_id: i16, _channel: u8) {}
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn account_app_propagates_pg_transfer_ticket_and_resource_hash_errors() -> anyhow::Result<()>
{
    let db = TestDb::migrated().await?;
    let repo = Arc::new(db.repository());
    repo.seed_demo_world().await?;

    let app = AccountApplication::new(
        AccountServiceConfig {
            character_server: CharacterServerTarget {
                address: "127.0.0.1".to_string(),
                port: 7050,
            },
            portal_state_dir: dummy_portal_dir(),
            use_resource_hash: true,
        },
        repo.clone(),
    )
    .with_portal_bridge(PortalBridge::from_store(db.portal_store()));

    // Authenticate account 1 (admin, no secondary password).
    let mut session = AccountSession::new(100);
    let login_res = app
        .handle_request(
            &mut session,
            AccountRequest::Login(LoginPayload {
                username: "admin".to_string(),
                password: "admin".to_string(),
                cpu: "TestCPU".to_string(),
                gpu: "TestGPU".to_string(),
            }),
        ).await?;
    assert!(!login_res.is_empty());

    // Mark secondary password verified so ConnectCharacterServer proceeds to issue_transfer_ticket,
    // then delete account 1 so storing transfer_tickets hits a real FK error.
    session.secondary_verified = true;
    sqlx::query("DELETE FROM accounts WHERE id = 1")
        .execute(db.pool())
        .await?;

    let fk_err = app
        .handle_request(
            &mut session,
            AccountRequest::ConnectCharacterServer { server_id: 1 },
        ).await
        .expect_err("FK violation on transfer_tickets must propagate");
    assert!(matches!(fk_err, AccountFlowError::Storage(_)));
    assert!(AccountApplication::failure_packet(&fk_err).is_none());

    // Drop server_config so resource_hash_hex fails explicitly during Login with use_resource_hash=true.
    sqlx::query("DROP TABLE server_config")
        .execute(db.pool())
        .await?;
    let mut hash_session = AccountSession::new(101);
    let hash_err = app
        .handle_request(
            &mut hash_session,
            AccountRequest::Login(LoginPayload {
                username: "gm".to_string(),
                password: "gm".to_string(),
                cpu: "TestCPU".to_string(),
                gpu: "TestGPU".to_string(),
            }),
        ).await
        .expect_err("missing server_config must propagate as AccountFlowError::Storage");
    assert!(matches!(hash_err, AccountFlowError::Storage(_)));

    // Closed pool must propagate cleanly without panicking on Login and LoadServerList.
    db.pool().close().await;
    let closed_login = app
        .handle_request(
            &mut hash_session,
            AccountRequest::Login(LoginPayload {
                username: "admin".to_string(),
                password: "admin".to_string(),
                cpu: "TestCPU".to_string(),
                gpu: "TestGPU".to_string(),
            }),
        ).await
        .expect_err("closed pool must return Storage error on Login");
    assert!(matches!(closed_login, AccountFlowError::Storage(_)));
    assert!(AccountApplication::failure_packet(&closed_login).is_none());

    let closed_servers = app
        .handle_request(&mut session, AccountRequest::LoadServerList).await
        .expect_err("closed pool must return Storage error on LoadServerList");
    assert!(matches!(closed_servers, AccountFlowError::Storage(_)));

    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn character_app_propagates_pg_ticket_and_map_repair_errors() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = Arc::new(db.repository());
    repo.seed_demo_world().await?;
    let store = db.portal_store();

    let app = CharacterApplication::new(
        CharacterServiceConfig {
            game_server: GameServerTarget {
                address: "127.0.0.1".to_string(),
                port: 7607,
            },
            portal_state_dir: dummy_portal_dir(),
        },
        repo.clone(),
        repo.clone(),
    )
    .with_portal_bridge(PortalBridge::from_store(store.clone()));

    let access_code = 424_242u32;
    store.store_transfer_ticket(&TransferTicket {
        token: access_code.to_string(),
        account_id: 1,
        server_id: 1,
    }).await?;

    let mut session = CharacterSession::new(200);
    let list = app.handle_request(
        &mut session,
        CharacterRequest::RequestCharacters {
            account_id: 1,
            access_code,
        },
    ).await?;
    assert!(!list.is_empty());

    // Break game_session_tickets so store_game_session_ticket fails explicitly during GetCharacterPosition.
    sqlx::query("DROP TABLE game_session_tickets")
        .execute(db.pool())
        .await?;
    let ticket_err = app
        .handle_request(&mut session, CharacterRequest::GetCharacterPosition { slot: 0 }).await
        .expect_err("store_game_session_ticket failure must propagate");
    assert!(matches!(ticket_err, CharacterFlowError::Storage(_)));

    // Recreate game_session_tickets and test legacy map_id = 0 repair propagation via a BEFORE UPDATE trigger error.
    sqlx::query(
        "CREATE TABLE game_session_tickets ( \
             account_id BIGINT PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE, \
             token TEXT NOT NULL, \
             character_id BIGINT NOT NULL REFERENCES characters(id) ON DELETE CASCADE, \
             created_at TIMESTAMPTZ NOT NULL DEFAULT NOW() \
         )",
    )
    .execute(db.pool())
    .await?;
    sqlx::query("UPDATE characters SET current_map_id = 0 WHERE id = 100")
        .execute(db.pool())
        .await?;
    sqlx::query(
        "CREATE OR REPLACE FUNCTION fail_character_map_update() RETURNS trigger AS $$ \
         BEGIN \
             RAISE EXCEPTION 'injected update_character_map failure'; \
         END; \
         $$ LANGUAGE plpgsql",
    )
    .execute(db.pool())
    .await?;
    sqlx::query(
        "CREATE TRIGGER trg_fail_map_update BEFORE UPDATE OF current_map_id ON characters \
         FOR EACH ROW EXECUTE FUNCTION fail_character_map_update()",
    )
    .execute(db.pool())
    .await?;

    let map_err = app
        .handle_request(&mut session, CharacterRequest::GetCharacterPosition { slot: 0 }).await
        .expect_err("update_character_map failure must propagate");
    assert!(matches!(map_err, CharacterFlowError::Storage(_)));

    // Closed pool on CreateCharacter must return Storage error cleanly.
    db.pool().close().await;
    let create_err = app
        .handle_request(
            &mut session,
            CharacterRequest::CreateCharacter {
                slot: 1,
                tamer_model: 80001,
                tamer_name: "ClosedTamer".to_string(),
                partner_model: 31001,
                partner_name: "ClosedPartner".to_string(),
            },
        ).await
        .expect_err("closed pool must return Storage error on CreateCharacter");
    assert!(matches!(create_err, CharacterFlowError::Storage(_)));

    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn game_app_try_new_fails_on_closed_pool_or_corrupt_guilds() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = Arc::new(db.repository());
    repo.seed_demo_world().await?;

    // Corrupt a guild snapshot row so load_guilds fails explicitly.
    sqlx::query(
        "INSERT INTO guilds (id, name, leader_id, snapshot) \
         VALUES (99, 'CorruptGuild', NULL, '123'::jsonb)",
    )
    .execute(db.pool())
    .await?;

    let corrupt_err = GameApplication::try_new(
        GameServiceConfig {
            portal_state_dir: dummy_portal_dir(),
        },
        repo.clone(),
        PortalBridge::from_store(db.portal_store()),
    ).await
    .err()
    .expect("try_new must fail on corrupt guild JSONB");
    assert!(
        corrupt_err.to_string().contains("guilds.snapshot"),
        "unexpected error: {corrupt_err:#}"
    );

    // Fix row, verify try_new succeeds, then close pool and assert try_new fails.
    sqlx::query("DELETE FROM guilds WHERE id = 99")
        .execute(db.pool())
        .await?;
    assert!(
        GameApplication::try_new(
            GameServiceConfig {
                portal_state_dir: dummy_portal_dir(),
            },
            repo.clone(),
            PortalBridge::from_store(db.portal_store()),
        ).await
        .is_ok()
    );

    db.pool().close().await;
    assert!(
        GameApplication::try_new(
            GameServiceConfig {
                portal_state_dir: dummy_portal_dir(),
            },
            repo,
            PortalBridge::from_store(db.portal_store()),
        ).await
        .is_err()
    );

    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn game_app_economy_never_pays_or_sells_for_zero_on_catalog_error() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = Arc::new(db.repository());
    repo.seed_demo_world().await?;

    // Prepare character 100 with known bits, inventory items (including craft material 70261),
    // and one repurchase log entry.
    let mut character = repo.character_by_id(100).await?.expect("seeded character 100");
    if character.inventory.items.len() < 2 {
        character.inventory.items.resize(2, ItemRecord::default());
    }
    character.inventory.items[0] = ItemRecord::new(5101, 5);
    character.inventory.items[1] = ItemRecord::new(70261, 3);
    character.inventory.bits = 100_000;
    repo.update_inventory(100, character.inventory.clone()).await?;
    repo.update_inventory_bits(100, 100_000).await?;
    repo.update_npc_repurchase_log(100, vec![ItemRecord::new(5101, 2)]).await?;

    let app = GameApplication::try_new(
        GameServiceConfig {
            portal_state_dir: dummy_portal_dir(),
        },
        repo.clone(),
        PortalBridge::from_store(db.portal_store()),
    ).await?;

    let mut session = GameSession::new(300);
    session.account_id = Some(1);
    session.character_id = Some(100);

    // Drop item_assets table so every economy/quest catalog read fails explicitly.
    sqlx::query("DROP TABLE item_assets")
        .execute(db.pool())
        .await?;

    let economy_requests: Vec<(&str, GameRequest)> = vec![
        (
            "NpcPurchase",
            GameRequest::NpcPurchase {
                vip: 0,
                npc_id: 90921,
                marker: 0,
                shop_slot: 0,
                purchase_count: 1,
                item_index: None,
            },
        ),
        (
            "NpcSell",
            GameRequest::NpcSell {
                vip: 0,
                npc_id: 90921,
                marker: 0,
                item_slot: 0,
                sell_amount: 1,
            },
        ),
        (
            "NpcMultiSell",
            GameRequest::NpcMultiSell {
                vip: 0,
                npc_id: 90921,
                items: vec![MultiSellEntry {
                    slot: 0,
                    item_id: 5101,
                    count: 1,
                }],
            },
        ),
        (
            "RepurchaseItem",
            GameRequest::RepurchaseItem {
                vip: 0,
                npc_id: 90921,
                index: 0,
            },
        ),
        (
            "ItemCraft",
            GameRequest::ItemCraft {
                npc_id: 91199,
                recipe_id: 4702,
                count: 1,
                sub_index: 0,
                flag: 0,
            },
        ),
        (
            "ItemReturn",
            GameRequest::ItemReturn {
                kind: 3,
                reserved: 0,
                item_slot: 0,
                count: 1,
            },
        ),
        ("QuestAccept", GameRequest::QuestAccept { quest_id: 4021 }),
        ("QuestDeliver", GameRequest::QuestDeliver { quest_id: 4404 }),
    ];

    // Seed quest 4404 as accepted so QuestDeliver reaches the item_assets lookup.
    let mut seeded_progress = repo
        .character_by_id(100)
        .await?
        .expect("character 100")
        .quest_progress;
    seeded_progress.in_progress.push(odmo_types::InProgressQuest {
        quest_id: 4404,
        ..Default::default()
    });
    repo.update_quest_progress(100, seeded_progress).await?;

    for (label, req) in economy_requests {
        let err = app
            .handle_request(&mut session, req).await
            .expect_err(&format!("{label} must propagate item_assets Storage error"));
        assert!(
            matches!(err, GameFlowError::Storage(_)),
            "{label} returned unexpected error: {err:?}"
        );
    }

    // Verify zero silent inventory wipes and zero 0-bit payouts occurred.
    let after = repo.character_by_id(100).await?.expect("character 100");
    assert_eq!(after.inventory_bits, 100_000);
    assert_eq!(after.inventory.items[0].item_id, 5101);
    assert_eq!(after.inventory.items[0].amount, 5);
    assert_eq!(after.inventory.items[1].item_id, 70261);
    assert_eq!(after.inventory.items[1].amount, 3);
    assert_eq!(after.npc_repurchase_log.len(), 1);

    // Also verify shop_by_npc errors propagate on NpcSell / NpcMultiSell / RepurchaseItem
    // even when item_assets is intact.
    sqlx::query(
        "CREATE TABLE item_assets (id INTEGER PRIMARY KEY, payload JSONB NOT NULL)",
    )
    .execute(db.pool())
    .await?;
    sqlx::query("DROP TABLE npc_shops")
        .execute(db.pool())
        .await?;

    for (label, req) in [
        (
            "NpcSell(shop_by_npc)",
            GameRequest::NpcSell {
                vip: 0,
                npc_id: 90921,
                marker: 0,
                item_slot: 0,
                sell_amount: 1,
            },
        ),
        (
            "NpcMultiSell(shop_by_npc)",
            GameRequest::NpcMultiSell {
                vip: 0,
                npc_id: 90921,
                items: vec![MultiSellEntry {
                    slot: 0,
                    item_id: 5101,
                    count: 1,
                }],
            },
        ),
        (
            "RepurchaseItem(shop_by_npc)",
            GameRequest::RepurchaseItem {
                vip: 0,
                npc_id: 90921,
                index: 0,
            },
        ),
    ] {
        let err = app
            .handle_request(&mut session, req).await
            .expect_err(&format!("{label} must propagate shop_by_npc Storage error"));
        assert!(matches!(err, GameFlowError::Storage(_)));
    }

    let final_char = repo.character_by_id(100).await?.expect("character 100");
    assert_eq!(final_char.inventory_bits, 100_000);
    assert_eq!(final_char.inventory.items[0].amount, 5);

    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn game_app_tamer_shop_buy_never_charges_buyer_if_seller_lookup_fails() -> anyhow::Result<()>
{
    let db = TestDb::migrated().await?;
    let repo = Arc::new(db.repository());
    repo.seed_demo_world().await?;

    repo.update_inventory_bits(100, 50_000).await?;
    repo.update_tamer_shop(
        200,
        vec![ConsignedShopListing {
            listing_id: 1,
            seller_id: 200,
            seller_name: "GmTamer".to_string(),
            item_id: 5101,
            amount: 2,
            price_per_unit: 5_000,
            created_at_unix: 1_700_000_000,
        }],
    ).await?;

    // Corrupt seller 200's inventory JSONB so search_characters_by_name / character_by_id fails explicitly
    // before buyer 100 is debited.
    sqlx::query("UPDATE characters SET inventory = '123'::jsonb WHERE id = 200")
        .execute(db.pool())
        .await?;

    let app = GameApplication::try_new(
        GameServiceConfig {
            portal_state_dir: dummy_portal_dir(),
        },
        repo.clone(),
        PortalBridge::from_store(db.portal_store()),
    ).await?;
    let mut session = GameSession::new(301);
    session.account_id = Some(1);
    session.character_id = Some(100);

    let err = app
        .handle_request(
            &mut session,
            GameRequest::TamerShopBuy {
                item_id: 5101,
                amount: 1,
            },
        ).await
        .expect_err("corrupt seller row must fail before debiting buyer");
    assert!(matches!(err, GameFlowError::Storage(_)));

    let buyer = repo.character_by_id(100).await?.expect("buyer 100");
    assert_eq!(buyer.inventory_bits, 50_000);
    assert!(
        !buyer.inventory.items.iter().any(|item| item.item_id == 5101),
        "buyer must not receive item on failed shop buy"
    );

    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn game_app_entry_revive_inspect_and_map_transition_propagate_storage_errors()
-> anyhow::Result<()> {
    // Part A: InitialInformation propagates union_hack_slots errors (corrupt union_hack_slots JSONB).
    {
        let db = TestDb::migrated().await?;
        let repo = Arc::new(db.repository());
        repo.seed_demo_world().await?;
        let store = db.portal_store();
        store.store_game_session_ticket(&GameSessionTicket {
            token: "777".to_string(),
            account_id: 1,
            character_id: 100,
        }).await?;
        sqlx::query("UPDATE characters SET union_hack_slots = '{\"bad\":true}'::jsonb WHERE id = 100")
            .execute(db.pool())
            .await?;

        let app = GameApplication::try_new(
            GameServiceConfig {
                portal_state_dir: dummy_portal_dir(),
            },
            repo,
            PortalBridge::from_store(store),
        ).await?;
        let mut session = GameSession::new(400);
        let err = app
            .handle_request(
                &mut session,
                GameRequest::InitialInformation {
                    account_id: 1,
                    access_code: 777,
                },
            ).await
            .expect_err("corrupt union_hack_slots must propagate as Storage error");
        assert!(matches!(err, GameFlowError::Storage(_)));
    }

    // Part B: ComplementarInformation propagates mails errors, and succeeds cleanly when session.account_id is None.
    {
        let db = TestDb::migrated().await?;
        let repo = Arc::new(db.repository());
        repo.seed_demo_world().await?;
        let app = GameApplication::try_new(
            GameServiceConfig {
                portal_state_dir: dummy_portal_dir(),
            },
            repo.clone(),
            PortalBridge::from_store(db.portal_store()),
        ).await?;

        // With account_id = None, ComplementarInformation skips update_welcome_flag cleanly.
        let mut no_acc_session = GameSession::new(401);
        no_acc_session.character_id = Some(100);
        no_acc_session.account_id = None;
        let ok_res = app.handle_request(&mut no_acc_session, GameRequest::ComplementarInformation).await?;
        assert!(!ok_res.is_empty());

        // Drop mails table so purge_expired_mails / list_mails_by_character fails explicitly.
        sqlx::query("DROP TABLE mails").execute(db.pool()).await?;
        let mut fail_session = GameSession::new(402);
        fail_session.account_id = Some(1);
        fail_session.character_id = Some(100);
        let err = app
            .handle_request(&mut fail_session, GameRequest::ComplementarInformation).await
            .expect_err("missing mails table must propagate Storage error");
        assert!(matches!(err, GameFlowError::Storage(_)));
    }

    // Part C: DieConfirm, OtherTamerDetailInfo, MailSend, GuildCreate, LootItem, and WarpGate propagate errors cleanly.
    {
        let db = TestDb::migrated().await?;
        let repo = Arc::new(db.repository());
        repo.seed_demo_world().await?;
        let app = GameApplication::try_new(
            GameServiceConfig {
                portal_state_dir: dummy_portal_dir(),
            },
            repo.clone(),
            PortalBridge::from_store(db.portal_store()),
        ).await?;

        let mut session = GameSession::new(403);
        session.account_id = Some(1);
        session.character_id = Some(100);

        // Inject map_regions update trigger failure for WarpGate (portal 105001).
        sqlx::query(
            "CREATE OR REPLACE FUNCTION fail_region_update() RETURNS trigger AS $$ \
             BEGIN \
                 RAISE EXCEPTION 'injected map_regions failure'; \
             END; \
             $$ LANGUAGE plpgsql",
        )
        .execute(db.pool())
        .await?;
        sqlx::query(
            "CREATE TRIGGER trg_fail_region BEFORE UPDATE OF current_map_id ON characters \
             FOR EACH ROW EXECUTE FUNCTION fail_region_update()",
        )
        .execute(db.pool())
        .await?;
        let warp_err = app
            .handle_request(&mut session, GameRequest::WarpGate { portal_id: 105001 }).await
            .expect_err("WarpGate must propagate update_character_map_region failure");
        assert!(matches!(warp_err, GameFlowError::Storage(_)));

        // Close pool and verify DieConfirm, OtherTamerDetailInfo, MailSend, GuildCreate, LootItem all propagate Storage/PortalBridge errors.
        db.pool().close().await;
        for (label, req) in [
            (
                "DieConfirm",
                GameRequest::DieConfirm {
                    masked_token: 0,
                    account_idx: 1,
                    access_code: 1,
                    net_version: 1,
                },
            ),
            (
                "OtherTamerDetailInfo",
                GameRequest::OtherTamerDetailInfo {
                    target_handler: 11_000,
                },
            ),
            (
                "MailSend",
                GameRequest::MailSend {
                    recipient: "GmTamer".to_string(),
                    title: "Hi".to_string(),
                    body: "Test".to_string(),
                    money: 0,
                    items: Vec::new(),
                },
            ),
            (
                "GuildCreate",
                GameRequest::GuildCreate {
                    guild_name: "FailGuild".to_string(),
                    inven_slot: 0,
                    npc_id: 1,
                },
            ),
            ("LootItem", GameRequest::LootItem { drop_handler: 50000 }),
        ] {
            let err = app
                .handle_request(&mut session, req).await
                .expect_err(&format!("{label} on closed pool must return Err"));
            assert!(
                matches!(
                    err,
                    GameFlowError::Storage(_) | GameFlowError::PortalBridge(_)
                ),
                "{label} returned unexpected error: {err:?}"
            );
        }
    }

    // Part D: Party map-change broadcast logs a warning on a corrupt peer row WITHOUT aborting the caller's WarpGate.
    {
        let db = TestDb::migrated().await?;
        let repo = Arc::new(db.repository());
        repo.seed_demo_world().await?;
        let broadcast = Arc::new(RecordingBroadcast::new([100u64, 200u64]));
        let app = GameApplication::try_new(
            GameServiceConfig {
                portal_state_dir: dummy_portal_dir(),
            },
            repo.clone(),
            PortalBridge::from_store(db.portal_store()),
        ).await?
        .with_broadcast(broadcast);

        let mut leader_session = GameSession::new(404);
        leader_session.account_id = Some(1);
        leader_session.character_id = Some(100);
        let mut peer_session = GameSession::new(405);
        peer_session.account_id = Some(2);
        peer_session.character_id = Some(200);

        // Form a 2-player party (100 invites 200, 200 accepts).
        app.handle_request(
            &mut leader_session,
            GameRequest::PartyInvite {
                target_name: "GmTamer".to_string(),
            },
        ).await?;
        app.handle_request(
            &mut peer_session,
            GameRequest::PartyInviteResponse {
                result_type: 1,
                inviter_name: "AdminTamer".to_string(),
            },
        ).await?;

        // Corrupt peer 200 so broadcast_party_member_map_change fails when loading peer 200.
        sqlx::query("UPDATE characters SET inventory = '123'::jsonb WHERE id = 200")
            .execute(db.pool())
            .await?;

        // Leader 100's WarpGate must STILL succeed despite peer 200 failing to load during broadcast.
        let warp_ok = app.handle_request(
            &mut leader_session,
            GameRequest::WarpGate { portal_id: 105001 },
        ).await?;
        assert!(!warp_ok.is_empty());
        let moved = repo.character_by_id(100).await?.expect("leader 100");
        assert_eq!(moved.map_id, 3);
    }

    Ok(())
}
