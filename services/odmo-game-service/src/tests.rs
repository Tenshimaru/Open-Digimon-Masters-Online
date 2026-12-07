use super::*;
use odmo_application::character::CharacterRepository;
use odmo_application::game::{GameServiceConfig, GameSession};
use odmo_application::portal::PortalBridge;
use std::future::Future;

async fn socket_pair() -> anyhow::Result<(TcpStream, TcpStream)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let client = TcpStream::connect(listener.local_addr()?).await?;
    let (server, _) = listener.accept().await?;
    Ok((server, client))
}

struct GameFixture {
    root: std::path::PathBuf,
    app: GameApplication,
    bridge: PortalBridge,
    session: GameSession,
    broadcast: SessionBroadcast,
    map_id: i16,
    channel: u8,
    _receiver: mpsc::Receiver<Vec<u8>>,
}

impl GameFixture {
    async fn new() -> anyhow::Result<Self> {
        static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let root = std::env::temp_dir().join(format!(
            "odmo-game-io-{}-{nonce}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        ));
        let repo = Arc::new(odmo_persistence::JsonRepository::open_or_create(
            root.join("world.json"),
        )?);
        let bridge = PortalBridge::from_json(root.join("presence"))?;
        let character = repo.character_by_id(100).await?.expect("seeded character");
        bridge.upsert_map_presence(&character).await?;
        assert_eq!(
            bridge
                .load_map_presence(character.map_id, character.channel).await?
                .len(),
            1
        );
        let app = GameApplication::try_new(
            GameServiceConfig {
                portal_state_dir: root.join("presence"),
            },
            repo,
            bridge.clone(),
        ).await?;
        let mut session = GameSession::new(300);
        session.character_id = Some(character.id);
        session.account_id = Some(character.account_id);
        session.registered_map_presence = true;
        let broadcast = SessionBroadcast::new();
        let receiver = broadcast.register(character.id);
        odmo_application::BroadcastSink::update_location(
            &broadcast,
            character.id,
            character.map_id,
            character.channel,
        );
        Ok(Self {
            root,
            app,
            bridge,
            session,
            broadcast,
            map_id: character.map_id,
            channel: character.channel,
            _receiver: receiver,
        })
    }

    async fn assert_cleaned(&self) -> anyhow::Result<()> {
        assert!(!self.broadcast.senders.contains_key(&100));
        assert!(!self.broadcast.locations.contains_key(&100));
        assert!(
            self.bridge
                .load_map_presence(self.map_id, self.channel).await?
                .is_empty()
        );
        Ok(())
    }
}

impl Drop for GameFixture {
    fn drop(&mut self) {
        assert_eq!(self.root.parent(), Some(std::env::temp_dir().as_path()));
        assert!(
            self.root
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("odmo-game-io-")
        );
        std::fs::remove_dir_all(&self.root).expect("remove owned game I/O fixture");
    }
}

#[tokio::test]
async fn undersized_frame_lengths_return_errors_without_panicking() -> anyhow::Result<()> {
    for length in 0_u32..6 {
        let (mut server, mut client) = socket_pair().await?;
        let mut reader = FrameReader::default();
        client.write_all(&length.to_le_bytes()).await?;
        let frame =
            tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut server)).await?;
        assert!(
            frame.is_err(),
            "length {length} cannot contain a complete frame"
        );
    }
    Ok(())
}

#[tokio::test]
async fn initial_write_failure_still_cleans_session_state() -> anyhow::Result<()> {
    let mut fixture = GameFixture::new().await?;
    let (server, client) = socket_pair().await?;
    client.set_zero_linger()?;
    drop(client);
    server.readable().await?;
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        serve_client(
            server,
            &fixture.app,
            &mut fixture.session,
            &fixture.broadcast,
        ),
    )
    .await?;
    assert!(result.is_err());
    fixture.assert_cleaned().await?;
    Ok(())
}

#[tokio::test]
async fn reset_after_handshake_returns_the_read_error_and_cleans_state() -> anyhow::Result<()> {
    let mut fixture = GameFixture::new().await?;
    let (server, mut client) = socket_pair().await?;
    let peer = async move {
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        assert_eq!(PacketReader::from_frame(&greeting)?.packet_type, -1);
        client.set_zero_linger()?;
        Ok::<_, anyhow::Error>(())
    };
    let (result, peer) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            serve_client(
                server,
                &fixture.app,
                &mut fixture.session,
                &fixture.broadcast
            ),
            peer
        )
    })
    .await?;
    peer?;
    assert!(result.is_err());
    fixture.assert_cleaned().await?;
    Ok(())
}

#[tokio::test]
async fn orderly_eof_cleans_authenticated_state() -> anyhow::Result<()> {
    let mut fixture = GameFixture::new().await?;
    let (server, mut client) = socket_pair().await?;
    let peer = async move {
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        client.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    };
    let (result, peer) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            serve_client(
                server,
                &fixture.app,
                &mut fixture.session,
                &fixture.broadcast
            ),
            peer
        )
    })
    .await?;
    peer?;
    result?;
    fixture.assert_cleaned().await?;
    Ok(())
}

#[cfg(windows)]
#[tokio::test]
async fn cleanup_failures_propagate_with_and_without_a_socket_error() -> anyhow::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    for reset in [false, true] {
        let mut fixture = GameFixture::new().await?;
        let entries =
            std::fs::read_dir(fixture.root.join("presence"))?.collect::<Result<Vec<_>, _>>()?;
        assert_eq!(entries.len(), 1);
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(entries[0].path())?;
        let (server, mut client) = socket_pair().await?;
        let peer = async move {
            let mut greeting = [0_u8; 22];
            client.read_exact(&mut greeting).await?;
            if reset {
                client.set_zero_linger()?;
            } else {
                client.shutdown().await?;
            }
            Ok::<_, anyhow::Error>(())
        };
        let (result, peer) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(
                serve_client(
                    server,
                    &fixture.app,
                    &mut fixture.session,
                    &fixture.broadcast
                ),
                peer
            )
        })
        .await?;
        peer?;
        let error = result.unwrap_err();
        if reset {
            assert!(error.downcast_ref::<std::io::Error>().is_some());
            assert!(error.to_string().contains("disconnect cleanup also failed"));
        } else {
            assert!(matches!(
                error.downcast_ref::<GameFlowError>(),
                Some(GameFlowError::PortalBridge(_))
            ));
        }
        assert!(!fixture.broadcast.senders.contains_key(&100));
        assert!(!fixture.broadcast.locations.contains_key(&100));
        assert_eq!(
            fixture
                .bridge
                .load_map_presence(fixture.map_id, fixture.channel).await?
                .len(),
            1
        );
        drop(held);
    }
    Ok(())
}

#[tokio::test]
async fn partial_headers_and_payloads_are_invalid_data() -> anyhow::Result<()> {
    for partial in [vec![22, 0], vec![22, 0, 0, 0, 255, 255]] {
        let (mut server, mut client) = socket_pair().await?;
        let mut reader = FrameReader::default();
        client.write_all(&partial).await?;
        client.shutdown().await?;
        let error = tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut server))
            .await?
            .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    }
    Ok(())
}

#[tokio::test]
async fn valid_consecutive_frames_remain_byte_exact() -> anyhow::Result<()> {
    let (mut server, mut client) = socket_pair().await?;
    let mut greeting = vec![0_u8; 22];
    greeting[..4].copy_from_slice(&22_u32.to_le_bytes());
    greeting[4..6].copy_from_slice(&(-1_i16).to_le_bytes());
    greeting[18..].copy_from_slice(&(22_u32 ^ 0x2B4D1A3C).to_le_bytes());
    let expected = greeting.clone();
    let mut frame_reader = FrameReader::default();
    let sender = async move {
        for _ in 0..2 {
            client.write_all(&greeting[..3]).await?;
            client.write_all(&greeting[3..]).await?;
        }
        Ok::<_, std::io::Error>(())
    };
    let reader = async {
        for _ in 0..2 {
            let frame = frame_reader.read_frame(&mut server).await?;
            assert_eq!(frame, expected);
            assert_eq!(PacketReader::from_frame(&frame)?.packet_type, -1);
        }
        Ok::<_, anyhow::Error>(())
    };
    let (sent, received) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(sender, reader)
    })
    .await?;
    sent?;
    received?;
    Ok(())
}

#[tokio::test]
async fn cancelled_partial_reads_preserve_frame_bytes() -> anyhow::Result<()> {
    for prefix in [2, 9] {
        let (mut server, mut client) = socket_pair().await?;
        let mut reader = FrameReader::default();
        let mut greeting = vec![0_u8; 22];
        greeting[..4].copy_from_slice(&22_u32.to_le_bytes());
        greeting[4..6].copy_from_slice(&(-1_i16).to_le_bytes());
        greeting[18..].copy_from_slice(&(22_u32 ^ 0x2B4D1A3C).to_le_bytes());
        client.write_all(&greeting[..prefix]).await?;
        server.readable().await?;
        let mut pending = Box::pin(reader.read_frame(&mut server));
        std::future::poll_fn(|context| match pending.as_mut().poll(context) {
            std::task::Poll::Pending => std::task::Poll::Ready(()),
            std::task::Poll::Ready(_) => panic!("partial frame must remain pending"),
        })
        .await;
        drop(pending);
        assert_eq!(reader.received, prefix);
        client.write_all(&greeting[prefix..]).await?;
        let restored =
            tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut server)).await??;
        assert_eq!(restored, greeting);
        client.write_all(&greeting).await?;
        let next =
            tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut server)).await??;
        assert_eq!(next, greeting);
    }
    Ok(())
}

#[tokio::test]
async fn world_tick_scheduler_ticks_active_maps_and_shuts_down_cleanly() -> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    fixture.broadcast.locations.insert(100, (fixture.map_id, fixture.channel));
    assert_eq!(
        fixture.broadcast.active_map_channels(),
        vec![(fixture.map_id, fixture.channel)]
    );

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let handle = spawn_world_tick_task(
        fixture.app.clone(),
        Arc::new(fixture.broadcast.clone()),
        Duration::from_millis(20),
        shutdown_rx,
    );

    // Allow multiple periodic ticks to execute against the active map/channel without panicking.
    tokio::time::sleep(Duration::from_millis(65)).await;
    let _ = shutdown_tx.send(true);
    tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("world tick task should shut down promptly")?;
    Ok(())
}

#[tokio::test]
async fn four_concurrent_loopback_tcp_clients_frame_fragmented_packets_and_teardown_cleanly()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let initial_senders = fixture.broadcast.senders.len();
    let initial_locations = fixture.broadcast.locations.len();
    let mut handles = Vec::new();

    for client_idx in 0..4i16 {
        let app = fixture.app.clone();
        let broadcast = fixture.broadcast.clone();
        handles.push(tokio::spawn(async move {
            let (server, mut client) = socket_pair().await?;
            let mut session = odmo_application::game::GameSession::new(client_idx + 10);

            // Build a valid 16-byte handshake reply frame (opcode -2, checksum = 16 ^ 0x2B4D1A3C).
            let mut hs_reply = [0_u8; 16];
            hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
            hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
            hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

            let peer = async move {
                let mut greeting = [0_u8; 22];
                client.read_exact(&mut greeting).await?;
                assert_eq!(PacketReader::from_frame(&greeting)?.packet_type, -1);

                // Send fragmented bytes across 3 TCP writes, then shut down cleanly.
                client.write_all(&hs_reply[..3]).await?;
                client.write_all(&hs_reply[3..11]).await?;
                client.write_all(&hs_reply[11..]).await?;
                client.shutdown().await?;
                Ok::<_, anyhow::Error>(())
            };

            let (srv_res, peer_res) = tokio::time::timeout(Duration::from_secs(5), async {
                tokio::join!(serve_client(server, &app, &mut session, &broadcast), peer)
            })
            .await?;
            peer_res?;
            srv_res?;
            Ok::<_, anyhow::Error>(())
        }));
    }

    for handle in handles {
        handle.await??;
    }

    assert_eq!(fixture.broadcast.senders.len(), initial_senders);
    assert_eq!(fixture.broadcast.locations.len(), initial_locations);
    Ok(())
}

#[tokio::test]
async fn malformed_bad_checksum_and_oversized_frames_reject_without_disrupting_legitimate_clients()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let initial_senders = fixture.broadcast.senders.len();

    // (a) Bad checksum frame (16 bytes, wrong XOR mask 0xDEAD).
    let mut bad_checksum = [0_u8; 16];
    bad_checksum[..4].copy_from_slice(&16_u32.to_le_bytes());
    bad_checksum[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    bad_checksum[12..16].copy_from_slice(&(16_u32 ^ 0x0000_DEAD).to_le_bytes());

    // (b) Undersized length header (len = 4 < 10).
    let undersized = 4_u32.to_le_bytes();

    // (c) Oversized length header (len = 16 MiB > MAX_FRAME).
    let oversized = (16_u32 * 1024 * 1024).to_le_bytes();

    let bad_payloads: [Vec<u8>; 3] = [
        bad_checksum.to_vec(),
        undersized.to_vec(),
        oversized.to_vec(),
    ];

    let mut bad_handles = Vec::new();
    for (idx, payload) in bad_payloads.into_iter().enumerate() {
        let app = fixture.app.clone();
        let broadcast = fixture.broadcast.clone();
        bad_handles.push(tokio::spawn(async move {
            let (server, mut client) = socket_pair().await?;
            let mut session = odmo_application::game::GameSession::new(30 + idx as i16);
            let peer = async move {
                let mut greeting = [0_u8; 22];
                client.read_exact(&mut greeting).await?;
                let _ = client.write_all(&payload).await;
                let _ = client.shutdown().await;
                Ok::<_, anyhow::Error>(())
            };
            let (srv_res, peer_res) = tokio::time::timeout(Duration::from_secs(5), async {
                tokio::join!(serve_client(server, &app, &mut session, &broadcast), peer)
            })
            .await?;
            peer_res?;
            // Server must reject cleanly without panicking.
            let _ = srv_res;
            Ok::<_, anyhow::Error>(())
        }));
    }

    // Legitimate client running concurrently completes greeting + valid handshake reply cleanly.
    let legit_app = fixture.app.clone();
    let legit_broadcast = fixture.broadcast.clone();
    let legit_handle = tokio::spawn(async move {
        let (server, mut client) = socket_pair().await?;
        let mut session = odmo_application::game::GameSession::new(99);
        let mut hs_reply = [0_u8; 16];
        hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
        hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
        hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

        let peer = async move {
            let mut greeting = [0_u8; 22];
            client.read_exact(&mut greeting).await?;
            assert_eq!(PacketReader::from_frame(&greeting)?.packet_type, -1);
            client.write_all(&hs_reply).await?;
            client.shutdown().await?;
            Ok::<_, anyhow::Error>(())
        };
        let (srv_res, peer_res) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(
                serve_client(server, &legit_app, &mut session, &legit_broadcast),
                peer
            )
        })
        .await?;
        peer_res?;
        srv_res?;
        Ok::<_, anyhow::Error>(())
    });

    for h in bad_handles {
        h.await??;
    }
    legit_handle.await??;
    assert_eq!(fixture.broadcast.senders.len(), initial_senders);
    Ok(())
}

#[tokio::test]
async fn service_telemetry_tracks_ticks_frames_and_connection_lifecycle() -> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let tick_handle = spawn_world_tick_task(
        fixture.app.clone(),
        Arc::new(fixture.broadcast.clone()),
        Duration::from_millis(15),
        shutdown_rx,
    );

    tokio::time::sleep(Duration::from_millis(50)).await;
    let _ = shutdown_tx.send(true);
    tokio::time::timeout(Duration::from_secs(2), tick_handle).await??;

    // Run one loopback client sending 1 valid frame + 1 bad-checksum frame.
    let (server, mut client) = socket_pair().await?;
    let mut session = odmo_application::game::GameSession::new(77);
    let mut valid_hs = [0_u8; 16];
    valid_hs[..4].copy_from_slice(&16_u32.to_le_bytes());
    valid_hs[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    valid_hs[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut bad_csum = [0_u8; 16];
    bad_csum[..4].copy_from_slice(&16_u32.to_le_bytes());
    bad_csum[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    bad_csum[12..16].copy_from_slice(&(16_u32 ^ 0x0000_DEAD).to_le_bytes());

    let peer = async move {
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        client.write_all(&valid_hs).await?;
        client.write_all(&bad_csum).await?;
        client.shutdown().await?;
        Ok::<_, anyhow::Error>(())
    };
    let (srv_res, peer_res) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(
            serve_client(server, &fixture.app, &mut session, &fixture.broadcast),
            peer
        )
    })
    .await?;
    peer_res?;
    srv_res?;

    let (received, rejected, ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(ticks >= 1, "expected at least one world tick recorded");
    assert!(received >= 1, "expected at least one valid frame received");
    assert!(rejected >= 1, "expected bad-checksum frame to be counted as rejected");
    assert_eq!(active, 0, "active_connections must return to 0 after disconnect");
    Ok(())
}

#[tokio::test]
async fn accept_loop_cancels_cleanly_on_shutdown_signal_stops_world_tick_and_flushes_telemetry()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (tick_shutdown_tx, tick_shutdown_rx) = tokio::sync::watch::channel(false);
    let tick_handle = spawn_world_tick_task(
        fixture.app.clone(),
        Arc::new(fixture.broadcast.clone()),
        Duration::from_millis(15),
        tick_shutdown_rx,
    );

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let (accepted_tx, accepted_rx) = tokio::sync::oneshot::channel::<()>();
    let mut accepted_tx = Some(accepted_tx);

    let loop_broadcast = fixture.broadcast.clone();
    let server_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |_socket, _addr| {
                let _guard = loop_broadcast.telemetry.track_connection();
                loop_broadcast.telemetry.record_frame_received();
                if let Some(tx) = accepted_tx.take() {
                    let _ = tx.send(());
                }
            },
        )
        .await
    });

    let client = TcpStream::connect(addr).await?;
    accepted_rx.await.expect("game connection accepted");
    drop(client);
    tokio::time::sleep(Duration::from_millis(35)).await;

    let _ = shutdown_tx.send(());
    server_task.await??;

    let _ = tick_shutdown_tx.send(true);
    tokio::time::timeout(Duration::from_secs(2), tick_handle)
        .await
        .expect("world tick task should stop promptly")?;

    let (received, rejected, ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert_eq!(received, 1);
    assert_eq!(rejected, 0);
    assert!(ticks >= 1, "expected at least one world tick before shutdown");
    assert_eq!(active, 0);
    Ok(())
}

#[tokio::test]
async fn startup_runtime_catalog_dir_loader_handles_valid_corrupt_and_missing_dirs()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let base_dir = std::env::temp_dir().join(format!(
        "odmo-game-svc-catalogs-{}",
        std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));

    // 1. Missing optional catalog directory starts cleanly with defaults.
    let missing_dir = base_dir.join("does_not_exist");
    let _default_app =
        apply_runtime_catalogs(fixture.app.clone(), Some(&missing_dir), None, None, None)?;

    // 2. Valid catalog directory loads all 3 catalogs cleanly.
    let valid_dir = base_dir.join("valid");
    std::fs::create_dir_all(&valid_dir)?;
    std::fs::write(
        valid_dir.join("map_list.json"),
        r#"[{"map_id": 3, "name": "Yokohama"}, {"map_id": 105, "name": "DATS"}]"#,
    )?;
    std::fs::write(
        valid_dir.join("portals.json"),
        r#"[{"id": 3098, "is_local": false, "destination_map_id": 105, "destination_x": 14000, "destination_y": 15000}]"#,
    )?;
    std::fs::write(
        valid_dir.join("quests.json"),
        r#"[{"quest_id": 4998, "reward_exp": 150, "reward_bits": 500, "reward_items": []}]"#,
    )?;
    let _loaded_app =
        apply_runtime_catalogs(fixture.app.clone(), Some(&valid_dir), None, None, None)?;

    // 3. Corrupted JSON in any of the 3 catalog files returns an explicit descriptive Err.
    for (bad_file, expected_fragment) in [
        ("map_list.json", "invalid MapList catalog JSON"),
        ("portals.json", "invalid portal catalog JSON"),
        ("quests.json", "invalid quest catalog JSON"),
    ] {
        let corrupt_dir = base_dir.join(format!("corrupt-{bad_file}"));
        std::fs::create_dir_all(&corrupt_dir)?;
        std::fs::write(corrupt_dir.join(bad_file), "{not valid json")?;
        let err = apply_runtime_catalogs(fixture.app.clone(), Some(&corrupt_dir), None, None, None)
            .err()
            .expect("corrupted catalog JSON must fail");
        assert!(
            err.to_string().contains(expected_fragment),
            "unexpected error for {bad_file}: {err}"
        );
    }

    let _ = std::fs::remove_dir_all(&base_dir);
    Ok(())
}

#[tokio::test]
async fn eight_concurrent_loopback_clients_handshake_mixed_frames_and_shutdown_cleanly()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let initial_senders = fixture.broadcast.senders.len();
    let initial_locations = fixture.broadcast.locations.len();
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_hs = Arc::new(std::sync::atomic::AtomicI16::new(200));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let hs = next_hs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = odmo_application::game::GameSession::new(hs);
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut valid_hs = [0_u8; 16];
    valid_hs[..4].copy_from_slice(&16_u32.to_le_bytes());
    valid_hs[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    valid_hs[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut bad_csum = [0_u8; 16];
    bad_csum[..4].copy_from_slice(&16_u32.to_le_bytes());
    bad_csum[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    bad_csum[12..16].copy_from_slice(&(16_u32 ^ 0x0000_DEAD).to_le_bytes());

    let mut clients = Vec::with_capacity(8);
    for idx in 0..8usize {
        clients.push(tokio::spawn(async move {
            let mut stream = TcpStream::connect(addr).await?;
            let mut greeting = [0_u8; 22];
            stream.read_exact(&mut greeting).await?;
            assert_eq!(PacketReader::from_frame(&greeting)?.packet_type, -1);

            stream.write_all(&valid_hs).await?;
            if idx % 2 == 0 {
                stream.write_all(&bad_csum).await?;
            }
            stream.shutdown().await?;
            Ok::<_, anyhow::Error>(())
        }));
    }

    for client in clients {
        tokio::time::timeout(Duration::from_secs(5), client)
            .await
            .expect("client task timed out")??;
    }

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;

    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 8, "expected all 8 connections accepted");
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 8, "expected >= 8 valid frames, got {received}");
    assert!(rejected >= 4, "expected >= 4 rejected frames, got {rejected}");
    assert_eq!(active, 0, "expected 0 active connections after teardown");
    assert_eq!(fixture.broadcast.senders.len(), initial_senders);
    assert_eq!(fixture.broadcast.locations.len(), initial_locations);
    Ok(())
}

#[tokio::test]
async fn full_lifecycle_authenticated_loopback_session_handles_gameplay_request_and_cleans_up()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handle: Arc<std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(None));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handle = server_handle.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = loop_session
                    .lock()
                    .expect("session lock")
                    .take()
                    .expect("single session");
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                *loop_handle.lock().expect("handle lock") = Some(handle);
            },
        )
        .await
    });

    let mut client = TcpStream::connect(addr).await?;

    // 1. Read 22-byte modern server greeting (opcode -1).
    let mut greeting = [0_u8; 22];
    client.read_exact(&mut greeting).await?;
    assert_eq!(PacketReader::from_frame(&greeting)?.packet_type, -1);

    // 2. Send 16-byte client handshake reply (opcode -2).
    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());
    client.write_all(&hs_reply).await?;

    // 3. Send authenticated ChannelInfo request (opcode 1713) and verify S2C framed reply.
    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());
    client.write_all(&channel_req).await?;

    let mut reply_reader = FrameReader::default();
    let reply_frame =
        tokio::time::timeout(Duration::from_secs(5), reply_reader.read_frame(&mut client))
            .await
            .expect("S2C ChannelInfo reply timed out")?;
    let parsed_reply = PacketReader::from_frame(&reply_frame)?;
    assert_eq!(parsed_reply.packet_type, 1006);

    // 4. Clean disconnect + graceful accept-loop shutdown + telemetry & state verification.
    client.shutdown().await?;
    drop(client);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handle = server_handle.lock().expect("handle lock").take();
    if let Some(handle) = handle {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 2, "expected >= 2 valid frames, got {received}");
    assert_eq!(rejected, 0, "expected 0 rejected frames");
    assert_eq!(active, 0, "expected 0 active connections after disconnect");
    fixture.assert_cleaned().await?;
    Ok(())
}

#[tokio::test]
async fn pipelined_coalesced_tcp_requests_yield_all_three_s2c_replies_and_clean_teardown()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handle: Arc<std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(None));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handle = server_handle.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = loop_session
                    .lock()
                    .expect("session lock")
                    .take()
                    .expect("single session");
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                *loop_handle.lock().expect("handle lock") = Some(handle);
            },
        )
        .await
    });

    let mut client = TcpStream::connect(addr).await?;

    // 1. Read 22-byte modern server greeting (opcode -1) and send 16-byte handshake (-2).
    let mut greeting = [0_u8; 22];
    client.read_exact(&mut greeting).await?;
    assert_eq!(PacketReader::from_frame(&greeting)?.packet_type, -1);

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());
    client.write_all(&hs_reply).await?;

    // 2. Coalesce 3 valid ChannelInfo (1713) frames into a single TCP write_all call.
    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());
    let mut pipelined = Vec::with_capacity(30);
    for _ in 0..3 {
        pipelined.extend_from_slice(&channel_req);
    }
    client.write_all(&pipelined).await?;

    // 3. Verify all 3 S2C framed replies arrive intact with valid checksums.
    let mut reply_reader = FrameReader::default();
    for _ in 0..3 {
        let reply_frame =
            tokio::time::timeout(Duration::from_secs(5), reply_reader.read_frame(&mut client))
                .await
                .expect("pipelined S2C reply timed out")?;
        let parsed = PacketReader::from_frame(&reply_frame)?;
        assert_eq!(parsed.packet_type, 1006);
    }

    // 4. Clean disconnect, graceful shutdown, and telemetry verification.
    client.shutdown().await?;
    drop(client);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handle = server_handle.lock().expect("handle lock").take();
    if let Some(handle) = handle {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 4, "expected >= 4 valid frames, got {received}");
    assert_eq!(rejected, 0, "expected 0 rejected frames");
    assert_eq!(active, 0, "expected 0 active connections after disconnect");
    fixture.assert_cleaned().await?;
    Ok(())
}

#[tokio::test]
async fn fragmented_chunked_tcp_request_reassembles_cleanly_and_returns_valid_s2c_reply()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handle: Arc<std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(None));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handle = server_handle.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = loop_session
                    .lock()
                    .expect("session lock")
                    .take()
                    .expect("single session");
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                *loop_handle.lock().expect("handle lock") = Some(handle);
            },
        )
        .await
    });

    let mut client = TcpStream::connect(addr).await?;
    client.set_nodelay(true)?;

    // 1. Read 22-byte modern server greeting (-1) and send 16-byte handshake (-2).
    let mut greeting = [0_u8; 22];
    client.read_exact(&mut greeting).await?;
    assert_eq!(PacketReader::from_frame(&greeting)?.packet_type, -1);

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());
    client.write_all(&hs_reply).await?;

    // 2. Send a valid 10-byte ChannelInfo (1713) frame fragmented across 1-3 byte TCP chunks.
    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());
    for chunk in [&channel_req[0..1], &channel_req[1..3], &channel_req[3..6], &channel_req[6..8], &channel_req[8..10]] {
        client.write_all(chunk).await?;
        client.flush().await?;
        tokio::time::sleep(Duration::from_millis(2)).await;
    }

    // 3. Verify the reassembled request yields a valid S2C AvailableChannelsPacket (1006).
    let mut reply_reader = FrameReader::default();
    let reply_frame =
        tokio::time::timeout(Duration::from_secs(5), reply_reader.read_frame(&mut client))
            .await
            .expect("fragmented S2C reply timed out")?;
    let parsed = PacketReader::from_frame(&reply_frame)?;
    assert_eq!(parsed.packet_type, 1006);

    // 4. Clean disconnect, graceful shutdown, and telemetry verification.
    client.shutdown().await?;
    drop(client);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handle = server_handle.lock().expect("handle lock").take();
    if let Some(handle) = handle {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 2, "expected >= 2 valid frames, got {received}");
    assert_eq!(rejected, 0, "expected 0 rejected frames");
    assert_eq!(active, 0, "expected 0 active connections after disconnect");
    fixture.assert_cleaned().await?;
    Ok(())
}

#[tokio::test]
async fn rogue_zero_and_u32_max_headers_reject_without_disrupting_sibling_client()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = if idx == 2 {
                    loop_session
                        .lock()
                        .expect("session lock")
                        .take()
                        .expect("healthy session")
                } else {
                    odmo_application::game::GameSession::new(300 + idx as i16)
                };
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    // Two rogue clients send length=0 and length=u32::MAX after handshake.
    for bad_len in [0_u32, u32::MAX] {
        let mut rogue = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        rogue.read_exact(&mut greeting).await?;
        rogue.write_all(&hs_reply).await?;
        rogue.write_all(&bad_len.to_le_bytes()).await?;
        rogue.shutdown().await?;
    }

    // Healthy sibling client completes ChannelInfo (1713 -> 1006) cleanly on the same accept loop.
    let mut healthy = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    healthy.read_exact(&mut greeting).await?;
    healthy.write_all(&hs_reply).await?;
    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());
    healthy.write_all(&channel_req).await?;
    let mut reply_reader = FrameReader::default();
    let reply = tokio::time::timeout(
        Duration::from_secs(5),
        reply_reader.read_frame(&mut healthy),
    )
    .await
    .expect("healthy sibling reply timed out")?;
    assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1006);
    healthy.shutdown().await?;
    drop(healthy);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 3);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, _rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 2);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}

#[tokio::test]
async fn abrupt_mid_frame_eof_isolates_without_disrupting_sibling_client() -> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = if idx == 2 {
                    loop_session
                        .lock()
                        .expect("session lock")
                        .take()
                        .expect("healthy session")
                } else {
                    odmo_application::game::GameSession::new(310 + idx as i16)
                };
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    // Rogue 1: partial 3-byte frame header followed by abrupt socket drop.
    // Rogue 2: 32-byte frame header + opcode + 4 payload bytes followed by abrupt socket drop.
    let mut truncated_payload = Vec::with_capacity(10);
    truncated_payload.extend_from_slice(&32_u32.to_le_bytes());
    truncated_payload.extend_from_slice(&1713_i16.to_le_bytes());
    truncated_payload.extend_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD]);

    for partial in [&[0x10_u8, 0x00, 0x00][..], truncated_payload.as_slice()] {
        let mut rogue = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        rogue.read_exact(&mut greeting).await?;
        rogue.write_all(&hs_reply).await?;
        rogue.write_all(partial).await?;
        drop(rogue);
    }

    // Healthy sibling client completes ChannelInfo (1713 -> 1006) cleanly on the same accept loop.
    let mut healthy = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    healthy.read_exact(&mut greeting).await?;
    healthy.write_all(&hs_reply).await?;
    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());
    healthy.write_all(&channel_req).await?;
    let mut reply_reader = FrameReader::default();
    let reply = tokio::time::timeout(
        Duration::from_secs(5),
        reply_reader.read_frame(&mut healthy),
    )
    .await
    .expect("healthy sibling reply timed out")?;
    assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1006);
    healthy.shutdown().await?;
    drop(healthy);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 3);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, _rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 2);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn bad_checksum_and_wrong_opcode_handshake_isolate_without_disrupting_sibling_client()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = if idx == 2 {
                    loop_session
                        .lock()
                        .expect("session lock")
                        .take()
                        .expect("healthy session")
                } else {
                    odmo_application::game::GameSession::new(320 + idx as i16)
                };
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    // Rogue 1: handshake reply (-2) with corrupted checksum.
    let mut bad_checksum_hs = [0_u8; 16];
    bad_checksum_hs[..4].copy_from_slice(&16_u32.to_le_bytes());
    bad_checksum_hs[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    bad_checksum_hs[12..16].copy_from_slice(&((16_u32 ^ 0x2B4D1A3C) ^ 1).to_le_bytes());

    // Rogue 2: valid-checksum ChannelInfo (1713) sent instead of handshake (-2).
    let mut wrong_opcode_hs = [0_u8; 10];
    wrong_opcode_hs[..4].copy_from_slice(&10_u32.to_le_bytes());
    wrong_opcode_hs[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    wrong_opcode_hs[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    for bad_frame in [bad_checksum_hs.as_slice(), wrong_opcode_hs.as_slice()] {
        let mut rogue = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        rogue.read_exact(&mut greeting).await?;
        rogue.write_all(bad_frame).await?;
        rogue.shutdown().await?;
    }

    // Healthy sibling client completes handshake (-2) + ChannelInfo (1713 -> 1006) cleanly.
    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut healthy = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    healthy.read_exact(&mut greeting).await?;
    healthy.write_all(&hs_reply).await?;
    healthy.write_all(&wrong_opcode_hs).await?;
    let mut reply_reader = FrameReader::default();
    let reply = tokio::time::timeout(
        Duration::from_secs(5),
        reply_reader.read_frame(&mut healthy),
    )
    .await
    .expect("healthy sibling reply timed out")?;
    assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1006);
    healthy.shutdown().await?;
    drop(healthy);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 3);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, _rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 2);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn graceful_shutdown_under_active_idle_connections_terminates_cleanly() -> anyhow::Result<()>
{
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = if idx == 0 {
                    loop_session
                        .lock()
                        .expect("session lock")
                        .take()
                        .expect("fixture session")
                } else {
                    odmo_application::game::GameSession::new(330 + idx as i16)
                };
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    // 3 clients complete handshake and stay open/idle.
    let mut idle_clients = Vec::with_capacity(3);
    for _ in 0..3 {
        let mut client = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        client.write_all(&hs_reply).await?;
        idle_clients.push(client);
    }

    // Trigger graceful shutdown while all 3 idle sockets remain open.
    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop hung under idle connections")??;

    // Disconnect all idle clients and verify session tasks & active_connections drain cleanly.
    drop(idle_clients);
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 3);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (_received, _rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn two_player_concurrent_loopback_partial_disconnect_preserves_remaining_client()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let base_session = fixture.session.clone();
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = base_session.clone();
                if idx > 0 {
                    session.handshake_seed = 340 + idx as i16;
                }
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    // Connect both authenticated clients and complete handshake + ChannelInfo (1713 -> 1006).
    let mut client1 = TcpStream::connect(addr).await?;
    let mut greeting1 = [0_u8; 22];
    client1.read_exact(&mut greeting1).await?;
    client1.write_all(&hs_reply).await?;
    client1.write_all(&channel_req).await?;
    let mut reader1 = FrameReader::default();
    let reply1 = tokio::time::timeout(Duration::from_secs(5), reader1.read_frame(&mut client1))
        .await
        .expect("client1 initial reply timed out")?;
    assert_eq!(PacketReader::from_frame(&reply1)?.packet_type, 1006);

    let mut client2 = TcpStream::connect(addr).await?;
    let mut greeting2 = [0_u8; 22];
    client2.read_exact(&mut greeting2).await?;
    client2.write_all(&hs_reply).await?;
    client2.write_all(&channel_req).await?;
    let mut reader2 = FrameReader::default();
    let reply2 = tokio::time::timeout(Duration::from_secs(5), reader2.read_frame(&mut client2))
        .await
        .expect("client2 initial reply timed out")?;
    assert_eq!(PacketReader::from_frame(&reply2)?.packet_type, 1006);

    let (_, _, _, active_both) = fixture.broadcast.telemetry.snapshot();
    assert_eq!(active_both, 2);

    // Disconnect Client 1 and wait for its server task to drain cleanly (active: 2 -> 1).
    client1.shutdown().await?;
    drop(client1);
    let handle1 = {
        let mut guard = server_handles.lock().expect("handles lock");
        assert_eq!(guard.len(), 2);
        guard.remove(0)
    };
    tokio::time::timeout(Duration::from_secs(5), handle1)
        .await
        .expect("client1 session task timed out")?;
    let (_, _, _, active_after_first) = fixture.broadcast.telemetry.snapshot();
    assert_eq!(active_after_first, 1);

    // Client 2 remains connected and completes another ChannelInfo (1713 -> 1006) with valid checksum.
    client2.write_all(&channel_req).await?;
    let reply2_again =
        tokio::time::timeout(Duration::from_secs(5), reader2.read_frame(&mut client2))
            .await
            .expect("client2 follow-up reply timed out")?;
    assert_eq!(PacketReader::from_frame(&reply2_again)?.packet_type, 1006);

    // Disconnect Client 2 and verify graceful shutdown + state purge.
    client2.shutdown().await?;
    drop(client2);
    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let remaining = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(remaining.len(), 1);
    for handle in remaining {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("client2 session task timed out")?;
    }

    let (received, rejected, _ticks, active_final) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 5, "expected >= 5 valid frames, got {received}");
    assert_eq!(rejected, 0);
    assert_eq!(active_final, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn sixteen_client_two_wave_burst_tracks_telemetry_and_shuts_down_cleanly()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let base_session = fixture.session.clone();
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = base_session.clone();
                session.handshake_seed = 400 + idx as i16;
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    // Two consecutive waves of 8 concurrent clients (16 total sessions).
    for _wave in 0..2 {
        let mut client_tasks = Vec::with_capacity(8);
        for _ in 0..8 {
            client_tasks.push(tokio::spawn(async move {
                let mut client = TcpStream::connect(addr).await?;
                let mut greeting = [0_u8; 22];
                client.read_exact(&mut greeting).await?;

                let mut hs_reply = [0_u8; 16];
                hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
                hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
                hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());
                client.write_all(&hs_reply).await?;

                let mut channel_req = [0_u8; 10];
                channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
                channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
                channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());
                client.write_all(&channel_req).await?;

                let mut reader = FrameReader::default();
                let reply =
                    tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut client))
                        .await
                        .expect("wave client reply timed out")?;
                assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1006);
                client.shutdown().await?;
                Ok::<(), anyhow::Error>(())
            }));
        }
        for task in client_tasks {
            task.await??;
        }
    }

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 16);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 32, "expected >= 32 valid frames, got {received}");
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn unknown_opcode_post_handshake_isolates_without_disrupting_sibling_client()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = if idx == 1 {
                    loop_session
                        .lock()
                        .expect("session lock")
                        .take()
                        .expect("healthy session")
                } else {
                    odmo_application::game::GameSession::new(450 + idx as i16)
                };
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    // Client 1 sends valid-checksum unmapped opcode 29999 after handshake.
    let mut unknown_req = [0_u8; 10];
    unknown_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    unknown_req[4..6].copy_from_slice(&29999_i16.to_le_bytes());
    unknown_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut rogue = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    rogue.read_exact(&mut greeting).await?;
    rogue.write_all(&hs_reply).await?;
    rogue.write_all(&unknown_req).await?;
    rogue.shutdown().await?;
    drop(rogue);

    // Healthy sibling client completes ChannelInfo (1713 -> 1006) cleanly.
    let mut healthy = TcpStream::connect(addr).await?;
    healthy.read_exact(&mut greeting).await?;
    healthy.write_all(&hs_reply).await?;
    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());
    healthy.write_all(&channel_req).await?;
    let mut reply_reader = FrameReader::default();
    let reply = tokio::time::timeout(
        Duration::from_secs(5),
        reply_reader.read_frame(&mut healthy),
    )
    .await
    .expect("healthy sibling reply timed out")?;
    assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1006);
    healthy.shutdown().await?;
    drop(healthy);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 2);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, _rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 3);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn post_shutdown_listener_drop_refuses_connect_and_releases_port() -> anyhow::Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();

    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            |_socket, _peer_addr| {},
        )
        .await
    });

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;

    assert!(
        TcpStream::connect(addr).await.is_err(),
        "connect should be refused after listener drop"
    );
    let rebound = TcpListener::bind(addr).await?;
    assert_eq!(rebound.local_addr()?, addr);
    drop(rebound);
    Ok(())
}


#[tokio::test]
async fn rapid_sequential_reconnect_cycles_reset_state_and_drain_cleanly() -> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let base_session = fixture.session.clone();
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = base_session.clone();
                session.handshake_seed = 500 + idx as i16;
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    for _cycle in 0..5 {
        let mut client = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        client.write_all(&hs_reply).await?;
        client.write_all(&channel_req).await?;
        let mut reader = FrameReader::default();
        let reply = tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut client))
            .await
            .expect("reconnect cycle reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1006);
        client.shutdown().await?;
        drop(client);
    }

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 5);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 10, "expected >= 10 valid frames, got {received}");
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn empty_payload_for_payload_opcode_isolates_without_disrupting_sibling_client()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = if idx == 1 {
                    loop_session
                        .lock()
                        .expect("session lock")
                        .take()
                        .expect("healthy session")
                } else {
                    odmo_application::game::GameSession::new(550 + idx as i16)
                };
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    // Rogue client sends valid-checksum 10-byte empty-payload WarpGate (1703) frame.
    let mut empty_warp = [0_u8; 10];
    empty_warp[..4].copy_from_slice(&10_u32.to_le_bytes());
    empty_warp[4..6].copy_from_slice(&1703_i16.to_le_bytes());
    empty_warp[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut rogue = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    rogue.read_exact(&mut greeting).await?;
    rogue.write_all(&hs_reply).await?;
    rogue.write_all(&empty_warp).await?;
    rogue.shutdown().await?;
    drop(rogue);

    // Healthy sibling client completes ChannelInfo (1713 -> 1006) cleanly.
    let mut healthy = TcpStream::connect(addr).await?;
    healthy.read_exact(&mut greeting).await?;
    healthy.write_all(&hs_reply).await?;
    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());
    healthy.write_all(&channel_req).await?;
    let mut reply_reader = FrameReader::default();
    let reply = tokio::time::timeout(
        Duration::from_secs(5),
        reply_reader.read_frame(&mut healthy),
    )
    .await
    .expect("healthy sibling reply timed out")?;
    assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1006);
    healthy.shutdown().await?;
    drop(healthy);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 2);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, _rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 3);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn valid_frame_followed_by_bad_checksum_isolates_without_disrupting_sibling_client()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let base_session = fixture.session.clone();
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = base_session.clone();
                session.handshake_seed = 600 + idx as i16;
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut bad_trailing = channel_req;
    bad_trailing[6..10].copy_from_slice(&((10_u32 ^ 0x2B4D1A3C) ^ 1).to_le_bytes());

    let mut coalesced = Vec::with_capacity(20);
    coalesced.extend_from_slice(&channel_req);
    coalesced.extend_from_slice(&bad_trailing);

    let mut rogue = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    rogue.read_exact(&mut greeting).await?;
    rogue.write_all(&hs_reply).await?;
    rogue.write_all(&coalesced).await?;
    let mut rogue_reader = FrameReader::default();
    let first_reply = tokio::time::timeout(
        Duration::from_secs(5),
        rogue_reader.read_frame(&mut rogue),
    )
    .await
    .expect("first valid reply timed out")?;
    assert_eq!(PacketReader::from_frame(&first_reply)?.packet_type, 1006);
    rogue.shutdown().await?;
    drop(rogue);

    let mut healthy = TcpStream::connect(addr).await?;
    healthy.read_exact(&mut greeting).await?;
    healthy.write_all(&hs_reply).await?;
    healthy.write_all(&channel_req).await?;
    let mut reply_reader = FrameReader::default();
    let reply = tokio::time::timeout(
        Duration::from_secs(5),
        reply_reader.read_frame(&mut healthy),
    )
    .await
    .expect("healthy sibling reply timed out")?;
    assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1006);
    healthy.shutdown().await?;
    drop(healthy);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 2);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 4);
    assert!(rejected >= 1, "expected >= 1 rejected frame, got {rejected}");
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn immediate_pre_greeting_disconnect_drains_without_disrupting_sibling_client()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = if idx == 4 {
                    loop_session
                        .lock()
                        .expect("session lock")
                        .take()
                        .expect("healthy session")
                } else {
                    odmo_application::game::GameSession::new(650 + idx as i16)
                };
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    // 4 clients connect and immediately drop without reading greeting or sending bytes.
    for _ in 0..4 {
        let client = TcpStream::connect(addr).await?;
        drop(client);
    }

    // Healthy sibling completes handshake + ChannelInfo (1713 -> 1006) cleanly.
    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut healthy = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    healthy.read_exact(&mut greeting).await?;
    healthy.write_all(&hs_reply).await?;
    healthy.write_all(&channel_req).await?;
    let mut reply_reader = FrameReader::default();
    let reply = tokio::time::timeout(
        Duration::from_secs(5),
        reply_reader.read_frame(&mut healthy),
    )
    .await
    .expect("healthy sibling reply timed out")?;
    assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1006);
    healthy.shutdown().await?;
    drop(healthy);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 5);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, _rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 2);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn legacy_16bit_frame_rejects_without_disrupting_modern_sibling_client() -> anyhow::Result<()>
{
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = if idx == 1 {
                    loop_session
                        .lock()
                        .expect("session lock")
                        .take()
                        .expect("healthy session")
                } else {
                    odmo_application::game::GameSession::new(700 + idx as i16)
                };
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    // Rogue client sends a legacy 16-bit frame: [u16 len=6][i16 opcode=1713][u16 len^6716].
    let mut legacy_frame = [0_u8; 6];
    legacy_frame[..2].copy_from_slice(&6_u16.to_le_bytes());
    legacy_frame[2..4].copy_from_slice(&1713_i16.to_le_bytes());
    legacy_frame[4..6].copy_from_slice(&(6_u16 ^ 6716_u16).to_le_bytes());

    let mut rogue = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    rogue.read_exact(&mut greeting).await?;
    rogue.write_all(&hs_reply).await?;
    rogue.write_all(&legacy_frame).await?;
    rogue.shutdown().await?;
    drop(rogue);

    // Modern 32-bit sibling client completes ChannelInfo (1713 -> 1006) cleanly.
    let mut healthy = TcpStream::connect(addr).await?;
    healthy.read_exact(&mut greeting).await?;
    healthy.write_all(&hs_reply).await?;
    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());
    healthy.write_all(&channel_req).await?;
    let mut reply_reader = FrameReader::default();
    let reply = tokio::time::timeout(
        Duration::from_secs(5),
        reply_reader.read_frame(&mut healthy),
    )
    .await
    .expect("healthy sibling reply timed out")?;
    assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1006);
    healthy.shutdown().await?;
    drop(healthy);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 2);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, _rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 2);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn duplicate_post_auth_handshake_isolates_without_disrupting_sibling_client()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = if idx == 1 {
                    loop_session
                        .lock()
                        .expect("session lock")
                        .take()
                        .expect("healthy session")
                } else {
                    odmo_application::game::GameSession::new(750 + idx as i16)
                };
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    // Client 1 completes handshake (-2) and sends a duplicate (-2) handshake frame.
    let mut rogue = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    rogue.read_exact(&mut greeting).await?;
    rogue.write_all(&hs_reply).await?;
    rogue.write_all(&hs_reply).await?;
    rogue.shutdown().await?;
    drop(rogue);

    // Healthy sibling client completes handshake + ChannelInfo (1713 -> 1006) cleanly.
    let mut healthy = TcpStream::connect(addr).await?;
    healthy.read_exact(&mut greeting).await?;
    healthy.write_all(&hs_reply).await?;
    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());
    healthy.write_all(&channel_req).await?;
    let mut reply_reader = FrameReader::default();
    let reply = tokio::time::timeout(
        Duration::from_secs(5),
        reply_reader.read_frame(&mut healthy),
    )
    .await
    .expect("healthy sibling reply timed out")?;
    assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1006);
    healthy.shutdown().await?;
    drop(healthy);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 2);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, _rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 3);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn keep_connection_heartbeats_preserve_session_and_follow_up_request() -> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = loop_session
                    .lock()
                    .expect("session lock")
                    .take()
                    .expect("fixture session");
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut keep_alive = [0_u8; 10];
    keep_alive[..4].copy_from_slice(&10_u32.to_le_bytes());
    keep_alive[4..6].copy_from_slice(&(-3_i16).to_le_bytes());
    keep_alive[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut client = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    client.read_exact(&mut greeting).await?;
    client.write_all(&hs_reply).await?;
    for _ in 0..3 {
        client.write_all(&keep_alive).await?;
    }
    client.write_all(&channel_req).await?;

    let mut reply_reader = FrameReader::default();
    let reply = tokio::time::timeout(
        Duration::from_secs(5),
        reply_reader.read_frame(&mut client),
    )
    .await
    .expect("post-heartbeat reply timed out")?;
    assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1006);
    client.shutdown().await?;
    drop(client);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 1);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 5, "expected >= 5 valid frames, got {received}");
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn interleaved_coalesced_heartbeats_and_requests_yield_both_s2c_replies()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = loop_session
                    .lock()
                    .expect("session lock")
                    .take()
                    .expect("fixture session");
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut keep_alive = [0_u8; 10];
    keep_alive[..4].copy_from_slice(&10_u32.to_le_bytes());
    keep_alive[4..6].copy_from_slice(&(-3_i16).to_le_bytes());
    keep_alive[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut burst = Vec::with_capacity(40);
    burst.extend_from_slice(&keep_alive);
    burst.extend_from_slice(&channel_req);
    burst.extend_from_slice(&keep_alive);
    burst.extend_from_slice(&channel_req);

    let mut client = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    client.read_exact(&mut greeting).await?;
    client.write_all(&hs_reply).await?;
    client.write_all(&burst).await?;

    let mut reply_reader = FrameReader::default();
    for _ in 0..2 {
        let reply = tokio::time::timeout(
            Duration::from_secs(5),
            reply_reader.read_frame(&mut client),
        )
        .await
        .expect("interleaved burst reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1006);
    }
    client.shutdown().await?;
    drop(client);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 1);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 5, "expected >= 5 valid frames, got {received}");
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn four_profile_mixed_workload_isolates_rogue_and_serves_all_healthy_clients()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let base_session = fixture.session.clone();
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = base_session.clone();
                session.handshake_seed = 800 + idx as i16;
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut keep_alive = [0_u8; 10];
    keep_alive[..4].copy_from_slice(&10_u32.to_le_bytes());
    keep_alive[4..6].copy_from_slice(&(-3_i16).to_le_bytes());
    keep_alive[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut bad_frame = channel_req;
    bad_frame[6..10].copy_from_slice(&((10_u32 ^ 0x2B4D1A3C) ^ 1).to_le_bytes());

    let task_a = tokio::spawn(async move {
        let mut c = TcpStream::connect(addr).await?;
        let mut g = [0_u8; 22];
        c.read_exact(&mut g).await?;
        c.write_all(&hs_reply).await?;
        let mut burst = Vec::with_capacity(20);
        burst.extend_from_slice(&channel_req);
        burst.extend_from_slice(&channel_req);
        c.write_all(&burst).await?;
        let mut reader = FrameReader::default();
        for _ in 0..2 {
            let r = tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut c))
                .await
                .expect("client A reply timed out")?;
            assert_eq!(PacketReader::from_frame(&r)?.packet_type, 1006);
        }
        c.shutdown().await?;
        Ok::<(), anyhow::Error>(())
    });

    let task_b = tokio::spawn(async move {
        let mut c = TcpStream::connect(addr).await?;
        let mut g = [0_u8; 22];
        c.read_exact(&mut g).await?;
        c.write_all(&hs_reply).await?;
        for chunk in channel_req.chunks(2) {
            c.write_all(chunk).await?;
        }
        let mut reader = FrameReader::default();
        let r = tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut c))
            .await
            .expect("client B reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r)?.packet_type, 1006);
        c.shutdown().await?;
        Ok::<(), anyhow::Error>(())
    });

    let task_c = tokio::spawn(async move {
        let mut c = TcpStream::connect(addr).await?;
        let mut g = [0_u8; 22];
        c.read_exact(&mut g).await?;
        c.write_all(&hs_reply).await?;
        c.write_all(&keep_alive).await?;
        c.write_all(&channel_req).await?;
        let mut reader = FrameReader::default();
        let r = tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut c))
            .await
            .expect("client C reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r)?.packet_type, 1006);
        c.shutdown().await?;
        Ok::<(), anyhow::Error>(())
    });

    let task_d = tokio::spawn(async move {
        let mut c = TcpStream::connect(addr).await?;
        let mut g = [0_u8; 22];
        c.read_exact(&mut g).await?;
        c.write_all(&hs_reply).await?;
        c.write_all(&bad_frame).await?;
        c.shutdown().await?;
        Ok::<(), anyhow::Error>(())
    });

    task_a.await??;
    task_b.await??;
    task_c.await??;
    task_d.await??;

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 4);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 8, "expected >= 8 valid frames, got {received}");
    assert!(rejected >= 1, "expected >= 1 rejected frame, got {rejected}");
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn ten_request_long_lived_session_continuity_returns_all_ten_s2c_replies()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = loop_session
                    .lock()
                    .expect("session lock")
                    .take()
                    .expect("fixture session");
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut client = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    client.read_exact(&mut greeting).await?;
    client.write_all(&hs_reply).await?;

    let mut reply_reader = FrameReader::default();
    for _ in 0..10 {
        client.write_all(&channel_req).await?;
        loop {
            let reply = tokio::time::timeout(
                Duration::from_secs(5),
                reply_reader.read_frame(&mut client),
            )
            .await
            .expect("long-lived session reply timed out")?;
            let opcode = PacketReader::from_frame(&reply)?.packet_type;
            if opcode == 1713 {
                break;
            }
            assert_eq!(opcode, 1006);
        }
    }
    client.shutdown().await?;
    drop(client);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 1);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 11, "expected >= 11 valid frames, got {received}");
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn deterministic_telemetry_monotonicity_and_reject_accounting() -> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let base_session = fixture.session.clone();
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = base_session.clone();
                session.handshake_seed = 900 + idx as i16;
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut bad_frame = channel_req;
    bad_frame[6..10].copy_from_slice(&((10_u32 ^ 0x2B4D1A3C) ^ 1).to_le_bytes());

    // Client 1: handshake + 3 valid requests.
    let mut c1 = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    c1.read_exact(&mut greeting).await?;
    c1.write_all(&hs_reply).await?;
    let mut r1 = FrameReader::default();
    for _ in 0..3 {
        c1.write_all(&channel_req).await?;
        loop {
            let reply = tokio::time::timeout(Duration::from_secs(5), r1.read_frame(&mut c1))
                .await
                .expect("client1 reply timed out")?;
            let opcode = PacketReader::from_frame(&reply)?.packet_type;
            if opcode == 1713 {
                break;
            }
            assert_eq!(opcode, 1006);
        }
    }
    c1.shutdown().await?;
    drop(c1);

    // Client 2: handshake + bad-checksum frame.
    let mut c2 = TcpStream::connect(addr).await?;
    c2.read_exact(&mut greeting).await?;
    c2.write_all(&hs_reply).await?;
    c2.write_all(&bad_frame).await?;
    c2.shutdown().await?;
    drop(c2);

    // Client 3: handshake + 2 valid requests.
    let mut c3 = TcpStream::connect(addr).await?;
    c3.read_exact(&mut greeting).await?;
    c3.write_all(&hs_reply).await?;
    let mut r3 = FrameReader::default();
    for _ in 0..2 {
        c3.write_all(&channel_req).await?;
        loop {
            let reply = tokio::time::timeout(Duration::from_secs(5), r3.read_frame(&mut c3))
                .await
                .expect("client3 reply timed out")?;
            let opcode = PacketReader::from_frame(&reply)?.packet_type;
            if opcode == 1713 {
                break;
            }
            assert_eq!(opcode, 1006);
        }
    }
    c3.shutdown().await?;
    drop(c3);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 3);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 8, "expected >= 8 valid frames, got {received}");
    assert!(rejected >= 1, "expected >= 1 rejected frame, got {rejected}");
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn concurrent_bad_checksum_flood_isolates_from_dual_healthy_clients() -> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let base_session = fixture.session.clone();
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = base_session.clone();
                session.handshake_seed = 950 + idx as i16;
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut bad_frame = channel_req;
    bad_frame[6..10].copy_from_slice(&((10_u32 ^ 0x2B4D1A3C) ^ 1).to_le_bytes());

    let mut tasks = Vec::with_capacity(6);
    for _ in 0..4 {
        tasks.push(tokio::spawn(async move {
            let mut c = TcpStream::connect(addr).await?;
            let mut g = [0_u8; 22];
            c.read_exact(&mut g).await?;
            c.write_all(&hs_reply).await?;
            c.write_all(&bad_frame).await?;
            c.shutdown().await?;
            Ok::<(), anyhow::Error>(())
        }));
    }
    for _ in 0..2 {
        tasks.push(tokio::spawn(async move {
            let mut c = TcpStream::connect(addr).await?;
            let mut g = [0_u8; 22];
            c.read_exact(&mut g).await?;
            c.write_all(&hs_reply).await?;
            let mut reader = FrameReader::default();
            for _ in 0..2 {
                c.write_all(&channel_req).await?;
                loop {
                    let reply =
                        tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut c))
                            .await
                            .expect("healthy client reply timed out")?;
                    let opcode = PacketReader::from_frame(&reply)?.packet_type;
                    if opcode == 1713 {
                        break;
                    }
                    assert_eq!(opcode, 1006);
                }
            }
            c.shutdown().await?;
            Ok::<(), anyhow::Error>(())
        }));
    }
    for task in tasks {
        task.await??;
    }

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 6);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 10, "expected >= 10 valid frames, got {received}");
    assert!(rejected >= 4, "expected >= 4 rejected frames, got {rejected}");
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn in_flight_requests_complete_and_drain_cleanly_on_immediate_shutdown() -> anyhow::Result<()>
{
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let base_session = fixture.session.clone();
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = base_session.clone();
                session.handshake_seed = 980 + idx as i16;
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut clients = Vec::with_capacity(2);
    for _ in 0..2 {
        let mut c = TcpStream::connect(addr).await?;
        let mut g = [0_u8; 22];
        c.read_exact(&mut g).await?;
        c.write_all(&hs_reply).await?;
        clients.push(c);
    }

    // Send in-flight requests and immediately trigger graceful accept-loop shutdown.
    for c in &mut clients {
        c.write_all(&channel_req).await?;
    }
    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;

    for mut c in clients {
        let mut reader = FrameReader::default();
        loop {
            let reply = tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut c))
                .await
                .expect("in-flight reply timed out")?;
            let opcode = PacketReader::from_frame(&reply)?.packet_type;
            if opcode == 1713 {
                break;
            }
            assert_eq!(opcode, 1006);
        }
        c.shutdown().await?;
    }

    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 2);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 4, "expected >= 4 valid frames, got {received}");
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn truncated_handshake_eof_and_pre_handshake_oversized_length_isolate() -> anyhow::Result<()>
{
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = if idx == 2 {
                    loop_session
                        .lock()
                        .expect("session lock")
                        .take()
                        .expect("healthy session")
                } else {
                    odmo_application::game::GameSession::new(990 + idx as i16)
                };
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_reply = [0_u8; 16];
    hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    // Rogue 1: 8-byte truncated handshake followed by abrupt EOF.
    // Rogue 2: pre-handshake u32::MAX frame length header followed by abrupt EOF.
    for bad_bytes in [&hs_reply[..8], &u32::MAX.to_le_bytes()[..]] {
        let mut rogue = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        rogue.read_exact(&mut greeting).await?;
        rogue.write_all(bad_bytes).await?;
        drop(rogue);
    }

    // Healthy sibling completes handshake + ChannelInfo (1713 -> 1713) cleanly.
    let mut healthy = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    healthy.read_exact(&mut greeting).await?;
    healthy.write_all(&hs_reply).await?;
    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());
    healthy.write_all(&channel_req).await?;
    let mut reply_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(
            Duration::from_secs(5),
            reply_reader.read_frame(&mut healthy),
        )
        .await
        .expect("healthy sibling reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    healthy.shutdown().await?;
    drop(healthy);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 3);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, _rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 2);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn extended_30_byte_handshake_completes_and_serves_valid_request() -> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = loop_session
                    .lock()
                    .expect("session lock")
                    .take()
                    .expect("fixture session");
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    // 30-byte extended client handshake reply: Length=30, Opcode=-2, 20B payload, Checksum=30^0x2B4D1A3C.
    let mut hs_30 = [0_u8; 30];
    hs_30[..4].copy_from_slice(&30_u32.to_le_bytes());
    hs_30[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_30[26..30].copy_from_slice(&(30_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut client = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    client.read_exact(&mut greeting).await?;
    client.write_all(&hs_30).await?;
    client.write_all(&channel_req).await?;

    let mut reply_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(
            Duration::from_secs(5),
            reply_reader.read_frame(&mut client),
        )
        .await
        .expect("30-byte handshake reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    client.shutdown().await?;
    drop(client);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 1);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 2);
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn coalesced_30_byte_handshake_and_first_request_pipelining_succeeds() -> anyhow::Result<()>
{
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = loop_session
                    .lock()
                    .expect("session lock")
                    .take()
                    .expect("fixture session");
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_30 = [0_u8; 30];
    hs_30[..4].copy_from_slice(&30_u32.to_le_bytes());
    hs_30[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_30[26..30].copy_from_slice(&(30_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut coalesced = Vec::with_capacity(40);
    coalesced.extend_from_slice(&hs_30);
    coalesced.extend_from_slice(&channel_req);

    let mut client = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    client.read_exact(&mut greeting).await?;
    client.write_all(&coalesced).await?;

    let mut reply_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(
            Duration::from_secs(5),
            reply_reader.read_frame(&mut client),
        )
        .await
        .expect("coalesced handshake+request reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    client.shutdown().await?;
    drop(client);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 1);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 2);
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn fragmented_3_byte_chunked_30_byte_handshake_reassembles_cleanly() -> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = loop_session
                    .lock()
                    .expect("session lock")
                    .take()
                    .expect("fixture session");
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_30 = [0_u8; 30];
    hs_30[..4].copy_from_slice(&30_u32.to_le_bytes());
    hs_30[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_30[26..30].copy_from_slice(&(30_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut client = TcpStream::connect(addr).await?;
    client.set_nodelay(true)?;
    let mut greeting = [0_u8; 22];
    client.read_exact(&mut greeting).await?;
    for chunk in hs_30.chunks(3) {
        client.write_all(chunk).await?;
    }
    client.write_all(&channel_req).await?;

    let mut reply_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(
            Duration::from_secs(5),
            reply_reader.read_frame(&mut client),
        )
        .await
        .expect("fragmented 30-byte handshake reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    client.shutdown().await?;
    drop(client);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 1);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 2);
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn concurrent_mixed_16_and_30_byte_handshakes_serve_both_clients() -> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let base_session = fixture.session.clone();
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = base_session.clone();
                session.handshake_seed = 995 + idx as i16;
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut hs_30 = [0_u8; 30];
    hs_30[..4].copy_from_slice(&30_u32.to_le_bytes());
    hs_30[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_30[26..30].copy_from_slice(&(30_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let t1 = tokio::spawn(async move {
        let mut c = TcpStream::connect(addr).await?;
        let mut g = [0_u8; 22];
        c.read_exact(&mut g).await?;
        c.write_all(&hs_16).await?;
        c.write_all(&channel_req).await?;
        let mut reader = FrameReader::default();
        loop {
            let reply = tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut c))
                .await
                .expect("16-byte handshake client reply timed out")?;
            let opcode = PacketReader::from_frame(&reply)?.packet_type;
            if opcode == 1713 {
                break;
            }
            assert_eq!(opcode, 1006);
        }
        c.shutdown().await?;
        Ok::<(), anyhow::Error>(())
    });

    let t2 = tokio::spawn(async move {
        let mut c = TcpStream::connect(addr).await?;
        let mut g = [0_u8; 22];
        c.read_exact(&mut g).await?;
        c.write_all(&hs_30).await?;
        c.write_all(&channel_req).await?;
        let mut reader = FrameReader::default();
        loop {
            let reply = tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut c))
                .await
                .expect("30-byte handshake client reply timed out")?;
            let opcode = PacketReader::from_frame(&reply)?.packet_type;
            if opcode == 1713 {
                break;
            }
            assert_eq!(opcode, 1006);
        }
        c.shutdown().await?;
        Ok::<(), anyhow::Error>(())
    });

    t1.await??;
    t2.await??;

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 2);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 4);
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn bad_checksum_30_byte_handshake_rejects_without_disrupting_sibling() -> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = if idx == 1 {
                    loop_session
                        .lock()
                        .expect("session lock")
                        .take()
                        .expect("healthy session")
                } else {
                    odmo_application::game::GameSession::new(998 + idx as i16)
                };
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_30_bad = [0_u8; 30];
    hs_30_bad[..4].copy_from_slice(&30_u32.to_le_bytes());
    hs_30_bad[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_30_bad[26..30].copy_from_slice(&((30_u32 ^ 0x2B4D1A3C) ^ 1).to_le_bytes());

    let mut hs_30_ok = hs_30_bad;
    hs_30_ok[26..30].copy_from_slice(&(30_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut rogue = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    rogue.read_exact(&mut greeting).await?;
    rogue.write_all(&hs_30_bad).await?;
    rogue.shutdown().await?;
    drop(rogue);

    let mut healthy = TcpStream::connect(addr).await?;
    healthy.read_exact(&mut greeting).await?;
    healthy.write_all(&hs_30_ok).await?;
    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());
    healthy.write_all(&channel_req).await?;
    let mut reply_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(
            Duration::from_secs(5),
            reply_reader.read_frame(&mut healthy),
        )
        .await
        .expect("healthy 30-byte sibling reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    healthy.shutdown().await?;
    drop(healthy);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 2);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, _rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 2);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn empty_10_byte_handshake_rejects_without_disrupting_sibling() -> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = if idx == 1 {
                    loop_session
                        .lock()
                        .expect("session lock")
                        .take()
                        .expect("healthy session")
                } else {
                    odmo_application::game::GameSession::new(999 + idx as i16)
                };
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_10_empty = [0_u8; 10];
    hs_10_empty[..4].copy_from_slice(&10_u32.to_le_bytes());
    hs_10_empty[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_10_empty[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut hs_30_ok = [0_u8; 30];
    hs_30_ok[..4].copy_from_slice(&30_u32.to_le_bytes());
    hs_30_ok[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_30_ok[26..30].copy_from_slice(&(30_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut rogue = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    rogue.read_exact(&mut greeting).await?;
    rogue.write_all(&hs_10_empty).await?;
    rogue.shutdown().await?;
    drop(rogue);

    let mut healthy = TcpStream::connect(addr).await?;
    healthy.read_exact(&mut greeting).await?;
    healthy.write_all(&hs_30_ok).await?;
    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());
    healthy.write_all(&channel_req).await?;
    let mut reply_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(
            Duration::from_secs(5),
            reply_reader.read_frame(&mut healthy),
        )
        .await
        .expect("healthy 30-byte sibling reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    healthy.shutdown().await?;
    drop(healthy);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 2);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, _rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 2);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn extended_30_byte_handshake_with_keep_connection_heartbeats_serves_request()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = loop_session
                    .lock()
                    .expect("session lock")
                    .take()
                    .expect("fixture session");
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_30 = [0_u8; 30];
    hs_30[..4].copy_from_slice(&30_u32.to_le_bytes());
    hs_30[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_30[26..30].copy_from_slice(&(30_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut keep_alive = [0_u8; 10];
    keep_alive[..4].copy_from_slice(&10_u32.to_le_bytes());
    keep_alive[4..6].copy_from_slice(&(-3_i16).to_le_bytes());
    keep_alive[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut client = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    client.read_exact(&mut greeting).await?;
    client.write_all(&hs_30).await?;
    for _ in 0..2 {
        client.write_all(&keep_alive).await?;
    }
    client.write_all(&channel_req).await?;

    let mut reply_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(
            Duration::from_secs(5),
            reply_reader.read_frame(&mut client),
        )
        .await
        .expect("30-byte handshake + heartbeat reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    client.shutdown().await?;
    drop(client);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 1);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 4, "expected >= 4 valid frames, got {received}");
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn eight_client_concurrent_30_byte_handshake_burst_serves_all_cleanly() -> anyhow::Result<()>
{
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let base_session = fixture.session.clone();
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = base_session.clone();
                session.handshake_seed = 1010 + idx as i16;
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_30 = [0_u8; 30];
    hs_30[..4].copy_from_slice(&30_u32.to_le_bytes());
    hs_30[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_30[26..30].copy_from_slice(&(30_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut tasks = Vec::with_capacity(8);
    for _ in 0..8 {
        tasks.push(tokio::spawn(async move {
            let mut c = TcpStream::connect(addr).await?;
            let mut g = [0_u8; 22];
            c.read_exact(&mut g).await?;
            c.write_all(&hs_30).await?;
            c.write_all(&channel_req).await?;
            let mut reader = FrameReader::default();
            loop {
                let reply = tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut c))
                    .await
                    .expect("8-client 30-byte burst reply timed out")?;
                let opcode = PacketReader::from_frame(&reply)?.packet_type;
                if opcode == 1713 {
                    break;
                }
                assert_eq!(opcode, 1006);
            }
            c.shutdown().await?;
            Ok::<(), anyhow::Error>(())
        }));
    }
    for task in tasks {
        task.await??;
    }

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 8);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 16, "expected >= 16 valid frames, got {received}");
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn alternating_16_and_30_byte_reconnect_cycles_preserve_clean_state() -> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));
    let next_idx = Arc::new(std::sync::atomic::AtomicUsize::new(0));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let base_session = fixture.session.clone();
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut session = base_session.clone();
                session.handshake_seed = 1020 + idx as i16;
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut hs_30 = [0_u8; 30];
    hs_30[..4].copy_from_slice(&30_u32.to_le_bytes());
    hs_30[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_30[26..30].copy_from_slice(&(30_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    for hs in [
        hs_16.as_slice(),
        hs_30.as_slice(),
        hs_16.as_slice(),
        hs_30.as_slice(),
    ] {
        let mut client = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        client.write_all(hs).await?;
        client.write_all(&channel_req).await?;
        let mut reader = FrameReader::default();
        loop {
            let reply = tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut client))
                .await
                .expect("alternating reconnect cycle reply timed out")?;
            let opcode = PacketReader::from_frame(&reply)?.packet_type;
            if opcode == 1713 {
                break;
            }
            assert_eq!(opcode, 1006);
        }
        client.shutdown().await?;
        drop(client);
    }

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 4);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 8, "expected >= 8 valid frames, got {received}");
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn coalesced_16_byte_handshake_and_first_request_pipelining_succeeds() -> anyhow::Result<()>
{
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_session = Arc::new(std::sync::Mutex::new(Some(fixture.session.clone())));
    let loop_handles = server_handles.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _peer_addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = loop_session
                    .lock()
                    .expect("session lock")
                    .take()
                    .expect("fixture session");
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut channel_req = [0_u8; 10];
    channel_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    channel_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    channel_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut coalesced = Vec::with_capacity(26);
    coalesced.extend_from_slice(&hs_16);
    coalesced.extend_from_slice(&channel_req);

    let mut client = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    client.read_exact(&mut greeting).await?;
    client.write_all(&coalesced).await?;

    let mut reply_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(
            Duration::from_secs(5),
            reply_reader.read_frame(&mut client),
        )
        .await
        .expect("coalesced 16-byte handshake+request reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    client.shutdown().await?;
    drop(client);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 1);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 2);
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn fragmented_2_byte_chunked_16_byte_handshake_reassembles_cleanly() -> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_handles = server_handles.clone();
    let base_session = fixture.session.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = base_session.clone();
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut client = TcpStream::connect(addr).await?;
    client.set_nodelay(true)?;
    let mut greeting = [0_u8; 22];
    client.read_exact(&mut greeting).await?;

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    for chunk in hs_16.chunks(2) {
        client.write_all(chunk).await?;
        client.flush().await?;
        tokio::task::yield_now().await;
    }

    let mut chan_req = [0_u8; 10];
    chan_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    chan_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    chan_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());
    client.write_all(&chan_req).await?;

    let mut reply_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(
            Duration::from_secs(5),
            reply_reader.read_frame(&mut client),
        )
        .await
        .expect("fragmented 2-byte chunked 16-byte handshake reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    client.shutdown().await?;
    drop(client);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 1);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 2);
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn mixed_16_and_30_byte_dual_client_partial_disconnect_continuity_succeeds()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_handles = server_handles.clone();
    let base_session = fixture.session.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = base_session.clone();
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut hs_30 = [0_u8; 30];
    hs_30[..4].copy_from_slice(&30_u32.to_le_bytes());
    hs_30[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_30[26..30].copy_from_slice(&(30_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut chan_req = [0_u8; 10];
    chan_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    chan_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    chan_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut c1 = TcpStream::connect(addr).await?;
    let mut c2 = TcpStream::connect(addr).await?;
    let mut g1 = [0_u8; 22];
    let mut g2 = [0_u8; 22];
    c1.read_exact(&mut g1).await?;
    c2.read_exact(&mut g2).await?;
    assert_eq!(fixture.broadcast.telemetry.snapshot().3, 2);

    c1.write_all(&hs_16).await?;
    c1.write_all(&chan_req).await?;
    c2.write_all(&hs_30).await?;
    c2.write_all(&chan_req).await?;

    let mut r1_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r1_reader.read_frame(&mut c1))
            .await
            .expect("client1 reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }

    let mut r2_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r2_reader.read_frame(&mut c2))
            .await
            .expect("client2 first reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }

    c1.shutdown().await?;
    drop(c1);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while fixture.broadcast.telemetry.snapshot().3 != 1 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for active == 1 after client1 disconnect"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    c2.write_all(&chan_req).await?;
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r2_reader.read_frame(&mut c2))
            .await
            .expect("client2 second reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    c2.shutdown().await?;
    drop(c2);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 2);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 5, "expected >= 5 valid frames, got {received}");
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn concurrent_heartbeat_interleaving_with_requests_preserves_continuity_and_metrics()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_handles = server_handles.clone();
    let base_session = fixture.session.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = base_session.clone();
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut hb = [0_u8; 10];
    hb[..4].copy_from_slice(&10_u32.to_le_bytes());
    hb[4..6].copy_from_slice(&(-3_i16).to_le_bytes());
    hb[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut chan_req = [0_u8; 10];
    chan_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    chan_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    chan_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut c1 = TcpStream::connect(addr).await?;
    let mut c2 = TcpStream::connect(addr).await?;
    let mut g1 = [0_u8; 22];
    let mut g2 = [0_u8; 22];
    c1.read_exact(&mut g1).await?;
    c2.read_exact(&mut g2).await?;
    c1.write_all(&hs_16).await?;
    c2.write_all(&hs_16).await?;
    assert_eq!(fixture.broadcast.telemetry.snapshot().3, 2);

    let mut coalesced = Vec::with_capacity(hb.len() + chan_req.len());
    coalesced.extend_from_slice(&hb);
    coalesced.extend_from_slice(&chan_req);

    c1.write_all(&chan_req).await?;
    c2.write_all(&coalesced).await?;

    let mut r1_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r1_reader.read_frame(&mut c1))
            .await
            .expect("client1 first reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }

    c1.write_all(&hb).await?;
    c1.write_all(&chan_req).await?;

    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r1_reader.read_frame(&mut c1))
            .await
            .expect("client1 second reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }

    let mut r2_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r2_reader.read_frame(&mut c2))
            .await
            .expect("client2 coalesced hb+request reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }

    let (_received_mid, rejected_mid, _ticks_mid, active_mid) =
        fixture.broadcast.telemetry.snapshot();
    assert_eq!(rejected_mid, 0);
    assert_eq!(active_mid, 2);

    c1.shutdown().await?;
    c2.shutdown().await?;
    drop(c1);
    drop(c2);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 2);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 7, "expected >= 7 valid frames, got {received}");
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn sequential_rapid_session_churn_preserves_telemetry_and_clean_shutdown()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_handles = server_handles.clone();
    let base_session = fixture.session.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = base_session.clone();
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut hs_30 = [0_u8; 30];
    hs_30[..4].copy_from_slice(&30_u32.to_le_bytes());
    hs_30[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_30[26..30].copy_from_slice(&(30_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut chan_req = [0_u8; 10];
    chan_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    chan_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    chan_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    for cycle in 0..8 {
        let mut client = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        let hs = if cycle % 2 == 0 {
            hs_16.as_slice()
        } else {
            hs_30.as_slice()
        };
        client.write_all(hs).await?;
        client.write_all(&chan_req).await?;
        let mut reader = FrameReader::default();
        loop {
            let reply = tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut client))
                .await
                .expect("sequential churn reply timed out")?;
            let opcode = PacketReader::from_frame(&reply)?.packet_type;
            if opcode == 1713 {
                break;
            }
            assert_eq!(opcode, 1006);
        }
        client.shutdown().await?;
        drop(client);
    }

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 8);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert_eq!(received, 16);
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn rogue_frame_rejection_does_not_impair_subsequent_new_client_session()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_handles = server_handles.clone();
    let base_session = fixture.session.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = base_session.clone();
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut chan_req = [0_u8; 10];
    chan_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    chan_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    chan_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut bad_frame = chan_req;
    bad_frame[6..10].copy_from_slice(&((10_u32 ^ 0x2B4D1A3C) ^ 0xFFFF_FFFF).to_le_bytes());

    let mut c1 = TcpStream::connect(addr).await?;
    let mut g1 = [0_u8; 22];
    c1.read_exact(&mut g1).await?;
    c1.write_all(&hs_16).await?;
    c1.write_all(&chan_req).await?;
    let mut r1_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r1_reader.read_frame(&mut c1))
            .await
            .expect("client1 reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }

    c1.write_all(&bad_frame).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while fixture.broadcast.telemetry.snapshot().1 < 1 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for rogue client1 rejection"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let _ = c1.shutdown().await;
    drop(c1);
    while fixture.broadcast.telemetry.snapshot().3 != 0 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for rogue client1 close"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let mut c2 = TcpStream::connect(addr).await?;
    let mut g2 = [0_u8; 22];
    c2.read_exact(&mut g2).await?;
    c2.write_all(&hs_16).await?;
    c2.write_all(&chan_req).await?;
    let mut r2_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r2_reader.read_frame(&mut c2))
            .await
            .expect("client2 reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    c2.shutdown().await?;
    drop(c2);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 2);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 4, "expected >= 4 valid frames, got {received}");
    assert!(rejected >= 1, "expected >= 1 rejected frame, got {rejected}");
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn truncated_payload_eof_does_not_impair_authenticated_sibling_and_recovers()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_handles = server_handles.clone();
    let base_session = fixture.session.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = base_session.clone();
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut chan_req = [0_u8; 10];
    chan_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    chan_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    chan_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut partial_frame = [0_u8; 12];
    partial_frame[..4].copy_from_slice(&22_u32.to_le_bytes());
    partial_frame[4..6].copy_from_slice(&1713_i16.to_le_bytes());

    let mut c1 = TcpStream::connect(addr).await?;
    let mut g1 = [0_u8; 22];
    c1.read_exact(&mut g1).await?;
    c1.write_all(&hs_16).await?;
    c1.write_all(&chan_req).await?;
    let mut r1_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r1_reader.read_frame(&mut c1))
            .await
            .expect("client1 first reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }

    let mut c2 = TcpStream::connect(addr).await?;
    let mut g2 = [0_u8; 22];
    c2.read_exact(&mut g2).await?;
    c2.write_all(&hs_16).await?;
    c2.write_all(&partial_frame).await?;
    c2.shutdown().await?;
    drop(c2);

    c1.write_all(&chan_req).await?;
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r1_reader.read_frame(&mut c1))
            .await
            .expect("client1 second reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    c1.shutdown().await?;
    drop(c1);

    let mut c3 = TcpStream::connect(addr).await?;
    let mut g3 = [0_u8; 22];
    c3.read_exact(&mut g3).await?;
    c3.write_all(&hs_16).await?;
    c3.write_all(&chan_req).await?;
    let mut r3_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r3_reader.read_frame(&mut c3))
            .await
            .expect("client3 reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    c3.shutdown().await?;
    drop(c3);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 3);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (_received, _rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn oversized_frame_rejection_does_not_impair_authenticated_sibling_and_recovers()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_handles = server_handles.clone();
    let base_session = fixture.session.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = base_session.clone();
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut chan_req = [0_u8; 10];
    chan_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    chan_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    chan_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut oversized_hdr = [0_u8; 10];
    oversized_hdr[..4].copy_from_slice(&10_000_000_u32.to_le_bytes());
    oversized_hdr[4..6].copy_from_slice(&1713_i16.to_le_bytes());

    let mut c1 = TcpStream::connect(addr).await?;
    let mut g1 = [0_u8; 22];
    c1.read_exact(&mut g1).await?;
    c1.write_all(&hs_16).await?;
    c1.write_all(&chan_req).await?;
    let mut r1_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r1_reader.read_frame(&mut c1))
            .await
            .expect("client1 first reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }

    let mut c2 = TcpStream::connect(addr).await?;
    let mut g2 = [0_u8; 22];
    c2.read_exact(&mut g2).await?;
    c2.write_all(&hs_16).await?;
    c2.write_all(&oversized_hdr).await?;
    let _ = c2.shutdown().await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while fixture.broadcast.telemetry.snapshot().3 != 1 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for oversized client2 close"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    drop(c2);

    c1.write_all(&chan_req).await?;
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r1_reader.read_frame(&mut c1))
            .await
            .expect("client1 second reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    c1.shutdown().await?;
    drop(c1);

    let mut c3 = TcpStream::connect(addr).await?;
    let mut g3 = [0_u8; 22];
    c3.read_exact(&mut g3).await?;
    c3.write_all(&hs_16).await?;
    c3.write_all(&chan_req).await?;
    let mut r3_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r3_reader.read_frame(&mut c3))
            .await
            .expect("client3 reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    c3.shutdown().await?;
    drop(c3);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 3);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, _rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 6, "expected >= 6 valid frames, got {received}");
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn underflow_frame_length_rejection_preserves_authenticated_sibling_and_recovers()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_handles = server_handles.clone();
    let base_session = fixture.session.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = base_session.clone();
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut chan_req = [0_u8; 10];
    chan_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    chan_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    chan_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut underflow_hdr = [0_u8; 6];
    underflow_hdr[..4].copy_from_slice(&6_u32.to_le_bytes());
    underflow_hdr[4..6].copy_from_slice(&1713_i16.to_le_bytes());

    let mut c1 = TcpStream::connect(addr).await?;
    let mut g1 = [0_u8; 22];
    c1.read_exact(&mut g1).await?;
    c1.write_all(&hs_16).await?;
    c1.write_all(&chan_req).await?;
    let mut r1_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r1_reader.read_frame(&mut c1))
            .await
            .expect("client1 first reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }

    let mut c2 = TcpStream::connect(addr).await?;
    let mut g2 = [0_u8; 22];
    c2.read_exact(&mut g2).await?;
    c2.write_all(&hs_16).await?;
    c2.write_all(&underflow_hdr).await?;
    let _ = c2.shutdown().await;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while fixture.broadcast.telemetry.snapshot().3 != 1 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for underflow client2 close"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    drop(c2);

    c1.write_all(&chan_req).await?;
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r1_reader.read_frame(&mut c1))
            .await
            .expect("client1 second reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    c1.shutdown().await?;
    drop(c1);

    let mut c3 = TcpStream::connect(addr).await?;
    let mut g3 = [0_u8; 22];
    c3.read_exact(&mut g3).await?;
    c3.write_all(&hs_16).await?;
    c3.write_all(&chan_req).await?;
    let mut r3_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r3_reader.read_frame(&mut c3))
            .await
            .expect("client3 reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    c3.shutdown().await?;
    drop(c3);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 3);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, _rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 6, "expected >= 6 valid frames, got {received}");
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn client_write_half_close_after_request_delivers_reply_and_cleans_up() -> anyhow::Result<()>
{
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_handles = server_handles.clone();
    let base_session = fixture.session.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = base_session.clone();
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut chan_req = [0_u8; 10];
    chan_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    chan_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    chan_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut client = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    client.read_exact(&mut greeting).await?;
    client.write_all(&hs_16).await?;
    client.write_all(&chan_req).await?;
    client.shutdown().await?;

    let mut reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut client))
            .await
            .expect("half-close reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    drop(client);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 1);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 2);
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn triple_coalesced_requests_with_heartbeat_delivers_all_ordered_replies()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_handles = server_handles.clone();
    let base_session = fixture.session.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = base_session.clone();
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut hb = [0_u8; 10];
    hb[..4].copy_from_slice(&10_u32.to_le_bytes());
    hb[4..6].copy_from_slice(&(-3_i16).to_le_bytes());
    hb[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut chan_req = [0_u8; 10];
    chan_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    chan_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    chan_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut burst = Vec::with_capacity(hb.len() + chan_req.len() * 3);
    burst.extend_from_slice(&chan_req);
    burst.extend_from_slice(&hb);
    burst.extend_from_slice(&chan_req);
    burst.extend_from_slice(&chan_req);

    let mut client = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    client.read_exact(&mut greeting).await?;
    client.write_all(&hs_16).await?;
    client.write_all(&burst).await?;

    let mut reader = FrameReader::default();
    let mut chan_replies = 0;
    while chan_replies < 3 {
        let reply = tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut client))
            .await
            .expect("triple coalesced reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            chan_replies += 1;
        } else {
            assert_eq!(opcode, 1006);
        }
    }
    client.shutdown().await?;
    drop(client);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 1);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 5, "expected >= 5 valid frames, got {received}");
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn single_byte_streaming_handshake_and_request_reassembles_cleanly() -> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_handles = server_handles.clone();
    let base_session = fixture.session.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = base_session.clone();
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut chan_req = [0_u8; 10];
    chan_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    chan_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    chan_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut client = TcpStream::connect(addr).await?;
    client.set_nodelay(true)?;
    let mut greeting = [0_u8; 22];
    client.read_exact(&mut greeting).await?;

    for byte in hs_16.iter().chain(chan_req.iter()) {
        client.write_all(&[*byte]).await?;
        client.flush().await?;
        tokio::task::yield_now().await;
    }

    let mut reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut client))
            .await
            .expect("single-byte streaming reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    client.shutdown().await?;
    drop(client);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 1);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 2);
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn single_byte_streaming_extended_30b_handshake_and_heartbeat_succeeds() -> anyhow::Result<()>
{
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_handles = server_handles.clone();
    let base_session = fixture.session.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = base_session.clone();
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_30 = [0_u8; 30];
    hs_30[..4].copy_from_slice(&30_u32.to_le_bytes());
    hs_30[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_30[26..30].copy_from_slice(&(30_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut hb = [0_u8; 10];
    hb[..4].copy_from_slice(&10_u32.to_le_bytes());
    hb[4..6].copy_from_slice(&(-3_i16).to_le_bytes());
    hb[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut chan_req = [0_u8; 10];
    chan_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    chan_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    chan_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut client = TcpStream::connect(addr).await?;
    client.set_nodelay(true)?;
    let mut greeting = [0_u8; 22];
    client.read_exact(&mut greeting).await?;

    for byte in hs_30.iter().chain(hb.iter()).chain(chan_req.iter()) {
        client.write_all(&[*byte]).await?;
        client.flush().await?;
        tokio::task::yield_now().await;
    }

    let mut reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut client))
            .await
            .expect("single-byte 30B handshake+hb reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    client.shutdown().await?;
    drop(client);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 1);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 3, "expected >= 3 valid frames, got {received}");
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn unhandled_opcode_frame_preserves_authenticated_sibling_and_recovers() -> anyhow::Result<()>
{
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_handles = server_handles.clone();
    let base_session = fixture.session.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = base_session.clone();
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut chan_req = [0_u8; 10];
    chan_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    chan_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    chan_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut unknown_op = [0_u8; 10];
    unknown_op[..4].copy_from_slice(&10_u32.to_le_bytes());
    unknown_op[4..6].copy_from_slice(&32767_i16.to_le_bytes());
    unknown_op[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut c1 = TcpStream::connect(addr).await?;
    let mut g1 = [0_u8; 22];
    c1.read_exact(&mut g1).await?;
    c1.write_all(&hs_16).await?;
    c1.write_all(&chan_req).await?;
    let mut r1_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r1_reader.read_frame(&mut c1))
            .await
            .expect("client1 first reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }

    let mut c2 = TcpStream::connect(addr).await?;
    let mut g2 = [0_u8; 22];
    c2.read_exact(&mut g2).await?;
    c2.write_all(&hs_16).await?;
    c2.write_all(&unknown_op).await?;
    c2.shutdown().await?;
    drop(c2);

    c1.write_all(&chan_req).await?;
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r1_reader.read_frame(&mut c1))
            .await
            .expect("client1 second reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    c1.shutdown().await?;
    drop(c1);

    let mut c3 = TcpStream::connect(addr).await?;
    let mut g3 = [0_u8; 22];
    c3.read_exact(&mut g3).await?;
    c3.write_all(&hs_16).await?;
    c3.write_all(&chan_req).await?;
    let mut r3_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r3_reader.read_frame(&mut c3))
            .await
            .expect("client3 reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    c3.shutdown().await?;
    drop(c3);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 3);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (_received, _rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn truncated_domain_payload_does_not_panic_and_preserves_sibling_continuity()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_handles = server_handles.clone();
    let base_session = fixture.session.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = base_session.clone();
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut chan_req = [0_u8; 10];
    chan_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    chan_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    chan_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut empty_domain_req = [0_u8; 10];
    empty_domain_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    empty_domain_req[4..6].copy_from_slice(&1005_i16.to_le_bytes());
    empty_domain_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut c1 = TcpStream::connect(addr).await?;
    let mut g1 = [0_u8; 22];
    c1.read_exact(&mut g1).await?;
    c1.write_all(&hs_16).await?;
    c1.write_all(&chan_req).await?;
    let mut r1_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r1_reader.read_frame(&mut c1))
            .await
            .expect("client1 first reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }

    let mut c2 = TcpStream::connect(addr).await?;
    let mut g2 = [0_u8; 22];
    c2.read_exact(&mut g2).await?;
    c2.write_all(&hs_16).await?;
    c2.write_all(&empty_domain_req).await?;
    c2.shutdown().await?;
    drop(c2);

    c1.write_all(&chan_req).await?;
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r1_reader.read_frame(&mut c1))
            .await
            .expect("client1 second reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    c1.shutdown().await?;
    drop(c1);

    let mut c3 = TcpStream::connect(addr).await?;
    let mut g3 = [0_u8; 22];
    c3.read_exact(&mut g3).await?;
    c3.write_all(&hs_16).await?;
    c3.write_all(&chan_req).await?;
    let mut r3_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), r3_reader.read_frame(&mut c3))
            .await
            .expect("client3 reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    c3.shutdown().await?;
    drop(c3);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 3);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (_received, _rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn burst_of_five_consecutive_heartbeats_preserves_session_for_domain_request()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_handles = server_handles.clone();
    let base_session = fixture.session.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = base_session.clone();
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut hb = [0_u8; 10];
    hb[..4].copy_from_slice(&10_u32.to_le_bytes());
    hb[4..6].copy_from_slice(&(-3_i16).to_le_bytes());
    hb[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut three_hb = Vec::with_capacity(hb.len() * 3);
    for _ in 0..3 {
        three_hb.extend_from_slice(&hb);
    }

    let mut chan_req = [0_u8; 10];
    chan_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    chan_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    chan_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut client = TcpStream::connect(addr).await?;
    let mut greeting = [0_u8; 22];
    client.read_exact(&mut greeting).await?;
    client.write_all(&hs_16).await?;
    client.write_all(&three_hb).await?;
    client.write_all(&hb).await?;
    client.write_all(&hb).await?;
    client.write_all(&chan_req).await?;

    let mut reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), reader.read_frame(&mut client))
            .await
            .expect("post-5-heartbeat reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    client.shutdown().await?;
    drop(client);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 1);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 7, "expected >= 7 valid frames, got {received}");
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn four_concurrent_clients_staggered_heartbeats_and_disconnects_succeeds()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_handles = server_handles.clone();
    let base_session = fixture.session.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = base_session.clone();
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut hs_30 = [0_u8; 30];
    hs_30[..4].copy_from_slice(&30_u32.to_le_bytes());
    hs_30[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_30[26..30].copy_from_slice(&(30_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut hb = [0_u8; 10];
    hb[..4].copy_from_slice(&10_u32.to_le_bytes());
    hb[4..6].copy_from_slice(&(-3_i16).to_le_bytes());
    hb[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut chan_req = [0_u8; 10];
    chan_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    chan_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    chan_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut clients = Vec::with_capacity(4);
    for _ in 0..4 {
        let mut c = TcpStream::connect(addr).await?;
        let mut g = [0_u8; 22];
        c.read_exact(&mut g).await?;
        clients.push((c, FrameReader::default()));
    }
    assert_eq!(fixture.broadcast.telemetry.snapshot().3, 4);

    for (idx, (c, _)) in clients.iter_mut().enumerate() {
        let hs = if idx < 2 {
            hs_16.as_slice()
        } else {
            hs_30.as_slice()
        };
        c.write_all(hs).await?;
        c.write_all(&chan_req).await?;
    }
    for (idx, (c, reader)) in clients.iter_mut().enumerate() {
        loop {
            let reply = tokio::time::timeout(Duration::from_secs(5), reader.read_frame(c))
                .await
                .unwrap_or_else(|_| panic!("client {idx} first reply timed out"))?;
            let opcode = PacketReader::from_frame(&reply)?.packet_type;
            if opcode == 1713 {
                break;
            }
            assert_eq!(opcode, 1006);
        }
    }

    let mut survivors = clients.split_off(2);
    for (mut c, _) in clients {
        c.shutdown().await?;
        drop(c);
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while fixture.broadcast.telemetry.snapshot().3 != 2 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for active == 2"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    for (c, _) in survivors.iter_mut() {
        c.write_all(&hb).await?;
        c.write_all(&chan_req).await?;
    }
    for (idx, (c, reader)) in survivors.iter_mut().enumerate() {
        loop {
            let reply = tokio::time::timeout(Duration::from_secs(5), reader.read_frame(c))
                .await
                .unwrap_or_else(|_| panic!("survivor {idx} second reply timed out"))?;
            let opcode = PacketReader::from_frame(&reply)?.packet_type;
            if opcode == 1713 {
                break;
            }
            assert_eq!(opcode, 1006);
        }
        c.shutdown().await?;
    }
    drop(survivors);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 4);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (received, rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert!(received >= 12, "expected >= 12 valid frames, got {received}");
    assert_eq!(rejected, 0);
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}


#[tokio::test]
async fn mixed_valid_and_malformed_concurrent_burst_preserves_healthy_clients()
-> anyhow::Result<()> {
    let fixture = GameFixture::new().await?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let server_handles: Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
        Arc::new(std::sync::Mutex::new(Vec::new()));

    let loop_app = fixture.app.clone();
    let loop_broadcast = fixture.broadcast.clone();
    let loop_handles = server_handles.clone();
    let base_session = fixture.session.clone();
    let accept_task = tokio::spawn(async move {
        run_accept_loop(
            listener,
            async {
                let _ = shutdown_rx.await;
            },
            move |socket, _addr| {
                let app = loop_app.clone();
                let broadcast = loop_broadcast.clone();
                let mut session = base_session.clone();
                let handle = tokio::spawn(async move {
                    let _ = serve_client(socket, &app, &mut session, &broadcast).await;
                });
                loop_handles.lock().expect("handles lock").push(handle);
            },
        )
        .await
    });

    let mut hs_16 = [0_u8; 16];
    hs_16[..4].copy_from_slice(&16_u32.to_le_bytes());
    hs_16[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
    hs_16[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut chan_req = [0_u8; 10];
    chan_req[..4].copy_from_slice(&10_u32.to_le_bytes());
    chan_req[4..6].copy_from_slice(&1713_i16.to_le_bytes());
    chan_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

    let mut bad_csum = chan_req;
    bad_csum[6..10].copy_from_slice(&((10_u32 ^ 0x2B4D1A3C) ^ 0xFFFF_FFFF).to_le_bytes());

    let mut oversized_hdr = [0_u8; 10];
    oversized_hdr[..4].copy_from_slice(&10_000_000_u32.to_le_bytes());
    oversized_hdr[4..6].copy_from_slice(&1713_i16.to_le_bytes());

    let mut h1 = TcpStream::connect(addr).await?;
    let mut h2 = TcpStream::connect(addr).await?;
    let mut r1 = TcpStream::connect(addr).await?;
    let mut r2 = TcpStream::connect(addr).await?;
    let mut g = [0_u8; 22];
    h1.read_exact(&mut g).await?;
    h2.read_exact(&mut g).await?;
    r1.read_exact(&mut g).await?;
    r2.read_exact(&mut g).await?;

    h1.write_all(&hs_16).await?;
    h1.write_all(&chan_req).await?;
    h2.write_all(&hs_16).await?;
    h2.write_all(&chan_req).await?;
    r1.write_all(&hs_16).await?;
    r1.write_all(&bad_csum).await?;
    let _ = r1.shutdown().await;
    r2.write_all(&hs_16).await?;
    r2.write_all(&oversized_hdr).await?;
    let _ = r2.shutdown().await;

    let mut h1_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), h1_reader.read_frame(&mut h1))
            .await
            .expect("healthy1 first reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }

    let mut h2_reader = FrameReader::default();
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), h2_reader.read_frame(&mut h2))
            .await
            .expect("healthy2 first reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }

    drop(r1);
    drop(r2);

    h1.write_all(&chan_req).await?;
    h2.write_all(&chan_req).await?;
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), h1_reader.read_frame(&mut h1))
            .await
            .expect("healthy1 second reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }
    loop {
        let reply = tokio::time::timeout(Duration::from_secs(5), h2_reader.read_frame(&mut h2))
            .await
            .expect("healthy2 second reply timed out")?;
        let opcode = PacketReader::from_frame(&reply)?.packet_type;
        if opcode == 1713 {
            break;
        }
        assert_eq!(opcode, 1006);
    }

    h1.shutdown().await?;
    h2.shutdown().await?;
    drop(h1);
    drop(h2);

    let _ = shutdown_tx.send(());
    tokio::time::timeout(Duration::from_secs(5), accept_task)
        .await
        .expect("accept loop shutdown timed out")??;
    let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
    assert_eq!(handles.len(), 4);
    for handle in handles {
        tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .expect("server session task timed out")?;
    }

    let (_received, _rejected, _ticks, active) = fixture.broadcast.telemetry.snapshot();
    assert_eq!(active, 0);
    fixture.assert_cleaned().await?;
    Ok(())
}
