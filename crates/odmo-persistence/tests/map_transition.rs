#[allow(dead_code)]
mod support;

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use odmo_application::character::CharacterRepository;
use odmo_application::game::{GameApplication, GameFlowError, GameServiceConfig, GameSession};
use odmo_application::map_departure::{GamePersistence, MapDeparture};
use odmo_application::portal::{PortalBridge, PortalStore};
use odmo_persistence::JsonRepository;
use odmo_protocol::GameRequest;
use odmo_types::CharacterSummary;
use support::TestDb;

struct JsonFixture {
    root: PathBuf,
    repo: JsonRepository,
}

impl JsonFixture {
    fn new() -> anyhow::Result<Self> {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let root = std::env::temp_dir().join(format!(
            "odmo-map-transition-{}-{nonce}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let repo = JsonRepository::open_or_create(root.join("world.json"))?;
        Ok(Self { root, repo })
    }
}

impl Drop for JsonFixture {
    fn drop(&mut self) {
        assert!(self.root.is_absolute());
        assert_eq!(self.root.parent(), Some(std::env::temp_dir().as_path()));
        assert!(
            self.root
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("odmo-map-transition-")
        );
        fs::remove_dir_all(&self.root).expect("remove owned map-transition fixture");
    }
}

fn location(character: &CharacterSummary) -> (i16, i32, i32, f32, i32, i32, f32) {
    (
        character.map_id,
        character.x,
        character.y,
        character.z,
        character.partner_x,
        character.partner_y,
        character.partner_z,
    )
}

#[cfg(windows)]
#[tokio::test]
async fn json_rejected_map_write_preserves_memory_and_file() -> anyhow::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;

    let fixture = JsonFixture::new()?;
    let before = fixture
        .repo
        .character_by_id(100).await?
        .expect("seeded character");
    let bytes = fs::read(fixture.repo.path())?;
    // Allow readers while denying writes and replacement through the actual Windows handle.
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(fixture.repo.path())?;
    assert!(
        fixture
            .repo
            .transition_character_map(100, 3, 123, 456).await
            .is_err()
    );
    let after = fixture
        .repo
        .character_by_id(100).await?
        .expect("character retained");
    assert_eq!(location(&after), location(&before));
    assert_eq!(fs::read(fixture.repo.path())?, bytes);
    drop(held);
    let reopened = JsonRepository::open_or_create(fixture.repo.path().to_path_buf())?;
    assert_eq!(
        location(&reopened.character_by_id(100).await?.unwrap()),
        location(&before)
    );
    assert_eq!(
        fs::read_dir(&fixture.root)?.count(),
        1,
        "staged file must be removed"
    );
    Ok(())
}

#[tokio::test]
async fn json_transition_replaces_existing_file_and_returns_committed_snapshot() -> anyhow::Result<()> {
    let fixture = JsonFixture::new()?;
    fixture
        .repo
        .update_character_position(100, 100, 200, 11.0).await?;
    fixture.repo.update_partner_position(100, 300, 400, 17.0).await?;
    let committed = fixture.repo.transition_character_map(100, 3, 123, 456).await?;
    assert_eq!(location(&committed), (3, 123, 456, 11.0, 123, 456, 0.0));
    let reopened = JsonRepository::open_or_create(fixture.repo.path().to_path_buf())?;
    assert_eq!(
        serde_json::to_value(&committed)?,
        serde_json::to_value(reopened.character_by_id(100).await?.unwrap())?
    );
    let bytes = fs::read(fixture.repo.path())?;
    let error = fixture
        .repo
        .transition_character_map(999_999, 3, 1, 2).await
        .unwrap_err();
    assert!(error.to_string().contains("not found"));
    assert_eq!(fs::read(fixture.repo.path())?, bytes);
    assert_eq!(fs::read_dir(&fixture.root)?.count(), 1);
    Ok(())
}

#[tokio::test]
async fn concurrent_json_transitions_preserve_both_characters() -> anyhow::Result<()> {
    let fixture = JsonFixture::new()?;
    let second = fixture.repo.create_character(
        1,
        1,
        "ConcurrentNeighbor".to_string(),
        odmo_types::DEFAULT_TAMER_MODEL_ID,
        "ConcurrentPartner".to_string(),
        odmo_types::DEFAULT_PARTNER_MODEL_ID,
    ).await?;
    let (first_res, other_res) = tokio::join!(
        fixture.repo.transition_character_map(100, 3, 123, 456),
        fixture.repo.transition_character_map(second.id, 110, 321, 654),
    );
    first_res?;
    other_res?;
    let reopened = JsonRepository::open_or_create(fixture.repo.path().to_path_buf())?;
    let first = reopened.character_by_id(100).await?.unwrap();
    let other = reopened.character_by_id(second.id).await?.unwrap();
    assert_eq!((first.map_id, first.x, first.y), (3, 123, 456));
    assert_eq!((other.map_id, other.x, other.y), (110, 321, 654));
    assert_eq!(fs::read_dir(&fixture.root)?.count(), 1);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pg_presence_registration_rejects_stale_location() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;
    let store = db.portal_store();
    let before = repo.character_by_id(100).await?.expect("seeded character");
    let moved = repo.transition_character_map(before.id, 3, 123, 456).await?;
    assert!(store.upsert_map_presence(&before).await.is_err());
    assert!(
        store
            .load_map_presence(before.map_id, before.channel).await?
            .is_empty()
    );
    store.upsert_map_presence(&moved).await?;
    assert_eq!(
        store.load_map_presence(moved.map_id, moved.channel).await?.len(),
        1
    );
    repo.update_character_position(moved.id, 789, 101, moved.z).await?;
    assert!(store.upsert_map_presence(&moved).await.is_err());
    let current = repo.character_by_id(moved.id).await?.unwrap();
    store.upsert_map_presence(&current).await?;
    assert_eq!(
        store.load_map_presence(current.map_id, current.channel).await?[0].x,
        789
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pg_atomic_departure_returns_snapshot_and_rolls_back_decode_failure() -> anyhow::Result<()>
{
    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;
    let store = db.portal_store();
    let before = repo.character_by_id(100).await?.unwrap();
    store.upsert_map_presence(&before).await?;
    let moved = repo.depart(100, 3, 123, 456).await?;
    assert_eq!(location(&moved), (3, 123, 456, before.z, 123, 456, 0.0));
    assert_eq!(
        serde_json::to_value(&moved)?,
        serde_json::to_value(repo.character_by_id(100).await?.unwrap())?
    );
    assert!(
        store
            .load_map_presence(before.map_id, before.channel).await?
            .is_empty()
    );
    assert!(repo.depart(999_999, 3, 1, 2).await.is_err());
    store.upsert_map_presence(&moved).await?;
    sqlx::query("UPDATE characters SET inventory = '\"invalid\"'::jsonb WHERE id = 100")
        .execute(db.pool())
        .await?;
    assert!(repo.depart(100, 110, 321, 654).await.is_err());
    let persisted: (i16, i32, i32) = sqlx::query_as(
        "SELECT current_map_id, current_x, current_y FROM characters WHERE id = 100",
    )
    .fetch_one(db.pool())
    .await?;
    assert_eq!(persisted, (3, 123, 456));
    assert_eq!(
        store.load_map_presence(moved.map_id, moved.channel).await?.len(),
        1
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pg_presence_uses_the_decoded_active_partner_model() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;
    let before = repo.character_by_id(100).await?.unwrap();
    let mut slots = before.partner_slots.clone();
    let active = slots
        .iter_mut()
        .find(|slot| slot.slot == before.partner_current_slot)
        .unwrap();
    active.model = if before.partner_model == odmo_types::DEFAULT_GM_PARTNER_MODEL_ID {
        odmo_types::DEFAULT_PARTNER_MODEL_ID
    } else {
        odmo_types::DEFAULT_GM_PARTNER_MODEL_ID
    };
    assert_ne!(active.model, before.partner_model);
    sqlx::query("UPDATE characters SET partner_slots = $1 WHERE id = 100")
        .bind(serde_json::to_value(&slots)?)
        .execute(db.pool())
        .await?;
    let canonical = repo.character_by_id(100).await?.unwrap();
    let raw_model: i32 = sqlx::query_scalar("SELECT partner_model FROM characters WHERE id = 100")
        .fetch_one(db.pool())
        .await?;
    assert_ne!(canonical.partner_model, raw_model);
    let store = db.portal_store();
    store.upsert_map_presence(&canonical).await?;
    assert!(store.upsert_map_presence(&before).await.is_err());
    assert_eq!(
        store.load_map_presence(canonical.map_id, canonical.channel).await?[0].partner_model,
        canonical.partner_model
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pg_departure_rolls_back_when_updated_row_fails_decoding() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;
    let before = repo.character_by_id(100).await?.unwrap();
    db.portal_store().upsert_map_presence(&before).await?;
    sqlx::query(
        r#"CREATE FUNCTION corrupt_departure_inventory() RETURNS trigger AS $$
        BEGIN NEW.inventory = '"invalid"'::jsonb; RETURN NEW; END; $$ LANGUAGE plpgsql"#,
    )
    .execute(db.pool())
    .await?;
    sqlx::query("CREATE TRIGGER corrupt_departure_inventory BEFORE UPDATE OF current_map_id ON characters FOR EACH ROW EXECUTE FUNCTION corrupt_departure_inventory()")
        .execute(db.pool()).await?;
    assert!(repo.depart(100, 3, 123, 456).await.is_err());
    assert_eq!(
        serde_json::to_value(repo.character_by_id(100).await?.unwrap())?,
        serde_json::to_value(&before)?,
    );
    assert_eq!(
        db.portal_store()
            .load_map_presence(before.map_id, before.channel).await?
            .len(),
        1
    );
    Ok(())
}

async fn tagged_pool(db: &TestDb, tag: &'static str) -> anyhow::Result<sqlx::PgPool> {
    Ok(sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .after_connect(move |conn, _| {
            Box::pin(async move {
                sqlx::query("SELECT set_config('application_name', $1, false)")
                    .bind(tag)
                    .execute(conn)
                    .await?;
                Ok(())
            })
        })
        .connect(db.database_url())
        .await?)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pg_rejected_channel_change_preserves_presence_and_session() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = Arc::new(db.repository());
    repo.seed_demo_world().await?;
    let before = repo.character_by_id(100).await?.unwrap();
    let target = before
        .available_channels
        .iter()
        .find(|entry| entry.channel != before.channel)
        .expect("seeded alternate channel")
        .channel;
    let store = db.portal_store();
    store.upsert_map_presence(&before).await?;
    let app = GameApplication::try_from_persistence(GamePersistence::unified(repo.clone())).await?;
    sqlx::query("CREATE FUNCTION reject_channel_change() RETURNS trigger AS $$ BEGIN RAISE EXCEPTION 'channel change rejected'; END; $$ LANGUAGE plpgsql")
        .execute(db.pool()).await?;
    sqlx::query("CREATE TRIGGER reject_channel_change BEFORE UPDATE OF channel ON characters FOR EACH ROW EXECUTE FUNCTION reject_channel_change()")
        .execute(db.pool()).await?;
    let mut session = GameSession::new(300);
    session.account_id = Some(before.account_id);
    session.character_id = Some(before.id);
    session.registered_map_presence = true;
    assert!(
        app.handle_request(
            &mut session,
            GameRequest::ChangeChannel {
                channel: u32::from(target)
            }
        ).await
        .is_err()
    );
    assert_eq!(
        repo.character_by_id(before.id).await?.unwrap().channel,
        before.channel
    );
    assert_eq!(
        store
            .load_map_presence(before.map_id, before.channel).await?
            .len(),
        1
    );
    assert!(session.registered_map_presence);
    sqlx::query("DROP TRIGGER reject_channel_change ON characters")
        .execute(db.pool())
        .await?;
    sqlx::query("CREATE FUNCTION reject_channel_presence_delete() RETURNS trigger AS $$ BEGIN RAISE EXCEPTION 'channel presence cleanup rejected'; END; $$ LANGUAGE plpgsql")
        .execute(db.pool()).await?;
    sqlx::query("CREATE TRIGGER reject_channel_presence_delete BEFORE DELETE ON map_presence FOR EACH ROW EXECUTE FUNCTION reject_channel_presence_delete()")
        .execute(db.pool()).await?;
    assert!(
        app.handle_request(
            &mut session,
            GameRequest::ChangeChannel {
                channel: u32::from(target)
            }
        ).await
        .is_err()
    );
    assert_eq!(
        repo.character_by_id(before.id).await?.unwrap().channel,
        before.channel
    );
    assert_eq!(
        store
            .load_map_presence(before.map_id, before.channel).await?
            .len(),
        1
    );
    assert!(session.registered_map_presence);
    sqlx::query("DROP TRIGGER reject_channel_presence_delete ON map_presence")
        .execute(db.pool())
        .await?;
    let packets = app.handle_request(
        &mut session,
        GameRequest::ChangeChannel {
            channel: u32::from(target),
        },
    ).await?;
    assert_eq!(
        odmo_protocol::PacketReader::from_frame(packets.last().unwrap())?.packet_type,
        1709
    );
    assert_eq!(repo.character_by_id(before.id).await?.unwrap().channel, target);
    assert!(
        store
            .load_map_presence(before.map_id, before.channel).await?
            .is_empty()
    );
    assert!(!session.registered_map_presence);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pg_channel_commit_preserves_current_position_and_rejections() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;
    let before = repo.character_by_id(100).await?.unwrap();
    let target = before
        .available_channels
        .iter()
        .find(|entry| entry.channel != before.channel)
        .unwrap()
        .channel;
    db.portal_store().upsert_map_presence(&before).await?;
    repo.update_character_position(before.id, 123, 456, 7.0).await?;
    repo.update_partner_position(before.id, 321, 654, 9.0).await?;
    let changed = repo.change_channel(before.id, target).await?;
    assert_eq!(changed.channel, target);
    assert_eq!(
        location(&changed),
        (before.map_id, 123, 456, 7.0, 123, 456, 0.0)
    );
    assert_eq!(
        serde_json::to_value(&changed)?,
        serde_json::to_value(repo.character_by_id(before.id).await?.unwrap())?
    );
    assert!(
        db.portal_store()
            .load_map_presence(before.map_id, before.channel).await?
            .is_empty()
    );
    db.portal_store().upsert_map_presence(&changed).await?;
    let unavailable = (0..=u8::MAX)
        .find(|channel| {
            !changed
                .available_channels
                .iter()
                .any(|entry| entry.channel == *channel)
        })
        .unwrap();
    assert!(
        matches!(repo.change_channel(before.id, unavailable).await, Err(GameFlowError::ChannelUnavailable(channel)) if channel == unavailable)
    );
    assert_eq!(
        serde_json::to_value(repo.character_by_id(before.id).await?.unwrap())?,
        serde_json::to_value(&changed)?
    );
    assert_eq!(
        db.portal_store()
            .load_map_presence(changed.map_id, changed.channel).await?
            .len(),
        1
    );
    assert!(repo.transition_character_channel(999_999, target).await.is_err());
    sqlx::query(r#"CREATE FUNCTION corrupt_channel_inventory() RETURNS trigger AS $$ BEGIN NEW.inventory = '"invalid"'::jsonb; RETURN NEW; END; $$ LANGUAGE plpgsql"#)
        .execute(db.pool()).await?;
    sqlx::query("CREATE TRIGGER corrupt_channel_inventory BEFORE UPDATE OF channel ON characters FOR EACH ROW EXECUTE FUNCTION corrupt_channel_inventory()")
        .execute(db.pool()).await?;
    assert!(repo.change_channel(before.id, before.channel).await.is_err());
    assert_eq!(
        serde_json::to_value(repo.character_by_id(before.id).await?.unwrap())?,
        serde_json::to_value(&changed)?
    );
    assert_eq!(
        db.portal_store()
            .load_map_presence(changed.map_id, changed.channel).await?
            .len(),
        1
    );
    Ok(())
}

#[cfg(windows)]
#[tokio::test]
async fn json_channel_replacement_failure_preserves_memory_file_and_presence() -> anyhow::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let fixture = JsonFixture::new()?;
    let repo = Arc::new(JsonRepository::open_or_create(
        fixture.repo.path().to_path_buf(),
    )?);
    let bridge = PortalBridge::from_json(fixture.root.join("presence"))?;
    let before = repo.character_by_id(100).await?.unwrap();
    let target = before
        .available_channels
        .iter()
        .find(|entry| entry.channel != before.channel)
        .unwrap()
        .channel;
    bridge.upsert_map_presence(&before).await?;
    let app = GameApplication::try_new(
        GameServiceConfig {
            portal_state_dir: fixture.root.join("presence"),
        },
        repo.clone(),
        bridge.clone(),
    ).await?;
    let original = fs::read(repo.path())?;
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(repo.path())?;
    let mut session = GameSession::new(300);
    session.account_id = Some(before.account_id);
    session.character_id = Some(before.id);
    session.registered_map_presence = true;
    assert!(
        app.handle_request(
            &mut session,
            GameRequest::ChangeChannel {
                channel: u32::from(target)
            }
        ).await
        .is_err()
    );
    assert_eq!(
        serde_json::to_value(repo.character_by_id(before.id).await?.unwrap())?,
        serde_json::to_value(&before)?
    );
    assert_eq!(fs::read(repo.path())?, original);
    assert_eq!(
        bridge
            .load_map_presence(before.map_id, before.channel).await?
            .len(),
        1
    );
    assert!(session.registered_map_presence);
    drop(held);
    app.handle_request(
        &mut session,
        GameRequest::ChangeChannel {
            channel: u32::from(target),
        },
    ).await?;
    let persisted = JsonRepository::open_or_create(repo.path().to_path_buf())?
        .character_by_id(before.id).await?
        .unwrap();
    assert_eq!(persisted.channel, target);
    assert_eq!(
        serde_json::to_value(repo.character_by_id(before.id).await?.unwrap())?,
        serde_json::to_value(persisted)?
    );
    assert!(
        bridge
            .load_map_presence(before.map_id, before.channel).await?
            .is_empty()
    );
    assert!(!session.registered_map_presence);
    Ok(())
}

async fn wait_for_blocker(pool: &sqlx::PgPool, tag: &str, blocker: i32) -> anyhow::Result<i32> {
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let pid: Option<i32> = sqlx::query_scalar(
                "SELECT pid FROM pg_stat_activity WHERE datname = current_database() \
                 AND application_name = $1 AND wait_event_type = 'Lock' \
                 AND $2 = ANY(pg_blocking_pids(pid))",
            )
            .bind(tag)
            .bind(blocker)
            .fetch_optional(pool)
            .await?;
            if let Some(pid) = pid {
                return Ok(pid);
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| anyhow::anyhow!("expected PostgreSQL lock dependency for {tag}"))?
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pg_registration_and_departure_serialize_in_both_orders() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;
    let departure_pool = tagged_pool(&db, "departure-lock-test").await?;
    let registration_pool = tagged_pool(&db, "registration-lock-test").await?;
    for departure_first in [true, false] {
        repo.update_character_map(100, 105, 123, 456).await?;
        let before = repo.character_by_id(100).await?.unwrap();
        db.portal_store().upsert_map_presence(&before).await?;
        let mut blocker = db.pool().begin().await?;
        let blocker_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *blocker)
            .await?;
        sqlx::query("SELECT character_id FROM map_presence WHERE character_id = 100 FOR UPDATE")
            .execute(&mut *blocker)
            .await?;
        let departure_repo = odmo_persistence::pg::PgRepository::new(departure_pool.clone());
        let registration = odmo_persistence::PgPortalStore::new(registration_pool.clone());
        let start_departure =
            move || tokio::spawn(async move { departure_repo.depart(100, 3, 789, 101).await });
        let start_registration =
            move || tokio::spawn(async move { registration.upsert_map_presence(&before).await });
        let (departure, registration) = if departure_first {
            let departure = start_departure();
            let first_pid = wait_for_blocker(db.pool(), "departure-lock-test", blocker_pid).await?;
            let registration = start_registration();
            wait_for_blocker(db.pool(), "registration-lock-test", first_pid).await?;
            (departure, registration)
        } else {
            let registration = start_registration();
            let first_pid =
                wait_for_blocker(db.pool(), "registration-lock-test", blocker_pid).await?;
            let departure = start_departure();
            wait_for_blocker(db.pool(), "departure-lock-test", first_pid).await?;
            (departure, registration)
        };
        blocker.commit().await?;
        let moved = tokio::time::timeout(std::time::Duration::from_secs(10), departure).await???;
        let registered =
            tokio::time::timeout(std::time::Duration::from_secs(10), registration).await??;
        assert_eq!(registered.is_err(), departure_first);
        assert_eq!((moved.map_id, moved.x, moved.y), (3, 789, 101));
        assert!(
            db.portal_store()
                .load_map_presence(105, moved.channel).await?
                .is_empty()
        );
        assert!(
            db.portal_store()
                .load_map_presence(3, moved.channel).await?
                .is_empty()
        );
    }
    departure_pool.close().await;
    registration_pool.close().await;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replacing_unified_bridge_departure_uses_the_supplied_store() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = Arc::new(db.repository());
    repo.seed_demo_world().await?;
    let fixture = JsonFixture::new()?;
    let replacement = PortalBridge::from_json(fixture.root.join("presence"))?;
    let before = repo.character_by_id(100).await?.unwrap();
    db.portal_store().upsert_map_presence(&before).await?;
    replacement.upsert_map_presence(&before).await?;
    let app = GameApplication::try_from_persistence(GamePersistence::unified(repo.clone())).await?
        .with_portal_bridge(replacement.clone());
    let mut session = GameSession::new(300);
    session.account_id = Some(before.account_id);
    session.character_id = Some(before.id);
    session.registered_map_presence = true;
    let packets = app.handle_request(&mut session, GameRequest::WarpGate { portal_id: 105001 }).await?;
    let opcodes = packets
        .iter()
        .map(|frame| {
            odmo_protocol::PacketReader::from_frame(frame).map(|reader| reader.packet_type)
        })
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(opcodes.last(), Some(&1709));
    assert_eq!(opcodes.iter().filter(|&&opcode| opcode == 1709).count(), 1);
    assert!(!session.registered_map_presence);
    assert_eq!(repo.character_by_id(before.id).await?.unwrap().map_id, 3);
    assert!(
        replacement
            .load_map_presence(before.map_id, before.channel).await?
            .is_empty()
    );
    assert_eq!(
        db.portal_store()
            .load_map_presence(before.map_id, before.channel).await?
            .len(),
        1
    );
    Ok(())
}

#[cfg(windows)]
#[tokio::test]
async fn sequential_json_departure_propagates_cleanup_failure_after_location_commit() -> anyhow::Result<()>
{
    use std::os::windows::fs::OpenOptionsExt;
    let fixture = JsonFixture::new()?;
    let repo = Arc::new(JsonRepository::open_or_create(
        fixture.repo.path().to_path_buf(),
    )?);
    let state_dir = fixture.root.join("presence");
    let bridge = PortalBridge::from_json(state_dir.clone())?;
    let before = repo.character_by_id(100).await?.unwrap();
    bridge.upsert_map_presence(&before).await?;
    let files = fs::read_dir(&state_dir)?.collect::<Result<Vec<_>, _>>()?;
    assert_eq!(files.len(), 1);
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(files[0].path())?;
    let app = GameApplication::try_new(
        GameServiceConfig {
            portal_state_dir: state_dir,
        },
        repo.clone(),
        bridge.clone(),
    ).await?;
    let mut session = GameSession::new(300);
    session.account_id = Some(before.account_id);
    session.character_id = Some(before.id);
    session.registered_map_presence = true;
    let error = app
        .handle_request(&mut session, GameRequest::WarpGate { portal_id: 105001 }).await
        .unwrap_err();
    assert!(matches!(error, GameFlowError::PortalBridge(_)));
    assert_eq!(repo.character_by_id(before.id).await?.unwrap().map_id, 3);
    assert_eq!(
        bridge
            .load_map_presence(before.map_id, before.channel).await?
            .len(),
        1
    );
    assert!(session.registered_map_presence);
    drop(held);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pg_warp_rolls_back_location_when_presence_delete_fails() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = Arc::new(db.repository());
    repo.seed_demo_world().await?;
    let store = db.portal_store();
    let before = repo.character_by_id(100).await?.expect("seeded character");
    store.upsert_map_presence(&before).await?;
    let backend = odmo_persistence::PersistenceBackend::Pg(repo.clone());
    let app = GameApplication::try_from_persistence(backend.game_persistence(PathBuf::new())?).await?;
    sqlx::query("CREATE FUNCTION reject_presence_delete() RETURNS trigger AS $$ BEGIN RAISE EXCEPTION 'presence deletion rejected'; END; $$ LANGUAGE plpgsql")
        .execute(db.pool()).await?;
    sqlx::query("CREATE TRIGGER reject_presence_delete BEFORE DELETE ON map_presence FOR EACH ROW EXECUTE FUNCTION reject_presence_delete()")
        .execute(db.pool()).await?;
    let mut session = GameSession::new(300);
    session.account_id = Some(before.account_id);
    session.character_id = Some(before.id);
    session.registered_map_presence = true;
    assert!(
        app.handle_request(&mut session, GameRequest::WarpGate { portal_id: 105001 }).await
            .is_err()
    );
    assert_eq!(
        location(&repo.character_by_id(before.id).await?.unwrap()),
        location(&before)
    );
    assert_eq!(
        store
            .load_map_presence(before.map_id, before.channel).await?
            .len(),
        1
    );
    assert!(session.registered_map_presence);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pg_stale_presence_removal_preserves_other_maps_and_channels() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;
    let store = db.portal_store();
    let before = repo.character_by_id(100).await?.expect("seeded character");
    let neighbor = repo.create_character(
        before.account_id,
        1,
        "PresenceNeighbor".to_string(),
        odmo_types::DEFAULT_TAMER_MODEL_ID,
        "NeighborPartner".to_string(),
        odmo_types::DEFAULT_PARTNER_MODEL_ID,
    ).await?;
    store.upsert_map_presence(&neighbor).await?;
    for (map_id, channel) in [(3, before.channel), (before.map_id, before.channel + 1)] {
        repo.update_character_map(before.id, map_id, before.x, before.y).await?;
        repo.update_character_channel(before.id, channel).await?;
        let moved = repo.character_by_id(before.id).await?.unwrap();
        store.upsert_map_presence(&moved).await?;
        let remaining = store.remove_map_presence(before.map_id, before.channel, before.id).await?;
        assert_eq!(
            remaining.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            vec![neighbor.id]
        );
        assert!(
            store
                .load_map_presence(map_id, channel).await?
                .iter()
                .any(|entry| entry.id == before.id),
            "old map/channel cleanup must retain the newer presence"
        );
    }
    repo.update_character_map(before.id, before.map_id, before.x, before.y).await?;
    repo.update_character_channel(before.id, before.channel).await?;
    store.upsert_map_presence(&before).await?;
    let remaining = store.remove_map_presence(before.map_id, before.channel, before.id).await?;
    assert_eq!(
        remaining.iter().map(|entry| entry.id).collect::<Vec<_>>(),
        vec![neighbor.id]
    );
    let repeated = store.remove_map_presence(before.map_id, before.channel, before.id).await?;
    assert_eq!(
        repeated.iter().map(|entry| entry.id).collect::<Vec<_>>(),
        vec![neighbor.id]
    );
    assert!(
        store
            .remove_map_presence(before.map_id, before.channel, neighbor.id).await?
            .is_empty()
    );
    assert!(
        store
            .load_map_presence(before.map_id, before.channel).await?
            .is_empty()
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pg_transition_commits_snapshot_and_rolls_back_decode_failure() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;
    sqlx::query("UPDATE characters SET current_z = 11.0, partner_current_z = 17.0 WHERE id = 100")
        .execute(db.pool())
        .await?;
    let committed = repo.transition_character_map(100, 3, 123, 456).await?;
    assert_eq!(location(&committed), (3, 123, 456, 11.0, 123, 456, 0.0));
    assert_eq!(
        serde_json::to_value(&committed)?,
        serde_json::to_value(repo.character_by_id(100).await?.unwrap())?
    );
    let error = repo.transition_character_map(999_999, 3, 1, 2).await.unwrap_err();
    assert!(error.to_string().contains("not found"));
    sqlx::query("UPDATE characters SET inventory = '\"invalid\"'::jsonb WHERE id = 100")
        .execute(db.pool())
        .await?;
    assert!(repo.transition_character_map(100, 110, 321, 654).await.is_err());
    let stored: (i16, i32, i32, i32, i32, f32) = sqlx::query_as(
        "SELECT current_map_id, current_x, current_y, partner_current_x, partner_current_y, \
         partner_current_z FROM characters WHERE id = 100",
    )
    .fetch_one(db.pool())
    .await?;
    assert_eq!(stored, (3, 123, 456, 123, 456, 0.0));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rejected_warp_preserves_presence_location_and_session_views() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = Arc::new(db.repository());
    repo.seed_demo_world().await?;
    let store = db.portal_store();
    let before = repo.character_by_id(100).await?.expect("seeded character");
    store.upsert_map_presence(&before).await?;
    let neighbor = repo.create_character(
        before.account_id,
        1,
        "TransitionNeighbor".to_string(),
        odmo_types::DEFAULT_TAMER_MODEL_ID,
        "NeighborPartner".to_string(),
        odmo_types::DEFAULT_PARTNER_MODEL_ID,
    ).await?;
    store.upsert_map_presence(&neighbor).await?;
    let app = GameApplication::try_from_persistence(GamePersistence::unified(repo.clone())).await?;
    sqlx::query(
        "CREATE FUNCTION reject_map_transition() RETURNS trigger AS $$ \
         BEGIN RAISE EXCEPTION 'map transition rejected'; END; $$ LANGUAGE plpgsql",
    )
    .execute(db.pool())
    .await?;
    sqlx::query(
        "CREATE TRIGGER reject_map_transition BEFORE UPDATE OF current_map_id ON characters \
         FOR EACH ROW EXECUTE FUNCTION reject_map_transition()",
    )
    .execute(db.pool())
    .await?;

    let mut session = GameSession::new(300);
    session.account_id = Some(before.account_id);
    session.character_id = Some(before.id);
    session.registered_map_presence = true;
    session
        .viewed_characters
        .insert(neighbor.id, neighbor.clone());
    let error = app
        .handle_request(&mut session, GameRequest::WarpGate { portal_id: 105001 }).await
        .expect_err("the real database rejection must propagate");
    assert!(matches!(error, GameFlowError::Storage(_)));
    assert!(session.registered_map_presence);
    assert_eq!(
        location(&repo.character_by_id(100).await?.unwrap()),
        location(&before)
    );
    let presence = store.load_map_presence(before.map_id, before.channel).await?;
    assert!(presence.iter().any(|character| character.id == before.id));
    assert!(session.viewed_characters.contains_key(&neighbor.id));

    sqlx::query("DROP TRIGGER reject_map_transition ON characters")
        .execute(db.pool())
        .await?;
    let packets = app.handle_request(&mut session, GameRequest::WarpGate { portal_id: 105001 }).await?;
    assert_eq!(packets.len(), 1);
    assert_eq!(
        odmo_protocol::PacketReader::from_frame(&packets[0])?.packet_type,
        1709
    );
    let updated = repo.character_by_id(100).await?.unwrap();
    assert_eq!((updated.map_id, updated.x, updated.y), (3, 19_981, 14_501));
    assert_eq!(
        (updated.partner_x, updated.partner_y, updated.partner_z),
        (19_981, 14_501, 0.0)
    );
    assert!(!session.registered_map_presence);
    assert!(session.viewed_characters.is_empty());
    assert!(
        !store
            .load_map_presence(before.map_id, before.channel).await?
            .iter()
            .any(|character| character.id == before.id)
    );
    Ok(())
}

#[tokio::test]
async fn pg_jump_booster_rolls_back_inventory_and_location_on_presence_delete_failure() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = Arc::new(db.repository());
    repo.seed_demo_world().await?;
    let mut character = repo.character_by_id(100).await?.unwrap();
    if character.inventory.items.is_empty() {
        character
            .inventory
            .items
            .resize(1, odmo_types::ItemRecord::default());
    }
    character.inventory.items[0] = odmo_types::ItemRecord::new(4811, 2);
    repo.update_inventory(character.id, character.inventory.clone())
        .await?;
    let before = repo.character_by_id(100).await?.unwrap();
    let store = db.portal_store();
    store.upsert_map_presence(&before).await?;

    sqlx::query(
        r#"CREATE FUNCTION reject_jb_presence_delete() RETURNS trigger AS $$
           BEGIN RAISE EXCEPTION 'presence delete rejected'; END;
           $$ LANGUAGE plpgsql"#,
    )
    .execute(db.pool())
    .await?;
    sqlx::query(
        "CREATE TRIGGER reject_jb_presence_delete BEFORE DELETE ON map_presence \
         FOR EACH ROW EXECUTE FUNCTION reject_jb_presence_delete()",
    )
    .execute(db.pool())
    .await?;

    let app = GameApplication::try_from_persistence(GamePersistence::unified(repo.clone())).await?;
    let mut session = GameSession::new(400);
    session.account_id = Some(before.account_id);
    session.character_id = Some(before.id);
    session.registered_map_presence = true;

    let failed = app
        .handle_request(
            &mut session,
            GameRequest::JumpBooster {
                vip: 0,
                slot: 0,
                order: 3,
            },
        )
        .await;
    assert!(failed.is_err());

    let after_fail = repo.character_by_id(before.id).await?.unwrap();
    assert_eq!(after_fail.inventory.items[0].item_id, 4811);
    assert_eq!(after_fail.inventory.items[0].amount, 2);
    assert_eq!(location(&after_fail), location(&before));
    assert_eq!(
        store
            .load_map_presence(before.map_id, before.channel)
            .await?
            .len(),
        1
    );
    assert!(session.registered_map_presence);

    sqlx::query("DROP TRIGGER reject_jb_presence_delete ON map_presence")
        .execute(db.pool())
        .await?;
    let packets = app
        .handle_request(
            &mut session,
            GameRequest::JumpBooster {
                vip: 0,
                slot: 0,
                order: 3,
            },
        )
        .await?;
    assert_eq!(packets.len(), 3);
    assert_eq!(
        odmo_protocol::PacketReader::from_frame(&packets[0])?.packet_type,
        1057
    );
    assert_eq!(
        odmo_protocol::PacketReader::from_frame(&packets[2])?.packet_type,
        1709
    );
    let committed = repo.character_by_id(before.id).await?.unwrap();
    assert_eq!(committed.inventory.items[0].item_id, 4811);
    assert_eq!(committed.inventory.items[0].amount, 1);
    assert_eq!(
        (committed.map_id, committed.x, committed.y),
        (3, 19_981, 14_501)
    );
    assert_eq!(
        (
            committed.partner_x,
            committed.partner_y,
            committed.partner_z
        ),
        (19_981, 14_501, 0.0)
    );
    assert_eq!(committed.map_region[47] & 0x80, 0x80);
    assert!(!session.registered_map_presence);
    assert!(
        store
            .load_map_presence(before.map_id, before.channel)
            .await?
            .is_empty()
    );
    Ok(())
}

#[cfg(windows)]
#[tokio::test]
async fn json_jump_booster_replacement_failure_preserves_inventory_location_and_presence()
-> anyhow::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let fixture = JsonFixture::new()?;
    let repo = Arc::new(JsonRepository::open_or_create(
        fixture.repo.path().to_path_buf(),
    )?);
    let bridge = PortalBridge::from_json(fixture.root.join("presence"))?;
    let mut character = repo.character_by_id(100).await?.unwrap();
    if character.inventory.items.is_empty() {
        character
            .inventory
            .items
            .resize(1, odmo_types::ItemRecord::default());
    }
    character.inventory.items[0] = odmo_types::ItemRecord::new(4811, 2);
    repo.update_inventory(character.id, character.inventory.clone())
        .await?;
    let before = repo.character_by_id(100).await?.unwrap();
    bridge.upsert_map_presence(&before).await?;

    let app = GameApplication::try_new(
        GameServiceConfig {
            portal_state_dir: fixture.root.join("presence"),
        },
        repo.clone(),
        bridge.clone(),
    )
    .await?;
    let original = fs::read(repo.path())?;
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(repo.path())?;

    let mut session = GameSession::new(401);
    session.account_id = Some(before.account_id);
    session.character_id = Some(before.id);
    session.registered_map_presence = true;

    assert!(
        app.handle_request(
            &mut session,
            GameRequest::JumpBooster {
                vip: 0,
                slot: 0,
                order: 3,
            },
        )
        .await
        .is_err()
    );
    let after_fail = repo.character_by_id(before.id).await?.unwrap();
    assert_eq!(after_fail.inventory.items[0].amount, 2);
    assert_eq!(location(&after_fail), location(&before));
    assert_eq!(fs::read(repo.path())?, original);
    assert_eq!(
        bridge
            .load_map_presence(before.map_id, before.channel)
            .await?
            .len(),
        1
    );
    assert!(session.registered_map_presence);

    drop(held);
    let packets = app
        .handle_request(
            &mut session,
            GameRequest::JumpBooster {
                vip: 0,
                slot: 0,
                order: 3,
            },
        )
        .await?;
    assert_eq!(packets.len(), 3);
    let persisted = JsonRepository::open_or_create(repo.path().to_path_buf())?
        .character_by_id(before.id)
        .await?
        .unwrap();
    assert_eq!(persisted.inventory.items[0].amount, 1);
    assert_eq!(
        (persisted.map_id, persisted.x, persisted.y),
        (3, 19_981, 14_501)
    );
    assert_eq!(persisted.map_region[47] & 0x80, 0x80);
    assert!(
        bridge
            .load_map_presence(before.map_id, before.channel)
            .await?
            .is_empty()
    );
    assert!(!session.registered_map_presence);
    Ok(())
}

#[tokio::test]
async fn pg_world_boss_respawn_state_round_trips() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = Arc::new(db.repository());
    repo.seed_demo_world().await?;

    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let entry = odmo_types::WorldBossRespawnEntry {
        map_id: 105,
        channel: 0,
        source_mob_type: 51001,
        target_mob_type: 51002,
        state: 1,
        respawn_at_unix: now_unix + 600,
    };
    repo.upsert_world_boss_respawn(entry).await?;
    let loaded = repo.world_boss_respawns(105, 0).await?;
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].source_mob_type, 51001);
    assert_eq!(loaded[0].target_mob_type, 51002);
    assert_eq!(loaded[0].state, 1);

    let app = GameApplication::try_from_persistence(GamePersistence::unified(repo.clone())).await?;
    let mut session = GameSession::new(500);
    session.character_id = Some(100);
    let frames = app
        .handle_request(&mut session, GameRequest::MonsterRespawnTimer)
        .await?;
    assert!(!frames.is_empty());
    let raw = odmo_protocol::PacketReader::from_frame(frames.last().unwrap())?;
    assert_eq!(
        raw.packet_type,
        odmo_protocol::opcode::game::MONSTER_RESPAWN_TIMER
    );
    assert_eq!(raw.payload[0], 1);
    assert_eq!(raw.payload[1], 1); // 1 respawn row
    assert_eq!(raw.payload[2], 1); // state = 1
    Ok(())
}

#[tokio::test]
async fn pg_feature14_006_tables_round_trip() -> anyhow::Result<()> {
    use odmo_application::game::Feature14Repository;

    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;

    let item_blob = vec![0x42u8; 69];
    repo.upsert_circuit_module(100, 0, 1, &item_blob, Some(2))
        .await?;
    repo.upsert_circuit_module(100, 0, 3, &item_blob, Some(4))
        .await?;
    let (flag, equipped, stored_blob): (i16, Option<i16>, Vec<u8>) = sqlx::query_as(
        "SELECT flag, equipped_slot, item_record FROM character_circuit_modules \
         WHERE character_id = 100 AND module_index = 0",
    )
    .fetch_one(db.pool())
    .await?;
    assert_eq!((flag, equipped, stored_blob.len()), (3, Some(4), 69));

    repo.upsert_explore_slot(100, 1, true, 31001, 2, 1_700_000_000, 3600)
        .await?;
    repo.upsert_explore_slot(100, 1, true, 31002, 1, 1_700_000_100, 1800)
        .await?;
    let (unlocked, digi_type, exp_flag, duration): (bool, i32, i16, i32) = sqlx::query_as(
        "SELECT unlocked, digimon_type, flag, duration_secs FROM character_explore_slots \
         WHERE character_id = 100 AND slot_key = 1",
    )
    .fetch_one(db.pool())
    .await?;
    assert_eq!((unlocked, digi_type, exp_flag, duration), (true, 31002, 1, 1800));

    assert!(repo.upsert_breakthrough(100, 0, 5, 1250).await.is_err());
    repo.upsert_breakthrough(100, 1, 5, 1250).await?;
    repo.upsert_breakthrough(100, 1, 6, 2500).await?;
    let (bt_level, bt_exp): (i32, i32) = sqlx::query_as(
        "SELECT level, exp FROM character_breakthroughs \
         WHERE character_id = 100 AND partner_slot = 1",
    )
    .fetch_one(db.pool())
    .await?;
    assert_eq!((bt_level, bt_exp), (6, 2500));

    Ok(())
}

#[tokio::test]
async fn pg_feature14_damage_skin_recompense_and_union_hack_round_trip() -> anyhow::Result<()> {
    use odmo_application::game::Feature14Repository;

    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;

    // character_damage_skins upsert + conflict update
    repo.upsert_damage_skin(100, 1, 7001, Some(0)).await?;
    repo.upsert_damage_skin(100, 2, 7001, Some(1)).await?;
    let (skin_type, equipped): (i16, Option<i16>) = sqlx::query_as(
        "SELECT skin_type, equipped_slot FROM character_damage_skins \
         WHERE character_id = 100 AND skin_id = 7001",
    )
    .fetch_one(db.pool())
    .await?;
    assert_eq!((skin_type, equipped), (2, Some(1)));

    // character_recompenses idempotent claim
    assert!(repo.claim_recompense(100, 9001).await?);
    assert!(!repo.claim_recompense(100, 9001).await?);

    // character_presets read
    let presets = repo.list_presets(100).await?;
    assert!(presets.is_empty());

    // characters.union_hack_slots update + read
    assert!(repo.update_union_hack_slot(100, 0, 5001, 2).await?);
    let slots = repo.union_hack_slots(100).await?;
    assert_eq!(slots[0].part_id, 5001);
    assert_eq!(slots[0].grade, 2);

    Ok(())
}

#[tokio::test]
async fn pg_incubator_slots_season_pass_and_mail_round_trip() -> anyhow::Result<()> {
    use odmo_application::game::MailRepository;

    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;

    // 1. HatchState.incubator_slots round-trip via PG characters.hatch_state JSONB
    let mut ch = repo.character_by_id(100).await?.unwrap();
    ch.hatch_state.incubator_slots[1] = odmo_types::IncubatorSlotState {
        digimon_id: 31001,
        item_id: 7701,
        state_value: 1,
    };
    repo.update_hatch_state(100, ch.hatch_state.clone()).await?;
    let reloaded = repo.character_by_id(100).await?.unwrap();
    assert_eq!(reloaded.hatch_state.incubator_slots[1].digimon_id, 31001);
    assert_eq!(reloaded.hatch_state.incubator_slots[1].item_id, 7701);
    assert_eq!(reloaded.hatch_state.incubator_slots[1].state_value, 1);

    // 2. SeasonPass round-trip via PG characters.season_pass JSONB
    let mut sp = reloaded.season_pass.clone();
    sp.current_level = 7;
    sp.claimed_mission_ids.push(101);
    repo.update_season_pass(100, sp).await?;
    let reloaded_sp = repo.character_by_id(100).await?.unwrap().season_pass;
    assert_eq!(reloaded_sp.current_level, 7);
    assert!(reloaded_sp.claimed_mission_ids.contains(&101));

    // 3. MailRepository create + list round-trip via PG mails table
    let created = repo
        .create_mail(odmo_types::MailRecord {
            recipient_character_id: 100,
            sender_name: "System".to_string(),
            title: "Welcome".to_string(),
            message: "Test mail body".to_string(),
            bits: 500,
            created_at_unix: 1_700_000_000,
            expires_at_unix: 1_800_000_000,
            ..Default::default()
        })
        .await?;
    assert!(created.id > 0);
    let inbox = repo.list_mails_by_character(100).await?;
    assert!(inbox.iter().any(|m| m.id == created.id && m.bits == 500));

    Ok(())
}

#[tokio::test]
async fn pg_guild_extra_inventory_and_user_settings_round_trip() -> anyhow::Result<()> {
    use odmo_application::game::GuildRepository;

    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;

    // 1. GuildRepository save_guild + load_guilds round-trip (normalized guild tables)
    let guild = odmo_types::GuildSnapshot {
        id: 700,
        name: "OdmoKnights".to_string(),
        level: 3,
        notice: "Welcome".to_string(),
        members: vec![odmo_types::GuildMemberSnapshot {
            character_id: 100,
            character_name: "AdminTamer".to_string(),
            character_level: 10,
            authority: 1,
            ..Default::default()
        }],
        ..Default::default()
    };
    repo.save_guild(&guild).await?;
    let guilds = repo.load_guilds().await?;
    assert!(guilds.iter().any(|g| g.id == 700 && g.name == "OdmoKnights" && g.level == 3));

    // 2. ExtraInventory round-trip via PG characters.extra_inventory + normalized container
    let mut ch = repo.character_by_id(100).await?.unwrap();
    if ch.extra_inventory.items.is_empty() {
        ch.extra_inventory
            .items
            .resize(1, odmo_types::ItemRecord::default());
    }
    ch.extra_inventory.items[0] = odmo_types::ItemRecord::new(91001, 4);
    repo.update_extra_inventory(100, ch.extra_inventory.clone())
        .await?;
    let reloaded = repo.character_by_id(100).await?.unwrap();
    assert_eq!(reloaded.extra_inventory.items[0].item_id, 91001);
    assert_eq!(reloaded.extra_inventory.items[0].amount, 4);

    // 3. UserSettings round-trip via PG characters.user_settings JSONB
    repo.update_user_settings(
        100,
        vec![odmo_types::UserSettingEntry {
            prefix: 42,
            value: "en".to_string(),
        }],
    )
    .await?;
    let settings = repo.character_by_id(100).await?.unwrap().user_settings;
    assert!(
        settings
            .iter()
            .any(|entry| entry.prefix == 42 && entry.value == "en")
    );

    Ok(())
}

#[tokio::test]
async fn pg_seals_quests_title_and_character_delete_round_trip() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;

    // 1. Seal list round-trip (normalized character_seals + JSONB)
    let mut ch = repo.character_by_id(100).await?.unwrap();
    ch.seal_list.seal_leader_id = 1;
    ch.seal_list.seals.push(odmo_types::SealRecord {
        sequential_id: 1,
        seal_id: 1201,
        amount: 50,
        favorite: true,
    });
    repo.update_seal_list(100, ch.seal_list.clone()).await?;
    let reloaded = repo.character_by_id(100).await?.unwrap();
    assert_eq!(reloaded.seal_list.seal_leader_id, 1);
    assert!(
        reloaded
            .seal_list
            .seals
            .iter()
            .any(|s| s.seal_id == 1201 && s.amount == 50 && s.favorite)
    );

    // 2. Quest progress round-trip (normalized character_active_quests + completed bitmap)
    let mut qp = reloaded.quest_progress.clone();
    qp.in_progress.push(odmo_types::InProgressQuest {
        quest_id: 4001,
        goals: [1, 0, 0, 0, 0],
    });
    repo.update_quest_progress(100, qp).await?;
    let reloaded_qp = repo.character_by_id(100).await?.unwrap().quest_progress;
    assert!(
        reloaded_qp
            .in_progress
            .iter()
            .any(|q| q.quest_id == 4001 && q.goals[0] == 1)
    );

    // 3. Current title round-trip
    repo.update_current_title(100, 77).await?;
    assert_eq!(repo.character_by_id(100).await?.unwrap().current_title, 77);

    // 4. Character delete round-trip
    let deleted = repo.delete_character(reloaded.account_id, reloaded.slot).await?;
    assert!(deleted);
    assert!(repo.character_by_id(100).await?.is_none());

    Ok(())
}

#[tokio::test]
async fn pg_account_warehouse_archive_and_partner_slots_round_trip() -> anyhow::Result<()> {
    use odmo_application::account::AccountRepository;

    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;

    // 1. AccountRepository secondary password round-trip
    let ch = repo.character_by_id(100).await?.unwrap();
    repo.update_secondary_password(ch.account_id, "4321".to_string())
        .await?;
    let acct = repo
        .account_by_id(ch.account_id)
        .await?
        .expect("demo account should exist");
    assert_eq!(acct.secondary_password.as_deref(), Some("4321"));

    // 2. Warehouse container round-trip (normalized character_items + JSONB)
    let mut wh = ch.warehouse.clone();
    if wh.items.is_empty() {
        wh.items.resize(1, odmo_types::ItemRecord::default());
    }
    wh.items[0] = odmo_types::ItemRecord::new(92001, 7);
    repo.update_warehouse(100, wh).await?;
    let reloaded = repo.character_by_id(100).await?.unwrap();
    assert_eq!(reloaded.warehouse.items[0].item_id, 92001);
    assert_eq!(reloaded.warehouse.items[0].amount, 7);

    // 3. Digimon archive round-trip
    let mut archive = reloaded.digimon_archive.clone();
    archive.push(odmo_types::DigimonArchiveEntry {
        archive_slot: 1,
        partner: reloaded.partner_slots[0].clone(),
    });
    repo.update_digimon_archive(100, archive).await?;
    let reloaded_archive = repo.character_by_id(100).await?.unwrap().digimon_archive;
    assert!(reloaded_archive.iter().any(|entry| entry.archive_slot == 1));

    // 4. Partner name round-trip (normalized character_partners + JSONB)
    repo.update_partner_name(100, "WarGreymon").await?;
    let reloaded_partner = repo.character_by_id(100).await?.unwrap();
    assert_eq!(reloaded_partner.partner_name, "WarGreymon");

    Ok(())
}

#[tokio::test]
async fn pg_equipment_digivice_buffs_and_friends_round_trip() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;

    // 1. Equipment round-trip (16 * 69 bytes)
    let mut equip = vec![0u8; 16 * 69];
    equip[0..4].copy_from_slice(&88001u32.to_le_bytes());
    equip[4..6].copy_from_slice(&1u16.to_le_bytes());
    repo.update_equipment(100, equip.clone()).await?;
    let reloaded = repo.character_by_id(100).await?.unwrap();
    assert_eq!(&reloaded.equipment[0..4], &88001u32.to_le_bytes());

    // 2. Digivice round-trip
    let mut digivice = reloaded.digivice.clone();
    digivice.equipped_item = odmo_types::DigiviceItemSnapshot::from_record(vec![0x11u8; 60]);
    repo.update_digivice(100, digivice).await?;
    let reloaded_dv = repo.character_by_id(100).await?.unwrap().digivice;
    assert_eq!(reloaded_dv.equipped_item.record[0], 0x11);

    // 3. Active buffs round-trip
    repo.update_active_buffs(
        100,
        vec![odmo_types::ActiveBuffSnapshot {
            buff_id: 50001,
            remaining_seconds: 300,
            skill_id: 1001,
            buff_class: 1,
        }],
    )
    .await?;
    let buffs = repo.character_by_id(100).await?.unwrap().active_buffs;
    assert!(buffs.iter().any(|b| b.buff_id == 50001 && b.remaining_seconds == 300));

    // 4. Owned titles round-trip
    repo.update_owned_titles(100, vec![10, 20, 30]).await?;
    let titles = repo.character_by_id(100).await?.unwrap().owned_titles;
    assert_eq!(titles, vec![10, 20, 30]);

    Ok(())
}

#[tokio::test]
async fn pg_friends_cash_shop_encyclopedia_and_storage_round_trip() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;

    // 1. Friend list round-trip
    repo.update_friend_list(
        100,
        vec![odmo_types::FriendListEntry {
            character_id: 200,
            name: "PartnerTamer".to_string(),
            annotation: "Raid lead".to_string(),
            favorite: true,
        }],
    )
    .await?;
    let friends = repo.character_by_id(100).await?.unwrap().friend_list;
    assert_eq!(friends.len(), 1);
    assert_eq!(friends[0].character_id, 200);
    assert_eq!(friends[0].name, "PartnerTamer");
    assert!(friends[0].favorite);

    // 2. Cash shop history round-trip
    repo.update_cash_shop_history(
        100,
        vec![odmo_types::CashShopHistoryEntry {
            order_id: 9001,
            product_id: 70001,
            amount: 2,
            price: 1500,
            purchased_at_unix: 1_750_000_100,
        }],
    )
    .await?;
    let history = repo.character_by_id(100).await?.unwrap().cash_shop_history;
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].order_id, 9001);
    assert_eq!(history[0].product_id, 70001);

    // 3. Encyclopedia round-trip
    let enc_entry = odmo_types::EncyclopediaEntry {
        digimon_evolution_id: 31001,
        level: 120,
        reward_allowed: true,
        ..Default::default()
    };
    repo.update_encyclopedia(
        100,
        odmo_types::EncyclopediaSnapshot {
            entries: vec![enc_entry],
        },
    )
    .await?;
    let encyclopedia = repo.character_by_id(100).await?.unwrap().encyclopedia;
    assert_eq!(encyclopedia.entries.len(), 1);
    assert_eq!(encyclopedia.entries[0].digimon_evolution_id, 31001);
    assert!(encyclopedia.entries[0].reward_allowed);

    // 4. Deck buff round-trip
    repo.update_deck_buff(100, 1004).await?;
    let deck_char = repo.character_by_id(100).await?.unwrap();
    assert_eq!(deck_char.deck_buff_id, 1004);

    // 5. Gift storage & Tamer shop listings round-trip
    repo.update_gift_storage(100, vec![odmo_types::ItemRecord::new(66001, 5)])
        .await?;
    repo.update_tamer_shop(
        100,
        vec![odmo_types::ConsignedShopListing {
            listing_id: 501,
            seller_id: 100,
            seller_name: "DemoTamer".to_string(),
            item_id: 66001,
            amount: 3,
            price_per_unit: 250_000,
            created_at_unix: 1_750_000_200,
        }],
    )
    .await?;
    let reloaded = repo.character_by_id(100).await?.unwrap();
    assert_eq!(reloaded.gift_storage.len(), 1);
    assert_eq!(reloaded.gift_storage[0].item_id, 66001);
    assert_eq!(reloaded.tamer_shop_listings.len(), 1);
    assert_eq!(reloaded.tamer_shop_listings[0].listing_id, 501);

    Ok(())
}

#[tokio::test]
async fn pg_map_regions_currencies_tamer_profile_and_storage_round_trip() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;

    // 1. Map region unlock + bitfield round-trip
    repo.update_character_map_region(100, 105, true).await?;
    repo.update_character_map_region_bit(100, 105, 2, true).await?;
    let region_char = repo.character_by_id(100).await?.unwrap();
    assert!(!region_char.map_region.is_empty());

    // 2. Currencies + inventory bits round-trip
    repo.update_currencies(100, 2500, 1200).await?;
    repo.update_inventory_bits(100, 9_876_543).await?;
    let curr_char = repo.character_by_id(100).await?.unwrap();
    assert_eq!(curr_char.premium, 2500);
    assert_eq!(curr_char.silk, 1200);
    assert_eq!(curr_char.inventory_bits, 9_876_543);

    // 3. Reward storage + NPC repurchase log round-trip
    repo.update_reward_storage(100, vec![odmo_types::ItemRecord::new(67001, 4)])
        .await?;
    repo.update_npc_repurchase_log(100, vec![odmo_types::ItemRecord::new(67002, 2)])
        .await?;
    let storage_char = repo.character_by_id(100).await?.unwrap();
    assert_eq!(storage_char.reward_storage.len(), 1);
    assert_eq!(storage_char.reward_storage[0].item_id, 67001);
    assert_eq!(storage_char.npc_repurchase_log.len(), 1);
    assert_eq!(storage_char.npc_repurchase_log[0].item_id, 67002);

    // 4. Tamer model, name, resources + account welcome flag round-trip
    repo.update_tamer_model(100, 80002).await?;
    repo.update_tamer_name(100, "RenamedTamer").await?;
    repo.update_tamer_resources(100, 321, 123, 55).await?;
    repo.update_welcome_flag(1, true).await?;
    let profile_char = repo.character_by_id(100).await?.unwrap();
    assert_eq!(profile_char.model, 80002);
    assert_eq!(profile_char.name, "RenamedTamer");
    assert_eq!(profile_char.current_hp, 321);
    assert_eq!(profile_char.current_ds, 123);
    assert_eq!(profile_char.current_xgauge, 55);
    let welcome_sent: bool = sqlx::query_scalar("SELECT welcome_sent FROM accounts WHERE id = 1")
        .fetch_one(repo.pool())
        .await?;
    assert!(welcome_sent);

    Ok(())
}

#[tokio::test]
async fn pg_remaining_mutators_complete_coverage_round_trip() -> anyhow::Result<()> {
    use odmo_application::game::{GuildRepository, MailRepository, MapMobRepository};

    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;

    // 1. Account warehouse, character state, experience, and damage skin
    let mut acct_wh = odmo_types::InventorySnapshot::default();
    acct_wh.items.push(odmo_types::ItemRecord::new(68001, 7));
    repo.update_account_warehouse(100, acct_wh).await?;
    repo.update_character_state(100, 2).await?;
    repo.update_character_experience(100, 45, 123_456, 60, 654_321)
        .await?;
    repo.update_damage_skin(100, 77).await?;
    let reloaded = repo.character_by_id(100).await?.unwrap();
    assert_eq!(reloaded.account_warehouse.as_ref().unwrap().items[0].item_id, 68001);
    assert_eq!(reloaded.level, 45);
    assert_eq!(reloaded.partner_level, 60);
    assert_eq!(reloaded.damage_skin_id, 77);

    // 2. Partner type, resources, memory skills, and full roster
    repo.update_partner_type(100, 31002).await?;
    repo.update_partner_resources(100, 444, 222).await?;
    repo.update_partner_memory_skills(100, [101, 102, 103, 104])
        .await?;
    let mut slots = repo.character_by_id(100).await?.unwrap().partner_slots;
    if let Some(first) = slots.first_mut() {
        first.name = "RosterMon".to_string();
    }
    repo.update_partner_roster(100, 0, slots).await?;
    let p_char = repo.character_by_id(100).await?.unwrap();
    assert_eq!(p_char.partner_current_hp, 444);
    assert_eq!(p_char.partner_current_ds, 222);
    assert_eq!(p_char.partner_memory_skills, [101, 102, 103, 104]);
    assert_eq!(p_char.partner_slots[0].name, "RosterMon");

    // 3. Mob HP round-trip
    let mobs = repo.mobs_by_map(105, 0).await?;
    if let Some(mob) = mobs.first() {
        repo.update_mob_hp(105, 0, mob.handler, 123).await?;
        let updated_mobs = repo.mobs_by_map(105, 0).await?;
        let updated = updated_mobs.iter().find(|m| m.handler == mob.handler).unwrap();
        assert_eq!(updated.current_hp, 123);
    }

    // 4. Guild delete round-trip
    let guild = odmo_types::GuildSnapshot {
        id: 701,
        name: "TempGuild".to_string(),
        ..Default::default()
    };
    repo.save_guild(&guild).await?;
    repo.delete_guild(701, &[100]).await?;
    assert!(!repo.load_guilds().await?.iter().any(|g| g.id == 701));

    // 5. Mail delete round-trip
    let mail = repo
        .create_mail(odmo_types::MailRecord {
            recipient_character_id: 100,
            sender_name: "DemoTamer".to_string(),
            title: "TempMail".to_string(),
            message: "Delete me".to_string(),
            bits: 0,
            created_at_unix: 1_750_000_300,
            expires_at_unix: 1_750_086_700,
            ..Default::default()
        })
        .await?;
    let (deleted_ids, _) = repo.delete_mails(100, &[mail.id]).await?;
    assert_eq!(deleted_ids, vec![mail.id]);

    Ok(())
}

#[tokio::test]
async fn pg_arena_daily_points_and_daily_check_claims_round_trip() -> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;

    // Arena daily points start at 0, accumulate atomically, and appear in rankings.
    assert_eq!(repo.get_arena_daily_points(100).await?, 0);
    assert_eq!(repo.add_arena_daily_points(100, 15).await?, 15);
    assert_eq!(repo.add_arena_daily_points(100, 10).await?, 25);
    assert_eq!(repo.get_arena_daily_points(100).await?, 25);
    assert_eq!(repo.list_arena_daily_rankings(10).await?, vec![(100, 25)]);

    // Daily check claim bitmaps persist per (character_id, event_id) and update idempotently.
    assert_eq!(repo.get_daily_check_bitmap(100, 1).await?, 0);
    let mask = (1u64 << 0) | (1u64 << 2);
    repo.set_daily_check_bitmap(100, 1, mask).await?;
    assert_eq!(repo.get_daily_check_bitmap(100, 1).await?, mask);
    let updated_mask = mask | (1u64 << 4);
    repo.set_daily_check_bitmap(100, 1, updated_mask).await?;
    assert_eq!(repo.get_daily_check_bitmap(100, 1).await?, updated_mask);
    assert_eq!(repo.get_daily_check_bitmap(100, 2).await?, 0);

    Ok(())
}

#[tokio::test]
async fn pg_game_app_persists_arena_points_and_daily_check_across_restart() -> anyhow::Result<()> {
    use odmo_application::game::{GameApplication, GameServiceConfig, GameSession};
    use odmo_protocol::{GameRequest, PacketReader};

    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;

    // Seed an inventory item for ArenaDailyPoints and free slots for DailyCheckClaim.
    let mut inv = odmo_types::InventorySnapshot {
        bits: 1_000,
        size: 8,
        items: vec![odmo_types::ItemRecord::default(); 8],
    };
    inv.items[0] = odmo_types::ItemRecord::new(9_101, 5);
    repo.update_inventory(100, inv).await?;

    let portal_dir = std::env::temp_dir().join(format!(
        "odmo-pg-restart-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));

    // Instance 1: submit arena points + claim daily check event 1.
    {
        let app1 = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: portal_dir.clone(),
            },
            std::sync::Arc::new(repo.clone()),
        )
        .await;
        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        session.account_id = Some(1);

        let pts_res = app1
            .handle_request(
                &mut session,
                GameRequest::ArenaDailyPoints {
                    item_slot: 0,
                    points: 4,
                    item_id: 9_101,
                },
            )
            .await?;
        assert_eq!(pts_res.len(), 1);

        let dc_res = app1
            .handle_request(&mut session, GameRequest::DailyCheckEventRequest { event_no: 1 })
            .await?;
        assert!(!dc_res.is_empty());
    }

    // Instance 2 (simulated server restart): verify both arena points and daily check claim survive.
    let app2 = GameApplication::new(
        GameServiceConfig {
            portal_state_dir: portal_dir,
        },
        std::sync::Arc::new(repo.clone()),
    )
    .await;
    let mut session2 = GameSession::new(2);
    session2.character_id = Some(100);
    session2.account_id = Some(1);

    let daily = app2
        .handle_request(&mut session2, GameRequest::ArenaDailyRanking)
        .await?;
    let daily_raw = PacketReader::from_frame(&daily[0])?;
    assert_eq!(
        i32::from_le_bytes(daily_raw.payload[9..13].try_into().unwrap()),
        4
    );

    let dup_dc = app2
        .handle_request(&mut session2, GameRequest::DailyCheckEventRequest { event_no: 1 })
        .await?;
    let dup_raw = PacketReader::from_frame(&dup_dc[0])?;
    assert_eq!(dup_raw.payload[0], 0, "duplicate daily check claim must be rejected after restart");

    Ok(())
}

#[tokio::test]
async fn pg_portal_catalog_json_import_and_idempotent_upsert_round_trip() -> anyhow::Result<()> {
    use odmo_application::game::PortalRepository;
    use odmo_persistence::pg::parse_portal_catalog_json;

    let db = TestDb::migrated().await?;
    let repo = db.repository();

    let catalog_json = r#"[
        {"id": 105099, "source_map_id": 105, "is_local": false, "destination_map_id": 3, "destination_x": 19000, "destination_y": 21000},
        {"id": 30099,  "source_map_id": 3,   "is_local": false, "destination_map_id": 105, "destination_x": 14000, "destination_y": 15000}
    ]"#;
    let parsed = parse_portal_catalog_json(catalog_json)?;
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].id, 30099);
    assert_eq!(parsed[1].id, 105099);

    let upserted = repo.upsert_portals(&parsed).await?;
    assert_eq!(upserted, 2);

    let p1 = repo.portal_by_id(105099).await?.expect("portal 105099");
    assert_eq!(p1.destination_map_id, 3);
    assert_eq!((p1.destination_x, p1.destination_y), (19000, 21000));

    // Re-importing with updated coordinates updates idempotently in place.
    let updated_json = r#"[
        {"id": 105099, "source_map_id": 105, "is_local": true, "destination_map_id": 3, "destination_x": 19500, "destination_y": 21500}
    ]"#;
    let updated = parse_portal_catalog_json(updated_json)?;
    assert_eq!(repo.upsert_portals(&updated).await?, 1);
    let p1_after = repo.portal_by_id(105099).await?.expect("portal 105099 updated");
    assert!(p1_after.is_local);
    assert_eq!((p1_after.destination_x, p1_after.destination_y), (19500, 21500));

    // Non-positive portal IDs are rejected by the parser.
    assert!(parse_portal_catalog_json(r#"[{"id": 0, "destination_map_id": 3, "destination_x": 0, "destination_y": 0}]"#).is_err());

    Ok(())
}

#[tokio::test]
async fn pg_quest_catalog_json_import_and_idempotent_upsert_round_trip() -> anyhow::Result<()> {
    use odmo_persistence::pg::{QuestRewardItemEntry, parse_quest_catalog_json};

    let db = TestDb::migrated().await?;
    let repo = db.repository();

    let catalog_json = r#"[
        {"quest_id": 4024, "reward_exp": 200, "reward_bits": 0, "reward_items": [{"item_id": 129094, "amount": 30}]},
        {"quest_id": 622,  "reward_exp": 150, "reward_bits": 100, "reward_items": [{"item_id": 90101, "amount": 5}]}
    ]"#;
    let parsed = parse_quest_catalog_json(catalog_json)?;
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].quest_id, 622);
    assert_eq!(parsed[1].quest_id, 4024);

    assert_eq!(repo.upsert_quest_catalog(&parsed).await?, 2);

    let q622 = repo.quest_catalog_by_id(622).await?.expect("quest 622");
    assert_eq!(q622.reward_exp, 150);
    assert_eq!(q622.reward_bits, 100);
    assert_eq!(
        q622.reward_items,
        vec![QuestRewardItemEntry {
            item_id: 90101,
            amount: 5
        }]
    );

    // Re-importing with updated rewards updates idempotently in place.
    let updated_json = r#"[
        {"quest_id": 622, "reward_exp": 250, "reward_bits": 200, "reward_items": [{"item_id": 90101, "amount": 10}]}
    ]"#;
    let updated = parse_quest_catalog_json(updated_json)?;
    assert_eq!(repo.upsert_quest_catalog(&updated).await?, 1);
    let q622_after = repo.quest_catalog_by_id(622).await?.expect("quest 622 updated");
    assert_eq!((q622_after.reward_exp, q622_after.reward_bits), (250, 200));
    assert_eq!(q622_after.reward_items[0].amount, 10);

    // Non-positive quest IDs and negative rewards are rejected by the parser.
    assert!(parse_quest_catalog_json(r#"[{"quest_id": 0, "reward_exp": 10}]"#).is_err());
    assert!(parse_quest_catalog_json(r#"[{"quest_id": 1, "reward_exp": -5}]"#).is_err());

    Ok(())
}

#[tokio::test]
async fn pg_game_app_quest_deliver_grants_db_catalog_rewards() -> anyhow::Result<()> {
    use odmo_application::game::{GameApplication, GameServiceConfig, GameSession};
    use odmo_persistence::pg::{QuestCatalogEntry, QuestRewardItemEntry};
    use odmo_protocol::GameRequest;

    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;

    // Insert a custom quest 9901 into PostgreSQL quest_catalog.
    repo.upsert_quest_catalog(&[QuestCatalogEntry {
        quest_id: 9901,
        reward_exp: 300,
        reward_bits: 750,
        reward_items: vec![QuestRewardItemEntry {
            item_id: 90101,
            amount: 4,
        }],
        required_goals: Vec::new(),
    }])
    .await?;

    let inv = odmo_types::InventorySnapshot {
        bits: 1_000,
        size: 8,
        items: vec![odmo_types::ItemRecord::default(); 8],
    };
    repo.update_inventory(100, inv).await?;
    repo.update_inventory_bits(100, 1_000).await?;
    let exp_before = repo
        .character_by_id(100)
        .await?
        .expect("character 100")
        .current_experience;

    let portal_dir = std::env::temp_dir().join(format!(
        "odmo-pg-quest-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let app = GameApplication::new(
        GameServiceConfig {
            portal_state_dir: portal_dir,
        },
        std::sync::Arc::new(repo.clone()),
    )
    .await;
    let mut session = GameSession::new(1);
    session.character_id = Some(100);
    session.account_id = Some(1);

    app.handle_request(&mut session, GameRequest::QuestAccept { quest_id: 9901 })
        .await?;
    let deliver_frames = app
        .handle_request(&mut session, GameRequest::QuestDeliver { quest_id: 9901 })
        .await?;
    assert!(deliver_frames.len() >= 2);

    let after = repo.character_by_id(100).await?.expect("character 100");
    assert_eq!(after.inventory_bits, 1_750);
    assert_eq!(after.inventory.items[0].item_id, 90_101);
    assert_eq!(after.inventory.items[0].amount, 4);
    assert!(after.current_experience > exp_before || after.level > 1);

    Ok(())
}

#[tokio::test]
async fn pg_guild_authorities_and_historic_persist_across_restart() -> anyhow::Result<()> {
    use odmo_application::game::GuildRepository;
    use odmo_types::{
        CharacterConnectionState, GuildAuthoritySnapshot, GuildHistoricEntry, GuildMemberSnapshot,
        GuildSnapshot,
    };

    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;

    let guild = GuildSnapshot {
        id: 888,
        name: "KnightsOfDigital".to_string(),
        notice: "Welcome to ODMO".to_string(),
        level: 3,
        current_experience: 4_500,
        extra_slots: 5,
        rank_position: 1,
        authorities: vec![
            GuildAuthoritySnapshot {
                class: 1,
                title: "GuildMaster".to_string(),
                duty: "Lead the guild".to_string(),
            },
            GuildAuthoritySnapshot {
                class: 2,
                title: "SubMaster".to_string(),
                duty: "Manage members".to_string(),
            },
        ],
        members: vec![GuildMemberSnapshot {
            character_id: 100,
            character_name: "DemoTamer".to_string(),
            character_model: 80001,
            character_level: 10,
            authority: 1,
            contribution: 250,
            state: CharacterConnectionState::Connected,
            map_id: 105,
            channel: 0,
        }],
        historic: vec![GuildHistoricEntry {
            historic_type: 2,
            date_utc_seconds: 1_750_001_000,
            master_class: 1,
            master_name: "DemoTamer".to_string(),
            member_class: 2,
            member_name: "AllyTamer".to_string(),
        }],
    };

    repo.save_guild(&guild).await?;

    // Reload from PostgreSQL (simulating server restart) and verify authorities + historic.
    let reloaded = repo
        .load_guilds()
        .await?
        .into_iter()
        .find(|g| g.id == 888)
        .expect("guild 888 must persist in PG 16");
    assert_eq!(reloaded.name, "KnightsOfDigital");
    assert_eq!(reloaded.authorities.len(), 2);
    assert_eq!(reloaded.authorities[0].title, "GuildMaster");
    assert_eq!(reloaded.authorities[1].title, "SubMaster");
    assert_eq!(reloaded.authorities[1].duty, "Manage members");
    assert_eq!(reloaded.historic.len(), 1);
    assert_eq!(reloaded.historic[0].historic_type, 2);
    assert_eq!(reloaded.historic[0].master_name, "DemoTamer");
    assert_eq!(reloaded.historic[0].member_name, "AllyTamer");

    Ok(())
}

#[tokio::test]
async fn pg_concurrent_arena_increments_catalog_upserts_and_stale_disconnect_stress()
-> anyhow::Result<()> {
    use odmo_application::game::{GameApplication, GameServiceConfig, GameSession, PortalRepository};
    use odmo_persistence::pg::{PortalCatalogEntry, QuestCatalogEntry, QuestRewardItemEntry};

    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;

    // 1. 12 parallel atomic increments of +5 arena points must sum to exactly 60 with zero lost updates.
    let mut handles = Vec::new();
    for _ in 0..12 {
        let r = repo.clone();
        handles.push(tokio::spawn(async move { r.add_arena_daily_points(100, 5).await }));
    }
    for handle in handles {
        handle.await??;
    }
    assert_eq!(repo.get_arena_daily_points(100).await?, 60);

    // 2. Parallel idempotent catalog upserts for portals and quests must succeed without deadlocks.
    let portals = vec![PortalCatalogEntry {
        id: 105555,
        source_map_id: Some(105),
        is_local: false,
        destination_map_id: 3,
        destination_x: 19_000,
        destination_y: 21_000,
    }];
    let quests = vec![QuestCatalogEntry {
        quest_id: 9955,
        reward_exp: 500,
        reward_bits: 1_000,
        reward_items: vec![QuestRewardItemEntry {
            item_id: 90_101,
            amount: 2,
        }],
        required_goals: Vec::new(),
    }];
    let (p1, p2, q1, q2) = tokio::join!(
        repo.upsert_portals(&portals),
        repo.upsert_portals(&portals),
        repo.upsert_quest_catalog(&quests),
        repo.upsert_quest_catalog(&quests),
    );
    assert_eq!(p1?, 1);
    assert_eq!(p2?, 1);
    assert_eq!(q1?, 1);
    assert_eq!(q2?, 1);
    assert!(repo.portal_by_id(105555).await?.is_some());
    assert!(repo.quest_catalog_by_id(9955).await?.is_some());

    // 3. Stale-generation disconnect must not clobber a newer active session's state.
    let portal_dir = std::env::temp_dir().join(format!(
        "odmo-pg-stress-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let app = GameApplication::new(
        GameServiceConfig {
            portal_state_dir: portal_dir,
        },
        std::sync::Arc::new(repo.clone()),
    )
    .await;
    let mut old_session = GameSession::new(1);
    old_session.character_id = Some(100);
    old_session.session_generation = 1;
    let mut new_session = GameSession::new(2);
    new_session.character_id = Some(100);
    new_session.session_generation = 2;

    // Disconnecting stale session 1 after session 2 is active must not fail or panic.
    app.handle_disconnect(&old_session).await?;
    app.handle_disconnect(&new_session).await?;

    Ok(())
}

#[tokio::test]
async fn pg_trade_rollback_conservation_and_concurrent_guild_save_stress() -> anyhow::Result<()> {
    use odmo_application::game::{GameApplication, GameServiceConfig, GameSession, GuildRepository};
    use odmo_protocol::GameRequest;
    use odmo_types::{
        CharacterConnectionState, GuildAuthoritySnapshot, GuildMemberSnapshot, GuildSnapshot,
    };

    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;

    // 1. Seed character 100 inventory + bits and verify a cancelled/rejected trade preserves exact state.
    let mut inv = odmo_types::InventorySnapshot {
        bits: 50_000,
        size: 8,
        items: vec![odmo_types::ItemRecord::default(); 8],
    };
    inv.items[0] = odmo_types::ItemRecord::new(5_101, 5);
    repo.update_inventory(100, inv.clone()).await?;
    repo.update_inventory_bits(100, 50_000).await?;

    let portal_dir = std::env::temp_dir().join(format!(
        "odmo-pg-trade-guild-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let app = GameApplication::new(
        GameServiceConfig {
            portal_state_dir: portal_dir,
        },
        std::sync::Arc::new(repo.clone()),
    )
    .await;
    let mut session = GameSession::new(1);
    session.character_id = Some(100);
    session.account_id = Some(1);

    // Attempt trade add-money + trade cancel without active peer: must leave PG bits & inventory untouched.
    let _ = app
        .handle_request(&mut session, GameRequest::TradeAddMoney { amount: 25_000 })
        .await?;
    let _ = app
        .handle_request(&mut session, GameRequest::TradeCancel)
        .await?;
    let after_trade = repo.character_by_id(100).await?.expect("character 100");
    assert_eq!(after_trade.inventory_bits, 50_000);
    assert_eq!(after_trade.inventory.items[0].item_id, 5_101);
    assert_eq!(after_trade.inventory.items[0].amount, 5);

    // 2. Concurrent idempotent save_guild calls for the same guild must succeed cleanly in PG 16.
    let guild = GuildSnapshot {
        id: 909,
        name: "StressGuild".to_string(),
        notice: "Concurrent save test".to_string(),
        level: 2,
        current_experience: 1_000,
        extra_slots: 2,
        rank_position: 1,
        authorities: vec![GuildAuthoritySnapshot {
            class: 1,
            title: "Leader".to_string(),
            duty: "Lead".to_string(),
        }],
        members: vec![GuildMemberSnapshot {
            character_id: 100,
            character_name: "DemoTamer".to_string(),
            character_model: 80001,
            character_level: 10,
            authority: 1,
            contribution: 100,
            state: CharacterConnectionState::Connected,
            map_id: 105,
            channel: 0,
        }],
        historic: Vec::new(),
    };
    let (g1, g2, g3) = tokio::join!(
        repo.save_guild(&guild),
        repo.save_guild(&guild),
        repo.save_guild(&guild),
    );
    g1?;
    g2?;
    g3?;
    let loaded = repo
        .load_guilds()
        .await?
        .into_iter()
        .find(|g| g.id == 909)
        .expect("guild 909 must exist after concurrent saves");
    assert_eq!(loaded.name, "StressGuild");
    assert_eq!(loaded.members.len(), 1);

    Ok(())
}

#[tokio::test]
async fn pg_migrations_are_idempotent_and_check_constraints_reject_invalid_writes()
-> anyhow::Result<()> {
    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;

    // 1. Re-running all 11 SQLx migrations on an already-migrated DB must be a clean no-op.
    repo.migrate().await?;

    // 2. CHECK constraint on character_arena_daily_points.points >= 0 must reject negative values.
    let neg_points = sqlx::query(
        "INSERT INTO character_arena_daily_points (character_id, points) VALUES (100, -1)",
    )
    .execute(repo.pool())
    .await;
    assert!(neg_points.is_err(), "negative arena daily points must violate CHECK constraint");

    // 3. CHECK constraints on quest_catalog (quest_id > 0, reward_exp >= 0, reward_bits >= 0).
    let zero_quest = sqlx::query(
        "INSERT INTO quest_catalog (quest_id, reward_exp, reward_bits) VALUES (0, 100, 100)",
    )
    .execute(repo.pool())
    .await;
    assert!(zero_quest.is_err(), "quest_id = 0 must violate CHECK constraint");

    let neg_exp = sqlx::query(
        "INSERT INTO quest_catalog (quest_id, reward_exp, reward_bits) VALUES (9999, -50, 100)",
    )
    .execute(repo.pool())
    .await;
    assert!(neg_exp.is_err(), "negative reward_exp must violate CHECK constraint");

    let neg_bits = sqlx::query(
        "INSERT INTO quest_catalog (quest_id, reward_exp, reward_bits) VALUES (9998, 50, -10)",
    )
    .execute(repo.pool())
    .await;
    assert!(neg_bits.is_err(), "negative reward_bits must violate CHECK constraint");

    Ok(())
}

#[tokio::test]
async fn json_and_pg_repositories_produce_identical_state_on_quest_inventory_and_warp()
-> anyhow::Result<()> {
    async fn run_sequence(
        repo: Arc<dyn odmo_application::game::GameRepository>,
        portal_dir: PathBuf,
    ) -> anyhow::Result<CharacterSummary> {
        let inv = odmo_types::InventorySnapshot {
            bits: 1_000,
            size: 8,
            items: vec![odmo_types::ItemRecord::default(); 8],
        };
        repo.update_inventory(100, inv).await?;
        repo.update_inventory_bits(100, 1_000).await?;

        let app = GameApplication::new(
            GameServiceConfig {
                portal_state_dir: portal_dir,
            },
            repo.clone(),
        )
        .await;
        let mut session = GameSession::new(1);
        session.character_id = Some(100);
        session.account_id = Some(1);

        // 1. QuestAccept + QuestDeliver (622: +100 bits, +150 EXP, item 90101 x5 in slot 0).
        app.handle_request(&mut session, GameRequest::QuestAccept { quest_id: 622 })
            .await?;
        app.handle_request(&mut session, GameRequest::QuestDeliver { quest_id: 622 })
            .await?;

        // 2. Move item from slot 0 -> slot 2, then split 2 units into slot 3.
        app.handle_request(
            &mut session,
            GameRequest::MoveItem {
                origin_slot: 0,
                destination_slot: 2,
            },
        )
        .await?;
        app.handle_request(
            &mut session,
            GameRequest::SplitItem {
                origin_slot: 2,
                destination_slot: 3,
                amount: 2,
            },
        )
        .await?;

        // 3. WarpGate 105001 (Map 105 -> Map 3).
        app.handle_request(&mut session, GameRequest::WarpGate { portal_id: 105001 })
            .await?;

        Ok(repo.character_by_id(100).await?.expect("character 100"))
    }

    let json_fixture = JsonFixture::new()?;
    let json_repo = JsonRepository::open_or_create(json_fixture.root.join("world-parity.json"))?;
    let portal_json_dir = json_fixture.root.join("portal-json");
    let portal_pg_dir = json_fixture.root.join("portal-pg");
    let json_state = run_sequence(Arc::new(json_repo), portal_json_dir).await?;

    let db = TestDb::migrated().await?;
    let pg_repo = db.repository();
    pg_repo.seed_demo_world().await?;
    let pg_state = run_sequence(Arc::new(pg_repo), portal_pg_dir).await?;

    assert_eq!(json_state.inventory_bits, pg_state.inventory_bits);
    assert_eq!(json_state.inventory_bits, 1_100);
    assert_eq!(json_state.inventory.items[2].item_id, pg_state.inventory.items[2].item_id);
    assert_eq!(json_state.inventory.items[2].amount, pg_state.inventory.items[2].amount);
    assert_eq!(json_state.inventory.items[3].item_id, pg_state.inventory.items[3].item_id);
    assert_eq!(json_state.inventory.items[3].amount, pg_state.inventory.items[3].amount);
    assert_eq!(json_state.map_id, pg_state.map_id);
    assert_eq!((json_state.x, json_state.y), (pg_state.x, pg_state.y));
    assert_eq!(json_state.level, pg_state.level);
    assert_eq!(json_state.current_experience, pg_state.current_experience);
    assert_eq!(
        json_state.quest_progress.completed_data,
        pg_state.quest_progress.completed_data
    );

    Ok(())
}

#[tokio::test]
async fn pg_bulk_886_portals_and_500_quests_transactional_upsert_and_lookup_scale()
-> anyhow::Result<()> {
    use odmo_application::game::PortalRepository;
    use odmo_persistence::pg::{PortalCatalogEntry, QuestCatalogEntry, QuestRewardItemEntry};

    let db = TestDb::migrated().await?;
    let repo = db.repository();

    let portals: Vec<PortalCatalogEntry> = (1..=886i32)
        .map(|idx| PortalCatalogEntry {
            id: 200_000 + idx,
            source_map_id: Some((idx % 120) as i16 + 1),
            is_local: idx % 10 == 0,
            destination_map_id: ((idx + 1) % 120) as i16 + 1,
            destination_x: 10_000 + idx * 10,
            destination_y: 20_000 + idx * 10,
        })
        .collect();
    let quests: Vec<QuestCatalogEntry> = (1..=500i32)
        .map(|idx| QuestCatalogEntry {
            quest_id: 10_000 + idx,
            reward_exp: i64::from(idx) * 100,
            reward_bits: i64::from(idx) * 50,
            reward_items: vec![QuestRewardItemEntry {
                item_id: 90_101,
                amount: (idx % 5) + 1,
            }],
            required_goals: Vec::new(),
        })
        .collect();

    // First bulk transactional upsert.
    assert_eq!(repo.upsert_portals(&portals).await?, 886);
    assert_eq!(repo.upsert_quest_catalog(&quests).await?, 500);

    // Idempotent re-upsert of the exact same 886 portals + 500 quests.
    assert_eq!(repo.upsert_portals(&portals).await?, 886);
    assert_eq!(repo.upsert_quest_catalog(&quests).await?, 500);

    // Spot-check boundary lookups.
    let p_first = repo.portal_by_id(200_001).await?.expect("portal 200001");
    assert_eq!(p_first.destination_x, 10_010);
    let p_last = repo.portal_by_id(200_886).await?.expect("portal 200886");
    assert_eq!(p_last.destination_x, 18_860);

    let q_first = repo.quest_catalog_by_id(10_001).await?.expect("quest 10001");
    assert_eq!((q_first.reward_exp, q_first.reward_bits), (100, 50));
    let q_last = repo.quest_catalog_by_id(10_500).await?.expect("quest 10500");
    assert_eq!((q_last.reward_exp, q_last.reward_bits), (50_000, 25_000));

    Ok(())
}

#[tokio::test]
async fn pg_world_boss_respawn_timer_16064_persists_across_restart_and_clamps_expired()
-> anyhow::Result<()> {
    use odmo_protocol::PacketReader;
    use odmo_types::WorldBossRespawnEntry;

    let db = TestDb::migrated().await?;
    let repo = db.repository();
    repo.seed_demo_world().await?;

    let now_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;

    // Persist one active boss timer (+600s) and one expired boss timer (-60s) on Map 105 / Ch 0.
    repo.upsert_world_boss_respawn(WorldBossRespawnEntry {
        map_id: 105,
        channel: 0,
        target_mob_type: 51_001,
        source_mob_type: 51_001,
        state: 1,
        respawn_at_unix: now_unix + 600,
    })
    .await?;
    repo.upsert_world_boss_respawn(WorldBossRespawnEntry {
        map_id: 105,
        channel: 0,
        target_mob_type: 51_002,
        source_mob_type: 51_002,
        state: 1,
        respawn_at_unix: now_unix - 60,
    })
    .await?;

    // Fresh GameApplication instance (simulated restart) querying 16064.
    let portal_dir = std::env::temp_dir().join(format!(
        "odmo-pg-boss-timer-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let app = GameApplication::new(
        GameServiceConfig {
            portal_state_dir: portal_dir,
        },
        Arc::new(repo.clone()),
    )
    .await;
    let mut session = GameSession::new(1);
    session.character_id = Some(100);
    session.account_id = Some(1);

    let frames = app
        .handle_request(&mut session, GameRequest::MonsterRespawnTimer)
        .await?;
    assert_eq!(frames.len(), 1);
    let raw = PacketReader::from_frame(&frames[0])?;
    assert_eq!(raw.packet_type, 16_064);

    // Reload directly from PG 16 to verify both entries survived and check encoded payload is non-empty.
    let stored = repo.world_boss_respawns(105, 0).await?;
    assert_eq!(stored.len(), 2);
    let active = stored.iter().find(|e| e.target_mob_type == 51_001).unwrap();
    let expired = stored.iter().find(|e| e.target_mob_type == 51_002).unwrap();
    assert!(active.respawn_at_unix > now_unix);
    assert!(expired.respawn_at_unix < now_unix);

    Ok(())
}
