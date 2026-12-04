//! Persistence boundary tests for the combine catalogs and random-box pool.
//!
//! These assert that the JSON backend returns the seeded `odmo_types` catalog
//! values, and that the Postgres backend implements the same persistence-port
//! traits. The trait signatures return only `odmo_types` types, so no protocol
//! type can cross the persistence boundary.

use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use odmo_application::character::CharacterRepository;
use odmo_application::game::{
    DigiCombineRepository, GuildRepository, MailRepository, NpcShopRepository, PortalRepository,
    RandomBoxRepository, UnionCombineRepository,
};
use odmo_persistence::pg::PgRepository;
use odmo_persistence::{DEMO_CATALOG_ITEM_A, DEMO_CATALOG_ITEM_B, JsonRepository};
use odmo_types::{
    DigiCombineCatalog, GuildMemberSnapshot, GuildSnapshot, ItemRecord, MAIL_TYPE_PLAYER,
    MailRecord, RandomBoxReward, UnionCombineCatalog, UserSettingEntry,
};

/// Build a `JsonRepository` over a unique temp path so each test seeds a fresh
/// demo world without colliding with sibling tests.
fn fresh_json_repository() -> JsonRepository {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock before epoch")
        .as_nanos();
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut path = std::env::temp_dir();
    path.push("odmo-combine-tests");
    path.push(format!("world-{nanos}-{unique}.json"));
    JsonRepository::open_or_create(path).expect("seed JSON repository")
}

#[tokio::test]
async fn json_digi_combine_catalog_returns_seeded_catalog() {
    let repo = fresh_json_repository();

    // Binding to the explicit `odmo_types` type proves the return value never
    // carries a protocol type across the persistence boundary.
    let catalog: DigiCombineCatalog = repo
        .digi_combine_catalog().await
        .expect("digi combine catalog available");

    assert_eq!(catalog.rank_rows.len(), 2, "two seeded rank rows");
    assert_eq!(catalog.rank_rows[0].ceiling_type, 1);
    assert_eq!(catalog.rank_rows[0].weight, 80);
    assert_eq!(catalog.rank_rows[0].rewards.len(), 1);
    assert_eq!(catalog.rank_rows[0].rewards[0].item_id, 5101);
    assert_eq!(catalog.rank_rows[0].rewards[0].grade, 1);
    assert_eq!(catalog.rank_rows[1].weight, 20);
    assert_eq!(catalog.rank_rows[1].rewards[0].item_id, 5102);

    assert_eq!(catalog.item_list.len(), 2);
    assert_eq!(catalog.item_list[0].item_id, DEMO_CATALOG_ITEM_A);
    assert_eq!(catalog.item_list[0].group_id, 1);

    assert_eq!(catalog.item_groups.len(), 1);
    assert_eq!(catalog.item_groups[0].group_id, 1);
    assert_eq!(
        catalog.item_groups[0].members,
        vec![DEMO_CATALOG_ITEM_A, DEMO_CATALOG_ITEM_B]
    );

    assert_eq!(catalog.ceil_groups.len(), 1);
    assert_eq!(catalog.ceil_groups[0].ceiling_type, 1);
    assert_eq!(catalog.ceil_groups[0].entries.len(), 1);
    assert_eq!(catalog.ceil_groups[0].entries[0].value_b, 100);
}

#[tokio::test]
async fn json_union_combine_catalog_returns_seeded_catalog() {
    let repo = fresh_json_repository();

    // `UnionCombineCatalog` aliases `DigiCombineCatalog`; bind it explicitly to
    // keep the boundary type visible at the call site.
    let catalog: UnionCombineCatalog = repo
        .union_combine_catalog().await
        .expect("union combine catalog available");

    assert_eq!(catalog.rank_rows.len(), 2, "two seeded rank rows");
    assert_eq!(catalog.item_list.len(), 2);
    assert_eq!(catalog.item_groups.len(), 1);
    assert_eq!(catalog.ceil_groups.len(), 1);
    assert_eq!(catalog.ceil_groups[0].entries[0].value_b, 100);
}

#[tokio::test]
async fn json_random_box_rewards_returns_seeded_pool() {
    let repo = fresh_json_repository();

    let rewards: Vec<RandomBoxReward> = repo
        .random_box_rewards().await
        .expect("random box pool available");

    assert_eq!(rewards.len(), 3, "three seeded weighted rewards");
    assert_eq!(rewards[0].item_id, 5201);
    assert_eq!(rewards[0].amount, 1);
    assert_eq!(rewards[0].weight, 70);
    assert_eq!(rewards[1].item_id, 5202);
    assert_eq!(rewards[1].weight, 25);
    assert_eq!(rewards[2].item_id, 5203);
    assert_eq!(rewards[2].amount, 2);
    assert_eq!(rewards[2].weight, 5);

    // Weights form a non-degenerate distribution.
    let total: u32 = rewards.iter().map(|r| r.weight).sum();
    assert_eq!(total, 100);
}

#[tokio::test]
async fn json_map_105_shops_and_smoke_tamer_quest_seed_are_consistent() {
    let repo = fresh_json_repository();

    let s90921 = repo.shop_by_npc(90921, 105).await.unwrap().expect("90921 shop");
    assert_eq!(s90921.items.len(), 1);
    assert_eq!(s90921.items[0].item_id, 40001);

    let s90924 = repo.shop_by_npc(90924, 105).await.unwrap().expect("90924 shop");
    assert_eq!(s90924.items.len(), 27);
    assert_eq!(s90924.items[0].item_id, 12001);
    assert_eq!(s90924.items[26].item_id, 508);

    let s90927 = repo.shop_by_npc(90927, 105).await.unwrap().expect("90927 shop");
    assert_eq!(s90927.items.len(), 5);
    assert_eq!(s90927.items[0].item_id, 9000);
    assert_eq!(s90927.items[0].buy_price, 2000);
    assert_eq!(s90927.items[0].sell_price, 100);

    let s91208 = repo.shop_by_npc(91208, 105).await.unwrap().expect("91208 shop");
    assert_eq!(s91208.shop_type, 14);
    assert_eq!(s91208.items[0].item_index, 87);
    assert_eq!(s91208.items[0].item_id, 80901);
    assert_eq!(s91208.items[0].barter_item_id, 80907);

    let smoke = repo
        .character_by_id(300).await
        .unwrap()
        .expect("SmokeTamer should be seeded");
    assert_eq!(smoke.inventory_bits, 500_000);
    assert_eq!(smoke.inventory.bits, 500_000);
    assert_eq!(smoke.inventory.items[5].item_id, 79_828);
    assert_eq!(smoke.inventory.items[5].record[8], 1);
    assert_eq!(smoke.quest_progress.completed_data.len(), 288);
    for qid in [4020usize, 4021, 4022, 4023] {
        let bit = qid - 1;
        assert_ne!(
            smoke.quest_progress.completed_data[bit / 32] & (1 << (bit % 32)),
            0,
            "quest {qid} should be completed"
        );
    }
    let bit_4024 = 4024usize - 1;
    assert_eq!(
        smoke.quest_progress.completed_data[bit_4024 / 32] & (1 << (bit_4024 % 32)),
        0
    );
}

/// Compile-time proof that the Postgres backend implements the same
/// persistence-port traits as the JSON backend. Because every trait method
/// returns an `odmo_types` catalog/reward type, no protocol type can leak
/// across the persistence boundary. No database connection is required.
const _: fn() = || {
    fn assert_impl<
        T: DigiCombineRepository + UnionCombineRepository + RandomBoxRepository + NpcShopRepository,
    >() {
    }
    assert_impl::<PgRepository>();
    assert_impl::<JsonRepository>();
};

#[tokio::test]
async fn smoke_tamer_feature08_seed_and_symmetric_partner_switch() {
    let repo = fresh_json_repository();
    let smoke = repo
        .character_by_id(300).await
        .expect("load smoke tamer")
        .expect("SmokeTamer must exist");

    assert_eq!(smoke.inventory_bits, 500_000);
    assert_eq!(smoke.partner_current_slot, 1);
    assert_eq!(smoke.partner_level, 11);
    assert_eq!(smoke.inventory.items[12].item_id, 7001);
    assert_eq!(smoke.inventory.items[12].amount, 2);
    assert_eq!(smoke.inventory.items[13].item_id, 8101);
    assert_eq!(smoke.inventory.items[13].amount, 20);
    assert_eq!(smoke.inventory.items[14].item_id, 41_001);
    assert_eq!(smoke.inventory.items[14].amount, 1);
    assert_eq!(smoke.inventory.items[15].item_id, 41_001);
    assert_eq!(smoke.inventory.items[15].amount, 1);
    assert_eq!(smoke.inventory.items[16].item_id, 5061);
    assert_eq!(smoke.inventory.items[16].amount, 2);

    // Quest 361 bit must be set alongside Map 105 progression quests 4020..=4023.
    let q361 = 360usize;
    assert_ne!(
        smoke.quest_progress.completed_data[q361 / 32] & (1i32 << (q361 % 32)),
        0
    );

    // Same-slot switch is rejected; slot 2 swaps symmetrically Active <-> backup.
    assert!(repo.switch_partner(300, 1).await.expect("same slot").is_none());

    let after_first = repo
        .switch_partner(300, 2).await
        .expect("first switch")
        .expect("slot 2 exists");
    assert_eq!(after_first.partner_current_slot, 1);
    assert_eq!(after_first.partner_current_type, 31_002);
    assert_eq!(after_first.partner_name, "Gabumon");
    assert_eq!(
        after_first
            .partner_slots
            .iter()
            .find(|p| p.slot == 1)
            .expect("active slot")
            .digimon_type,
        31_002
    );
    assert_eq!(
        after_first
            .partner_slots
            .iter()
            .find(|p| p.slot == 2)
            .expect("backup slot")
            .digimon_type,
        31_001
    );

    let after_second = repo
        .switch_partner(300, 2).await
        .expect("second switch")
        .expect("slot 2 swaps back");
    assert_eq!(after_second.partner_current_slot, 1);
    assert_eq!(after_second.partner_current_type, 31_001);
    assert_eq!(after_second.partner_name, "Agumon");
    assert_eq!(after_second.partner_slots[0].evolutions.len(), 9);
    assert_eq!(after_second.partner_slots[0].evolutions[8].evolution_type, 71_015);
    assert_eq!(after_second.partner_slots[0].evolutions[8].unlocked, 0);
}

#[tokio::test]
async fn json_mail_settings_guild_portals_and_defaults_persist_across_reopen() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let path = std::env::temp_dir()
        .join("odmo-combine-tests")
        .join(format!("c10-roundtrip-{nanos}.json"));

    let smoke = {
        let repo = JsonRepository::open_or_create(path.clone()).expect("seed fresh json");
        let smoke = repo.character_by_id(300).await.unwrap().expect("SmokeTamer");
        assert_eq!(smoke.partner_clone_level, 1);
        assert_eq!(
            smoke
                .available_channels
                .iter()
                .map(|c| c.channel)
                .collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert_eq!(smoke.map_region.len(), 319);
        assert_eq!(smoke.inventory.items[3].item_id, 4811);
        assert_eq!(smoke.inventory.items[3].amount, 5);

        // Verify Map 105 & canonical portals from snapshot.
        let p3004 = repo.portal_by_id(3004).await.unwrap().expect("3004");
        assert_eq!((p3004.destination_map_id, p3004.destination_x, p3004.destination_y), (105, 46_521, 3_374));
        let p4001 = repo.portal_by_id(4001).await.unwrap().expect("4001");
        assert_eq!((p4001.destination_map_id, p4001.destination_x, p4001.destination_y), (105, 39_375, 30_935));
        let p20001 = repo.portal_by_id(20001).await.unwrap().expect("20001");
        assert_eq!((p20001.destination_map_id, p20001.destination_x, p20001.destination_y), (1303, 68_321, 39_426));
        assert_eq!(repo.portal_by_id(105001).await.unwrap().unwrap().destination_map_id, 3);
        assert_eq!(repo.portal_by_id(105002).await.unwrap().unwrap().destination_map_id, 110);
        assert_eq!(repo.portal_by_id(110001).await.unwrap().unwrap().destination_map_id, 105);
        assert_eq!(repo.portal_by_id(200002).await.unwrap().unwrap().destination_map_id, 105);

        repo.update_user_settings(
            300,
            vec![UserSettingEntry {
                prefix: 42,
                value: "volume=70".to_string(),
            }],
        ).await
        .unwrap();
        repo.update_character_channel(300, 2).await.unwrap();
        repo.update_character_map_region_bit(300, 105, 4, true).await.unwrap();

        let mail = repo
            .create_mail(MailRecord {
                id: 0,
                recipient_character_id: 300,
                sender_name: "AdminTamer".to_string(),
                mail_type: MAIL_TYPE_PLAYER,
                is_read: false,
                has_withdrawn: false,
                title: "Supply".to_string(),
                message: "Attached bits and item".to_string(),
                bits: 2_500,
                items: vec![ItemRecord::new(5101, 3)],
                created_at_unix: 100,
                expires_at_unix: 9_999_999_999_u64.min(u32::MAX as u64) as u32,
            }).await
            .unwrap();
        assert_ne!(mail.id, 0);

        repo.save_guild(&GuildSnapshot {
            id: 55,
            name: "Vanguard".to_string(),
            notice: "Welcome".to_string(),
            members: vec![GuildMemberSnapshot {
                character_id: 300,
                authority: 1,
                character_name: "SmokeTamer".to_string(),
                ..GuildMemberSnapshot::default()
            }],
            ..GuildSnapshot::default()
        }).await
        .unwrap();

        mail.id
    };

    // Reopen from disk to prove persistence across restarts.
    let reopened = JsonRepository::open_or_create(path.clone()).expect("reopen json");
    let reloaded_smoke = reopened.character_by_id(300).await.unwrap().unwrap();
    assert_eq!(reloaded_smoke.channel, 2);
    assert_eq!(reloaded_smoke.user_settings.len(), 1);
    assert_eq!(reloaded_smoke.user_settings[0].prefix, 42);
    assert_eq!(reloaded_smoke.user_settings[0].value, "volume=70");
    assert_eq!(reloaded_smoke.map_region[105], 1 << 4);
    assert_eq!(
        reloaded_smoke.guild.as_ref().map(|g| g.name.as_str()),
        Some("Vanguard")
    );
    assert_eq!(reopened.load_guilds().await.unwrap().len(), 1);

    let mails = reopened.list_mails_by_character(300).await.unwrap();
    assert_eq!(mails.len(), 1);
    assert_eq!(mails[0].id, smoke);
    let pre_withdraw = reopened
        .withdraw_mail_attachments(300, smoke).await
        .unwrap()
        .expect("attachments");
    assert_eq!(pre_withdraw.bits, 2_500);
    assert_eq!(pre_withdraw.items.len(), 1);
    let (removed, failed) = reopened.delete_mails(300, &[smoke]).await.unwrap();
    assert_eq!(removed, vec![smoke]);
    assert!(failed.is_empty());

    reopened.delete_guild(55, &[300]).await.unwrap();
    let reopened2 = JsonRepository::open_or_create(path).expect("reopen after delete");
    assert!(reopened2.load_guilds().await.unwrap().is_empty());
    assert!(reopened2.character_by_id(300).await.unwrap().unwrap().guild.is_none());
    assert!(reopened2.list_mails_by_character(300).await.unwrap().is_empty());
}

#[tokio::test]
async fn pg_repository_implements_c10_persistence_traits() {
    fn assert_traits<
        T: CharacterRepository + PortalRepository + MailRepository + GuildRepository,
    >() {
    }
    assert_traits::<PgRepository>();
}
