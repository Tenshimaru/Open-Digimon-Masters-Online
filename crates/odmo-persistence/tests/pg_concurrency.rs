#[allow(dead_code)]
mod support;

use std::sync::Arc;

use odmo_application::character::CharacterRepository;
use odmo_application::game::GuildRepository;
use odmo_persistence::pg::PgRepository;
use odmo_types::{
    InProgressQuest, InventorySnapshot, ItemRecord, PartnerSlotSnapshot, QuestProgressSnapshot,
    SealListSnapshot, SealRecord,
};
use support::TestDb;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_n32_normalized_reads_and_writes_have_zero_deadlocks() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let pool = db.pool().clone();
    let repo = Arc::new(PgRepository::new(pool.clone()));

    const WORKERS: usize = 32;
    let mut character_ids = Vec::with_capacity(WORKERS);

    for idx in 0..WORKERS {
        let username = format!("conc_user_{idx}");
        let email = format!("conc_{idx}@odmo.local");
        let account_id: i64 = sqlx::query_scalar(
            "INSERT INTO accounts (username, password_hash, email) VALUES ($1, 'hash', $2) RETURNING id",
        )
        .bind(&username)
        .bind(&email)
        .fetch_one(&pool)
        .await?;

        let tamer_name = format!("ConcTamer{idx}");
        let created = repo
            .create_character(
                account_id as u64,
                0,
                tamer_name,
                80001,
                format!("ConcPartner{idx}"),
                31001,
            )
            .await?;
        character_ids.push(created.id);
    }

    let mut handles = Vec::with_capacity(WORKERS);
    for (idx, char_id) in character_ids.iter().copied().enumerate() {
        let repo = Arc::clone(&repo);
        handles.push(tokio::spawn(async move {
            // Concurrent normalized writes (inventory, seals, quests, partner roster).
            let mut inv = InventorySnapshot {
                size: 35,
                bits: 1000 + idx as i64,
                items: vec![ItemRecord::default(); 35],
            };
            inv.items[0] = ItemRecord {
                item_id: 5101 + idx as i32,
                amount: 3,
                record: vec![0u8; 69],
            };
            repo.update_inventory(char_id, inv).await?;

            repo.update_seal_list(
                char_id,
                SealListSnapshot {
                    seal_leader_id: 1,
                    seals: vec![SealRecord {
                        seal_id: 1000 + idx as i32,
                        sequential_id: 1,
                        amount: 50,
                        favorite: true,
                    }],
                },
            )
            .await?;

            repo.update_quest_progress(
                char_id,
                QuestProgressSnapshot {
                    in_progress: vec![InProgressQuest {
                        quest_id: (10 + idx) as i16,
                        goals: [1, 2, 0, 0, 0],
                    }],
                    completed_data: vec![0; 288],
                    daily_quest_data: vec![0; 288],
                    daily_reset_day: 0,
                },
            )
            .await?;

            repo.update_partner_roster(
                char_id,
                1,
                vec![PartnerSlotSnapshot {
                    slot: 1,
                    digimon_type: 31001,
                    model: 31001,
                    name: format!("ConcPartner{idx}"),
                    level: 15,
                    hp: 1500,
                    ds: 1200,
                    current_hp: 1500,
                    current_ds: 1200,
                    ..PartnerSlotSnapshot::default()
                }],
            )
            .await?;

            // Concurrent normalized reads via hydrate_character_normalized + load_guilds.
            let loaded = repo
                .character_by_id(char_id)
                .await?
                .ok_or_else(|| anyhow::anyhow!("character {char_id} missing"))?;
            anyhow::ensure!(loaded.inventory.items[0].item_id == 5101 + idx as i32);
            anyhow::ensure!(loaded.seal_list.seals.len() == 1);
            anyhow::ensure!(loaded.quest_progress.in_progress.len() == 1);
            anyhow::ensure!(loaded.partner_slots.len() == 1);

            let _guilds = repo.load_guilds().await?;
            Ok::<(), anyhow::Error>(())
        }));
    }

    for handle in handles {
        handle.await??;
    }

    let telemetry = repo.telemetry_snapshot();
    assert!(
        telemetry.hydrate_calls >= WORKERS as u64,
        "expected >= {WORKERS} hydrate_calls, got {}",
        telemetry.hydrate_calls
    );
    assert!(
        telemetry.hydrate_avg_us < 500_000,
        "unexpectedly high average hydrate latency: {} us",
        telemetry.hydrate_avg_us
    );

    Ok(())
}
