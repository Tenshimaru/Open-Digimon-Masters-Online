#[allow(dead_code)]
mod support;

use odmo_application::character::CharacterRepository;
use odmo_application::game::GuildRepository;
use odmo_persistence::pg::PgRepository;
use odmo_types::{
    GuildAuthoritySnapshot, GuildHistoricEntry, GuildMemberSnapshot, GuildSnapshot,
    InProgressQuest, InventorySnapshot, ItemRecord, PartnerSlotSnapshot, QuestProgressSnapshot,
    SealListSnapshot, SealRecord,
};
use support::TestDb;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn normalized_tables_hydrate_character_and_guild_when_legacy_jsonb_is_cleared()
-> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let pool = db.pool().clone();
    let repo = PgRepository::new(pool.clone());

    let account_id: i64 = sqlx::query_scalar(
        "INSERT INTO accounts (username, password_hash, email) \
         VALUES ('parity_user', 'hash', 'parity@odmo.local') RETURNING id",
    )
    .fetch_one(&pool)
    .await?;

    let created = repo
        .create_character(
            account_id as u64,
            0,
            "ParityTamer".to_string(),
            80001,
            "ParityAgumon".to_string(),
            31001,
        )
        .await?;
    let char_id = created.id;

    // 1. Write all hot aggregates via normalized dual-write paths.
    let mut inv = InventorySnapshot {
        size: 35,
        bits: 42_000,
        items: vec![ItemRecord::default(); 35],
    };
    inv.items[2] = ItemRecord {
        item_id: 5101,
        amount: 7,
        record: vec![0xABu8; 69],
    };
    repo.update_inventory(char_id, inv).await?;

    let mut wh = InventorySnapshot {
        size: 28,
        bits: 0,
        items: vec![ItemRecord::default(); 28],
    };
    wh.items[1] = ItemRecord {
        item_id: 5202,
        amount: 4,
        record: vec![0xCDu8; 69],
    };
    repo.update_warehouse(char_id, wh).await?;

    let mut awh = InventorySnapshot {
        size: 14,
        bits: 9_999,
        items: vec![ItemRecord::default(); 14],
    };
    awh.items[0] = ItemRecord {
        item_id: 5303,
        amount: 2,
        record: vec![0xEFu8; 69],
    };
    repo.update_account_warehouse(char_id, awh).await?;

    repo.update_seal_list(
        char_id,
        SealListSnapshot {
            seal_leader_id: 3,
            seals: vec![SealRecord {
                seal_id: 1003,
                sequential_id: 3,
                amount: 250,
                favorite: true,
            }],
        },
    )
    .await?;

    let mut completed = vec![0i32; 288];
    completed[0] = 0x0000_0005;
    repo.update_quest_progress(
        char_id,
        QuestProgressSnapshot {
            in_progress: vec![InProgressQuest {
                quest_id: 42,
                goals: [1, 2, 3, 4, 5],
            }],
            completed_data: completed.clone(),
            daily_quest_data: vec![0; 288],
            daily_reset_day: 0,
        },
    )
    .await?;

    repo.update_character_map_region_bit(char_id, 105, 0, true)
        .await?;

    repo.update_partner_roster(
        char_id,
        1,
        vec![PartnerSlotSnapshot {
            slot: 1,
            digimon_type: 31001,
            model: 31001,
            name: "ParityGreymon".to_string(),
            level: 25,
            hp: 2500,
            ds: 1800,
            current_hp: 2400,
            current_ds: 1700,
            ..PartnerSlotSnapshot::default()
        }],
    )
    .await?;

    let guild = GuildSnapshot {
        id: 77,
        name: "ParityGuild".to_string(),
        level: 4,
        current_experience: 1234,
        extra_slots: 10,
        rank_position: 2,
        authorities: vec![GuildAuthoritySnapshot {
            class: 1,
            title: "Master".to_string(),
            duty: "Lead".to_string(),
        }],
        members: vec![GuildMemberSnapshot {
            character_id: char_id,
            character_name: "ParityTamer".to_string(),
            character_model: 80001,
            character_level: 1,
            authority: 1,
            contribution: 500,
            state: odmo_types::CharacterConnectionState::Ready,
            map_id: 105,
            channel: 0,
        }],
        historic: vec![GuildHistoricEntry {
            historic_type: 1,
            date_utc_seconds: 1_700_000_000,
            master_class: 1,
            master_name: "ParityTamer".to_string(),
            member_class: 1,
            member_name: "ParityTamer".to_string(),
        }],
        ..GuildSnapshot::default()
    };
    repo.save_guild(&guild).await?;

    // 2. Wipe legacy JSONB columns to prove normalized tables alone drive hydration.
    sqlx::query(
        "UPDATE characters SET \
             inventory = '{}'::jsonb, \
             warehouse = '{}'::jsonb, \
             account_warehouse = NULL, \
             seal_list = '{}'::jsonb, \
             quest_progress = '{}'::jsonb, \
             map_regions = '[]'::jsonb, \
             partner_slots = '[]'::jsonb \
         WHERE id = $1",
    )
    .bind(char_id as i64)
    .execute(&pool)
    .await?;

    sqlx::query("UPDATE guilds SET snapshot = '{}'::jsonb WHERE id = 77")
        .execute(&pool)
        .await?;

    // 3. Re-read through PgRepository and assert 100% normalized parity.
    let loaded = repo
        .character_by_id(char_id)
        .await?
        .expect("character must exist");
    assert_eq!(loaded.inventory.size, 35);
    assert_eq!(loaded.inventory.items[2].item_id, 5101);
    assert_eq!(loaded.inventory.items[2].amount, 7);
    assert_eq!(loaded.warehouse.size, 28);
    assert_eq!(loaded.warehouse.items[1].item_id, 5202);
    let loaded_awh = loaded.account_warehouse.expect("account_warehouse must hydrate");
    assert_eq!(loaded_awh.size, 14);
    assert_eq!(loaded_awh.bits, 9_999);
    assert_eq!(loaded_awh.items[0].item_id, 5303);
    assert_eq!(loaded.seal_list.seal_leader_id, 3);
    assert_eq!(loaded.seal_list.seals.len(), 1);
    assert_eq!(loaded.seal_list.seals[0].seal_id, 1003);
    assert_eq!(loaded.quest_progress.in_progress.len(), 1);
    assert_eq!(loaded.quest_progress.in_progress[0].quest_id, 42);
    assert_eq!(loaded.quest_progress.in_progress[0].goals, [1, 2, 3, 4, 5]);
    assert_eq!(loaded.quest_progress.completed_data[0], 0x0000_0005);
    assert_eq!(loaded.map_region[105] & 1, 1);
    assert_eq!(loaded.partner_slots.len(), 1);
    assert_eq!(loaded.partner_slots[0].name, "ParityGreymon");
    assert_eq!(loaded.partner_level, 25);

    let guilds = repo.load_guilds().await?;
    let loaded_guild = guilds.into_iter().find(|g| g.id == 77).expect("guild 77 must hydrate");
    assert_eq!(loaded_guild.level, 4);
    assert_eq!(loaded_guild.current_experience, 1234);
    assert_eq!(loaded_guild.extra_slots, 10);
    assert_eq!(loaded_guild.members.len(), 1);
    assert_eq!(loaded_guild.authorities.len(), 1);
    assert_eq!(loaded_guild.historic.len(), 1);

    Ok(())
}
