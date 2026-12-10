use anyhow::Context;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;

use odmo_application::character::{
    CharacterApplication, CharacterFlowError, CharacterServiceConfig, CharacterSessionFactory,
};
use odmo_persistence::ServiceRole;
use odmo_protocol::character::{CharacterCreationFailedPacket, CharacterCreationFailure};
use odmo_protocol::{CharacterRequest, PacketReader};
use odmo_types::GameServerTarget;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let env_filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,sqlx::query=warn,sqlx::postgres::notice=warn"));
    tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .with_target(false)
        .compact()
        .init();

    let bind =
        std::env::var("ODMO_CHARACTER_BIND").unwrap_or_else(|_| "127.0.0.1:7050".to_string());
    let game_host = std::env::var("ODMO_GAME_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    let game_port = std::env::var("ODMO_GAME_PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(7607);
    let portal_state_dir = std::env::var("ODMO_PORTAL_STATE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("odmo-portal"));

    let backend = std::sync::Arc::new(
        odmo_persistence::initialize_backend_for(ServiceRole::Character).await?,
    );

    if let Some(pg) = backend.pg_repository() {
        pg.health_check().await?;
        info!("character service PostgreSQL pool health-check OK");
    }
    let repository = backend.character_repository();
    let account_repository = backend.character_account_repository();
    let portal_bridge = backend.portal_bridge(portal_state_dir.clone())?;

    let app = CharacterApplication::new(
        CharacterServiceConfig {
            game_server: GameServerTarget {
                address: game_host,
                port: game_port,
            },
            portal_state_dir,
        },
        repository,
        account_repository,
    )
    .with_portal_bridge(portal_bridge);
    let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
    let session_factory = CharacterSessionFactory::new();
    let listener = TcpListener::bind(&bind)
        .await
        .with_context(|| format!("failed to bind character service on {bind}"))?;

    info!("character service listening on {bind}");

    run_accept_loop(
        listener,
        async {
            if let Err(error) = tokio::signal::ctrl_c().await {
                warn!("failed waiting for shutdown signal: {error}");
            }
            info!("shutdown signal received; stopping character service");
        },
        |socket, address| {
            info!("accepted character connection from {address}");
            let app = app.clone();
            let telemetry = telemetry.clone();
            let mut session = session_factory.create();
            tokio::spawn(async move {
                if let Err(error) = serve_client(socket, &app, &mut session, &telemetry).await {
                    error!("character session ended with error: {error:#}");
                }
            });
        },
    )
    .await?;

    let (frames_received, frames_rejected, active_connections) = telemetry.snapshot();
    info!(
        frames_received,
        frames_rejected,
        active_connections,
        "character service telemetry summary on shutdown"
    );

    if let Some(pg) = backend.pg_repository() {
        let telemetry = pg.telemetry_snapshot();
        info!(
            hydrate_calls = telemetry.hydrate_calls,
            hydrate_avg_us = telemetry.hydrate_avg_us,
            asset_cache_hits = telemetry.asset_cache_hits,
            asset_cache_misses = telemetry.asset_cache_misses,
            "character service shutdown drain complete"
        );
        pg.pool().close().await;
    }
    Ok(())
}

async fn run_accept_loop<F>(
    listener: TcpListener,
    shutdown: impl std::future::Future<Output = ()>,
    mut on_accept: F,
) -> anyhow::Result<()>
where
    F: FnMut(TcpStream, std::net::SocketAddr),
{
    tokio::pin!(shutdown);
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (socket, address) = accepted?;
                on_accept(socket, address);
            }
            () = &mut shutdown => {
                break;
            }
        }
    }
    Ok(())
}

#[derive(Default)]
struct ServiceTelemetry {
    frames_received: std::sync::atomic::AtomicU64,
    frames_rejected: std::sync::atomic::AtomicU64,
    active_connections: std::sync::atomic::AtomicU64,
}

impl ServiceTelemetry {
    fn track_connection(self: &std::sync::Arc<Self>) -> ActiveConnectionGuard {
        self.active_connections
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        ActiveConnectionGuard {
            telemetry: std::sync::Arc::clone(self),
        }
    }

    fn record_frame_received(&self) {
        self.frames_received
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    fn record_frame_rejected(&self) {
        self.frames_rejected
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    fn snapshot(&self) -> (u64, u64, u64) {
        (
            self.frames_received
                .load(std::sync::atomic::Ordering::Relaxed),
            self.frames_rejected
                .load(std::sync::atomic::Ordering::Relaxed),
            self.active_connections
                .load(std::sync::atomic::Ordering::Relaxed),
        )
    }
}

struct ActiveConnectionGuard {
    telemetry: std::sync::Arc<ServiceTelemetry>,
}

impl Drop for ActiveConnectionGuard {
    fn drop(&mut self) {
        self.telemetry
            .active_connections
            .fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

async fn serve_client(
    mut socket: TcpStream,
    app: &CharacterApplication,
    session: &mut odmo_application::character::CharacterSession,
    telemetry: &std::sync::Arc<ServiceTelemetry>,
) -> anyhow::Result<()> {
    let _conn_guard = telemetry.track_connection();
    // Send initial server handshake (opcode -1, 22-byte framed header).
    let mut initial_handshake = vec![0u8; 22];
    initial_handshake[0..4].copy_from_slice(&22u32.to_le_bytes());
    initial_handshake[4..6].copy_from_slice(&(-1i16).to_le_bytes());
    initial_handshake[6..8].copy_from_slice(&session.handshake_seed.to_le_bytes());
    let checksum: u32 = 22u32 ^ 0x2B4D1A3Cu32;
    initial_handshake[18..22].copy_from_slice(&checksum.to_le_bytes());

    info!(
        "sending initial character handshake (22 bytes, seed={}): {:02X?}",
        session.handshake_seed,
        &initial_handshake[..]
    );
    socket.write_all(&initial_handshake).await?;
    socket.flush().await.ok();
    info!("character handshake sent, waiting for client...");

    loop {
        let frame = match read_frame(&mut socket).await {
            Ok(frame) => frame,
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(error) => return Err(error.into()),
        };

        let raw = match PacketReader::from_frame(&frame) {
            Ok(packet) => {
                telemetry.record_frame_received();
                info!(
                    "character packet opcode={} payload_len={}",
                    packet.packet_type,
                    packet.payload.len()
                );
                packet
            }
            Err(error) => {
                telemetry.record_frame_rejected();
                warn!("dropping invalid character packet: {error}");
                continue;
            }
        };

        let request = match CharacterRequest::try_from(raw) {
            Ok(request) => {
                info!("parsed character request: {request:?}");
                request
            }
            Err(error) => {
                warn!("unsupported character request: {error}");
                continue;
            }
        };

        let creating_character = matches!(request, CharacterRequest::CreateCharacter { .. });
        match app.handle_request(session, request).await {
            Ok(responses) => {
                info!("sending {} character response(s)", responses.len());
                for response in responses {
                    let modern = ensure_modern_frame(&response);
                    info!("sending response len={}", modern.len());
                    socket.write_all(&modern).await?;
                }
            }
            Err(error) => {
                warn!("character request rejected: {error}");
                if creating_character && matches!(error, CharacterFlowError::Storage(_)) {
                    let failure = CharacterCreationFailedPacket {
                        result: CharacterCreationFailure::Generic,
                    }
                    .encode();
                    socket.write_all(&ensure_modern_frame(&failure)).await?;
                }
                if matches!(
                    error,
                    CharacterFlowError::Unauthenticated
                        | CharacterFlowError::MissingTransferTicket(_)
                ) {
                    break;
                }
            }
        }
    }

    Ok(())
}

fn ensure_modern_frame(frame: &[u8]) -> Vec<u8> {
    if frame.len() >= 10
        && let (Some(len_bytes), Some(csum_bytes)) = (
            frame.get(0..4).and_then(|s| <[u8; 4]>::try_from(s).ok()),
            frame
                .get(frame.len() - 4..)
                .and_then(|s| <[u8; 4]>::try_from(s).ok()),
        )
    {
        let u32_len = u32::from_le_bytes(len_bytes) as usize;
        if u32_len == frame.len() {
            let checksum = u32::from_le_bytes(csum_bytes);
            if checksum == (u32_len as u32) ^ 0x2B4D1A3C_u32 {
                return frame.to_vec();
            }
        }
    }

    if frame.len() >= 6 {
        let opcode = &frame[2..4];
        let payload = &frame[4..frame.len() - 2];
        let modern_len = (payload.len() + 10) as u32;
        let mut modern = Vec::with_capacity(modern_len as usize);
        modern.extend_from_slice(&modern_len.to_le_bytes());
        modern.extend_from_slice(opcode);
        modern.extend_from_slice(payload);
        let checksum = modern_len ^ 0x2B4D1A3C_u32;
        modern.extend_from_slice(&checksum.to_le_bytes());
        return modern;
    }

    frame.to_vec()
}

const MIN_FRAME_LEN: usize = 6;
const MAX_FRAME_LEN: usize = 65_535;

async fn read_frame(socket: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut header = [0_u8; 4];
    socket.read_exact(&mut header).await?;
    let length = if header[2] == 0 && header[3] == 0 && u32::from_le_bytes(header) >= 10 {
        u32::from_le_bytes(header) as usize
    } else {
        u16::from_le_bytes([header[0], header[1]]) as usize
    };
    if !(MIN_FRAME_LEN..=MAX_FRAME_LEN).contains(&length) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("invalid character frame length: {length}"),
        ));
    }
    let mut frame = vec![0_u8; length];
    frame[0..4].copy_from_slice(&header);
    socket.read_exact(&mut frame[4..]).await?;
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn read_frame_rejects_short_headers_without_panicking() -> std::io::Result<()> {
        for bad_len in [0u16, 1, 3, 5] {
            let listener = TcpListener::bind("127.0.0.1:0").await?;
            let addr = listener.local_addr()?;
            let client = tokio::spawn(async move {
                let mut stream = TcpStream::connect(addr).await?;
                let mut hdr = [0u8; 4];
                hdr[0..2].copy_from_slice(&bad_len.to_le_bytes());
                stream.write_all(&hdr).await?;
                Ok::<(), std::io::Error>(())
            });
            let (mut server, _) = listener.accept().await?;
            let err = read_frame(&mut server).await.unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
            client.await.unwrap()?;
        }
        Ok(())
    }

    #[tokio::test]
    async fn read_frame_rejects_oversized_and_bad_checksum_while_valid_greeting_succeeds()
    -> std::io::Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        // 1. Oversized frame (> MAX_FRAME) is rejected with InvalidData.
        let bad_client = tokio::spawn(async move {
            let mut stream = TcpStream::connect(addr).await?;
            stream.write_all(&(16_u32 * 1024 * 1024).to_le_bytes()).await?;
            Ok::<(), std::io::Error>(())
        });
        let (mut server, _) = listener.accept().await?;
        let err = read_frame(&mut server).await.unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
        bad_client.await.unwrap()?;

        // 2. Bad-checksum 16-byte frame is rejected by PacketReader::from_frame.
        let mut bad_csum = [0_u8; 16];
        bad_csum[..4].copy_from_slice(&16_u32.to_le_bytes());
        bad_csum[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
        bad_csum[12..16].copy_from_slice(&(16_u32 ^ 0x0000_DEAD).to_le_bytes());
        assert!(PacketReader::from_frame(&bad_csum).is_err());

        // 3. Valid 22-byte server greeting (opcode -1) round-trips cleanly over loopback TCP.
        let mut greeting = [0_u8; 22];
        greeting[..4].copy_from_slice(&22_u32.to_le_bytes());
        greeting[4..6].copy_from_slice(&(-1_i16).to_le_bytes());
        greeting[18..22].copy_from_slice(&(22_u32 ^ 0x2B4D1A3C).to_le_bytes());
        let good_client = tokio::spawn(async move {
            let mut stream = TcpStream::connect(addr).await?;
            stream.write_all(&greeting).await?;
            Ok::<(), std::io::Error>(())
        });
        let (mut server2, _) = listener.accept().await?;
        let frame = read_frame(&mut server2).await?;
        let parsed = PacketReader::from_frame(&frame).expect("valid greeting frame");
        assert_eq!(parsed.packet_type, -1);
        good_client.await.unwrap()?;

        Ok(())
    }

    #[test]
    fn service_telemetry_raii_guard_and_frame_counters_track_lifecycle() {
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        {
            let _guard = telemetry.track_connection();
            telemetry.record_frame_received();
            telemetry.record_frame_rejected();
            assert_eq!(telemetry.snapshot(), (1, 1, 1));
        }
        assert_eq!(telemetry.snapshot(), (1, 1, 0));
    }

    #[tokio::test]
    async fn accept_loop_cancels_cleanly_on_shutdown_signal_and_flushes_telemetry()
    -> anyhow::Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let (accepted_tx, accepted_rx) = tokio::sync::oneshot::channel::<()>();
        let mut accepted_tx = Some(accepted_tx);

        let loop_telemetry = telemetry.clone();
        let server_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |_socket, _addr| {
                    let _guard = loop_telemetry.track_connection();
                    loop_telemetry.record_frame_received();
                    if let Some(tx) = accepted_tx.take() {
                        let _ = tx.send(());
                    }
                },
            )
            .await
        });

        let client = TcpStream::connect(addr).await?;
        accepted_rx.await.expect("connection accepted");
        drop(client);

        let _ = shutdown_tx.send(());
        server_task.await??;

        assert_eq!(telemetry.snapshot(), (1, 0, 0));
        Ok(())
    }

    #[tokio::test]
    async fn failed_character_create_write_returns_generic_failure() -> anyhow::Result<()> {
        use odmo_application::portal::PortalBridge;
        use odmo_protocol::{opcode::character, writer::PacketWriter};
        use odmo_types::TransferTicket;

        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-create-write-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let db_path = test_dir.join("db.json");
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            db_path.clone(),
        )?);
        let portal = PortalBridge::from_json(test_dir.join("portal"))?;
        let transfer_code = u32::MAX;
        portal
            .store_transfer_ticket(&TransferTicket {
                account_id: 1,
                server_id: 1,
                token: transfer_code.to_string(),
            })
            .await?;
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: String::new(),
                    port: 0,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        )
        .with_portal_bridge(portal);

        std::fs::remove_file(&db_path)?;
        std::fs::create_dir(&db_path)?;

        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        let mut client = TcpStream::connect(listener.local_addr()?).await?;
        let (server, _) = listener.accept().await?;
        let server_task = tokio::spawn(async move {
            let mut session = CharacterSessionFactory::new().create();
            let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
            serve_client(server, &app, &mut session, &telemetry).await
        });

        let exchange = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            read_frame(&mut client).await?;
            let mut list = PacketWriter::new(character::REQUEST_CHARACTERS);
            list.write_u32(0);
            list.write_u32(1);
            list.write_u32(transfer_code);
            client
                .write_all(&ensure_modern_frame(&list.finalize()))
                .await?;
            let list_reply = PacketReader::from_frame(&read_frame(&mut client).await?)?;
            assert_eq!(list_reply.packet_type, character::CHARACTER_LIST);

            let mut create = PacketWriter::new(character::CREATE_CHARACTER);
            create.write_u8(3);
            create.write_i32(80_001);
            create.write_bytes(&[b'A'; 8]);
            create.write_bytes(&[0; 25]);
            create.write_i32(31_001);
            create.write_bytes(&[b'B'; 8]);
            create.write_bytes(&[0; 25]);
            client
                .write_all(&ensure_modern_frame(&create.finalize()))
                .await?;
            let reply = PacketReader::from_frame(&read_frame(&mut client).await?)?;
            assert_eq!(reply.packet_type, character::CHARACTER_CREATION_FAILED);
            assert_eq!(
                reply.payload,
                (CharacterCreationFailure::Generic as u32).to_le_bytes()
            );
            Ok::<_, anyhow::Error>(())
        })
        .await;
        drop(client);
        server_task.await??;
        std::fs::remove_dir_all(&test_dir)?;
        exchange??;
        Ok(())
    }

    #[tokio::test]
    async fn eight_concurrent_loopback_clients_handshake_mixed_frames_and_shutdown_cleanly()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-stress-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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
            tokio::time::timeout(std::time::Duration::from_secs(5), client)
                .await
                .expect("client task timed out")??;
        }

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;

        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 8);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 8, "expected >= 8 valid frames, got {received}");
        assert!(rejected >= 4, "expected >= 4 rejected frames, got {rejected}");
        assert_eq!(active, 0, "expected 0 active connections after teardown");
        Ok(())
    }

    #[tokio::test]
    async fn full_lifecycle_loopback_session_handles_request_and_shuts_down_cleanly()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-lifecycle-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handle: std::sync::Arc<std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handle = server_handle.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
                    });
                    *loop_handle.lock().expect("handle lock") = Some(handle);
                },
            )
            .await
        });

        let mut client = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        assert_eq!(PacketReader::from_frame(&greeting)?.packet_type, -1);

        let mut hs_reply = [0_u8; 16];
        hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
        hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
        hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());
        client.write_all(&hs_reply).await?;

        // Send CheckNameDuplicity (opcode 1302) with modern UTF-8 name "FreshTamer" and verify S2C 1302.
        let name = b"FreshTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());
        client.write_all(&name_req).await?;

        let reply_frame =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                .await
                .expect("S2C AvailableName reply timed out")?;
        let parsed = PacketReader::from_frame(&reply_frame)?;
        assert_eq!(parsed.packet_type, 1302);

        client.shutdown().await?;
        drop(client);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handle = server_handle.lock().expect("handle lock").take();
        if let Some(handle) = handle {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 2, "expected >= 2 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn fragmented_chunked_tcp_request_reassembles_cleanly_and_returns_valid_s2c_reply()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-chunked-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handle: std::sync::Arc<std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handle = server_handle.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
                    });
                    *loop_handle.lock().expect("handle lock") = Some(handle);
                },
            )
            .await
        });

        let mut client = TcpStream::connect(addr).await?;
        client.set_nodelay(true)?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        assert_eq!(PacketReader::from_frame(&greeting)?.packet_type, -1);

        let mut hs_reply = [0_u8; 16];
        hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
        hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
        hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());
        client.write_all(&hs_reply).await?;

        // Send CheckNameDuplicity (1302) split across 1-3 byte TCP chunks.
        let name = b"ChunkTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());
        for chunk in name_req.chunks(3) {
            client.write_all(chunk).await?;
            client.flush().await?;
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }

        let reply_frame =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                .await
                .expect("fragmented S2C AvailableName reply timed out")?;
        let parsed = PacketReader::from_frame(&reply_frame)?;
        assert_eq!(parsed.packet_type, 1302);

        client.shutdown().await?;
        drop(client);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handle = server_handle.lock().expect("handle lock").take();
        if let Some(handle) = handle {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 2, "expected >= 2 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn pipelined_coalesced_tcp_requests_yield_all_three_s2c_replies_and_clean_teardown()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-pipelined-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handle: std::sync::Arc<std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(None));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handle = server_handle.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
                    });
                    *loop_handle.lock().expect("handle lock") = Some(handle);
                },
            )
            .await
        });

        let mut client = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        assert_eq!(PacketReader::from_frame(&greeting)?.packet_type, -1);

        let mut hs_reply = [0_u8; 16];
        hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
        hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
        hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());
        client.write_all(&hs_reply).await?;

        // Coalesce 3 valid CheckNameDuplicity (1302) frames into a single TCP write_all.
        let mut pipelined = Vec::new();
        for name in [&b"PipeOne"[..], &b"PipeTwo"[..], &b"PipeThree"[..]] {
            let total_len = 10 + 2 + name.len();
            pipelined.extend_from_slice(&(total_len as u32).to_le_bytes());
            pipelined.extend_from_slice(&1302_i16.to_le_bytes());
            pipelined.extend_from_slice(&(name.len() as u16).to_le_bytes());
            pipelined.extend_from_slice(name);
            pipelined.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());
        }
        client.write_all(&pipelined).await?;

        for _ in 0..3 {
            let reply_frame =
                tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                    .await
                    .expect("pipelined S2C AvailableName reply timed out")?;
            let parsed = PacketReader::from_frame(&reply_frame)?;
            assert_eq!(parsed.packet_type, 1302);
        }

        client.shutdown().await?;
        drop(client);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handle = server_handle.lock().expect("handle lock").take();
        if let Some(handle) = handle {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 4, "expected >= 4 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn rogue_zero_and_u32_max_headers_reject_without_disrupting_sibling_client()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-rogue-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        // Healthy sibling client completes CheckNameDuplicity (1302) cleanly on the same accept loop.
        let mut healthy = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        healthy.read_exact(&mut greeting).await?;
        healthy.write_all(&hs_reply).await?;
        let name = b"SafeTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());
        healthy.write_all(&name_req).await?;
        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut healthy))
                .await
                .expect("healthy sibling reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        healthy.shutdown().await?;
        drop(healthy);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 3);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, _rejected, active) = telemetry.snapshot();
        assert!(received >= 2);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn abrupt_mid_frame_eof_isolates_without_disrupting_sibling_client() -> anyhow::Result<()>
    {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-abrupt-eof-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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
        truncated_payload.extend_from_slice(&1302_i16.to_le_bytes());
        truncated_payload.extend_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD]);

        for partial in [&[0x10_u8, 0x00, 0x00][..], truncated_payload.as_slice()] {
            let mut rogue = TcpStream::connect(addr).await?;
            let mut greeting = [0_u8; 22];
            rogue.read_exact(&mut greeting).await?;
            rogue.write_all(&hs_reply).await?;
            rogue.write_all(partial).await?;
            drop(rogue);
        }

        // Healthy sibling client completes CheckNameDuplicity (1302) cleanly on the same accept loop.
        let mut healthy = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        healthy.read_exact(&mut greeting).await?;
        healthy.write_all(&hs_reply).await?;
        let name = b"SafeTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());
        healthy.write_all(&name_req).await?;
        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut healthy))
                .await
                .expect("healthy sibling reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        healthy.shutdown().await?;
        drop(healthy);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 3);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, _rejected, active) = telemetry.snapshot();
        assert!(received >= 2);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn bad_checksum_and_wrong_opcode_handshake_isolate_without_disrupting_sibling_client()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-bad-hs-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        // Rogue 2: valid-checksum CheckNameDuplicity (1302) sent instead of handshake (-2).
        let name = b"SafeTamer";
        let total_len = 10 + 2 + name.len();
        let mut wrong_opcode_hs = Vec::with_capacity(total_len);
        wrong_opcode_hs.extend_from_slice(&(total_len as u32).to_le_bytes());
        wrong_opcode_hs.extend_from_slice(&1302_i16.to_le_bytes());
        wrong_opcode_hs.extend_from_slice(&(name.len() as u16).to_le_bytes());
        wrong_opcode_hs.extend_from_slice(name);
        wrong_opcode_hs.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        for bad_frame in [bad_checksum_hs.as_slice(), wrong_opcode_hs.as_slice()] {
            let mut rogue = TcpStream::connect(addr).await?;
            let mut greeting = [0_u8; 22];
            rogue.read_exact(&mut greeting).await?;
            rogue.write_all(bad_frame).await?;
            rogue.shutdown().await?;
        }

        // Healthy sibling client completes handshake (-2) + CheckNameDuplicity (1302 -> 1302) cleanly.
        let mut hs_reply = [0_u8; 16];
        hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
        hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
        hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

        let mut healthy = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        healthy.read_exact(&mut greeting).await?;
        healthy.write_all(&hs_reply).await?;
        healthy.write_all(&wrong_opcode_hs).await?;
        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut healthy))
                .await
                .expect("healthy sibling reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        healthy.shutdown().await?;
        drop(healthy);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 3);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, _rejected, active) = telemetry.snapshot();
        assert!(received >= 2);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn graceful_shutdown_under_active_idle_connections_terminates_cleanly()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-idle-shutdown-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop hung under idle connections")??;

        // Disconnect all idle clients and verify session tasks & active_connections drain cleanly.
        drop(idle_clients);
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 3);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (_received, _rejected, active) = telemetry.snapshot();
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn two_client_partial_disconnect_preserves_remaining_session() -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-partial-dc-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"SafeTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut client1 = TcpStream::connect(addr).await?;
        let mut greeting1 = [0_u8; 22];
        client1.read_exact(&mut greeting1).await?;
        client1.write_all(&hs_reply).await?;
        client1.write_all(&name_req).await?;
        let reply1 =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client1))
                .await
                .expect("client1 initial reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply1)?.packet_type, 1302);

        let mut client2 = TcpStream::connect(addr).await?;
        let mut greeting2 = [0_u8; 22];
        client2.read_exact(&mut greeting2).await?;
        client2.write_all(&hs_reply).await?;
        client2.write_all(&name_req).await?;
        let reply2 =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client2))
                .await
                .expect("client2 initial reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply2)?.packet_type, 1302);

        let (_, _, active_both) = telemetry.snapshot();
        assert_eq!(active_both, 2);

        client1.shutdown().await?;
        drop(client1);
        let handle1 = {
            let mut guard = server_handles.lock().expect("handles lock");
            assert_eq!(guard.len(), 2);
            guard.remove(0)
        };
        tokio::time::timeout(std::time::Duration::from_secs(5), handle1)
            .await
            .expect("client1 session task timed out")?;
        let (_, _, active_after_first) = telemetry.snapshot();
        assert_eq!(active_after_first, 1);

        client2.write_all(&name_req).await?;
        let reply2_again =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client2))
                .await
                .expect("client2 follow-up reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply2_again)?.packet_type, 1302);

        client2.shutdown().await?;
        drop(client2);
        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let remaining = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(remaining.len(), 1);
        for handle in remaining {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("client2 session task timed out")?;
        }

        let (received, rejected, active_final) = telemetry.snapshot();
        assert!(received >= 5, "expected >= 5 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active_final, 0);
        Ok(())
    }

    #[tokio::test]
    async fn sixteen_client_two_wave_burst_tracks_telemetry_and_shuts_down_cleanly()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-two-wave-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

                    let name = b"WaveTamer";
                    let total_len = 10 + 2 + name.len();
                    let mut name_req = Vec::with_capacity(total_len);
                    name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
                    name_req.extend_from_slice(&1302_i16.to_le_bytes());
                    name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
                    name_req.extend_from_slice(name);
                    name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());
                    client.write_all(&name_req).await?;

                    let reply = tokio::time::timeout(
                        std::time::Duration::from_secs(5),
                        read_frame(&mut client),
                    )
                    .await
                    .expect("wave client reply timed out")?;
                    assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
                    client.shutdown().await?;
                    Ok::<(), anyhow::Error>(())
                }));
            }
            for task in client_tasks {
                task.await??;
            }
        }

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 16);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 32, "expected >= 32 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn unknown_opcode_post_handshake_isolates_without_disrupting_sibling_client()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-unknown-op-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        // Healthy sibling client completes CheckNameDuplicity (1302 -> 1302) cleanly.
        let mut healthy = TcpStream::connect(addr).await?;
        healthy.read_exact(&mut greeting).await?;
        healthy.write_all(&hs_reply).await?;
        let name = b"SafeTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());
        healthy.write_all(&name_req).await?;
        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut healthy))
                .await
                .expect("healthy sibling reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        healthy.shutdown().await?;
        drop(healthy);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 2);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, _rejected, active) = telemetry.snapshot();
        assert!(received >= 3);
        assert_eq!(active, 0);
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
                |_socket, _addr| {},
            )
            .await
        });

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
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
    async fn rapid_sequential_reconnect_cycles_reset_state_and_drain_cleanly() -> anyhow::Result<()>
    {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-reconnect-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"CycleTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        for _cycle in 0..5 {
            let mut client = TcpStream::connect(addr).await?;
            let mut greeting = [0_u8; 22];
            client.read_exact(&mut greeting).await?;
            client.write_all(&hs_reply).await?;
            client.write_all(&name_req).await?;
            let reply =
                tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                    .await
                    .expect("reconnect cycle reply timed out")?;
            assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
            client.shutdown().await?;
            drop(client);
        }

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 5);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 10, "expected >= 10 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn empty_payload_for_payload_opcode_isolates_without_disrupting_sibling_client()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-empty-payload-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        // Rogue client sends valid-checksum 10-byte empty-payload CheckNameDuplicity (1302) frame.
        let mut empty_name_req = [0_u8; 10];
        empty_name_req[..4].copy_from_slice(&10_u32.to_le_bytes());
        empty_name_req[4..6].copy_from_slice(&1302_i16.to_le_bytes());
        empty_name_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

        let mut rogue = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        rogue.read_exact(&mut greeting).await?;
        rogue.write_all(&hs_reply).await?;
        rogue.write_all(&empty_name_req).await?;
        rogue.shutdown().await?;
        drop(rogue);

        // Healthy sibling client completes CheckNameDuplicity (1302 -> 1302) cleanly.
        let mut healthy = TcpStream::connect(addr).await?;
        healthy.read_exact(&mut greeting).await?;
        healthy.write_all(&hs_reply).await?;
        let name = b"SafeTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());
        healthy.write_all(&name_req).await?;
        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut healthy))
                .await
                .expect("healthy sibling reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        healthy.shutdown().await?;
        drop(healthy);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 2);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, _rejected, active) = telemetry.snapshot();
        assert!(received >= 3);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn valid_frame_followed_by_bad_checksum_isolates_without_disrupting_sibling_client()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-trailing-bad-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"SafeTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut bad_trailing = [0_u8; 10];
        bad_trailing[..4].copy_from_slice(&10_u32.to_le_bytes());
        bad_trailing[4..6].copy_from_slice(&1302_i16.to_le_bytes());
        bad_trailing[6..10].copy_from_slice(&((10_u32 ^ 0x2B4D1A3C) ^ 1).to_le_bytes());

        let mut coalesced = Vec::with_capacity(total_len + 10);
        coalesced.extend_from_slice(&name_req);
        coalesced.extend_from_slice(&bad_trailing);

        let mut rogue = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        rogue.read_exact(&mut greeting).await?;
        rogue.write_all(&hs_reply).await?;
        rogue.write_all(&coalesced).await?;
        let first_reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut rogue))
                .await
                .expect("first valid reply timed out")?;
        assert_eq!(PacketReader::from_frame(&first_reply)?.packet_type, 1302);
        rogue.shutdown().await?;
        drop(rogue);

        let mut healthy = TcpStream::connect(addr).await?;
        healthy.read_exact(&mut greeting).await?;
        healthy.write_all(&hs_reply).await?;
        healthy.write_all(&name_req).await?;
        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut healthy))
                .await
                .expect("healthy sibling reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        healthy.shutdown().await?;
        drop(healthy);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 2);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 4);
        assert!(rejected >= 1, "expected >= 1 rejected frame, got {rejected}");
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn immediate_pre_greeting_disconnect_drains_without_disrupting_sibling_client()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-pre-greeting-dc-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        // Healthy sibling completes handshake + CheckNameDuplicity (1302 -> 1302) cleanly.
        let mut hs_reply = [0_u8; 16];
        hs_reply[..4].copy_from_slice(&16_u32.to_le_bytes());
        hs_reply[4..6].copy_from_slice(&(-2_i16).to_le_bytes());
        hs_reply[12..16].copy_from_slice(&(16_u32 ^ 0x2B4D1A3C).to_le_bytes());

        let name = b"SafeTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut healthy = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        healthy.read_exact(&mut greeting).await?;
        healthy.write_all(&hs_reply).await?;
        healthy.write_all(&name_req).await?;
        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut healthy))
                .await
                .expect("healthy sibling reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        healthy.shutdown().await?;
        drop(healthy);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 5);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, _rejected, active) = telemetry.snapshot();
        assert!(received >= 2);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn legacy_16bit_frame_rejects_without_disrupting_modern_sibling_client()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-legacy-16bit-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        // Rogue client sends a legacy 16-bit frame: [u16 len=6][i16 opcode=1302][u16 len^6716].
        let mut legacy_frame = [0_u8; 6];
        legacy_frame[..2].copy_from_slice(&6_u16.to_le_bytes());
        legacy_frame[2..4].copy_from_slice(&1302_i16.to_le_bytes());
        legacy_frame[4..6].copy_from_slice(&(6_u16 ^ 6716_u16).to_le_bytes());

        let mut rogue = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        rogue.read_exact(&mut greeting).await?;
        rogue.write_all(&hs_reply).await?;
        rogue.write_all(&legacy_frame).await?;
        rogue.shutdown().await?;
        drop(rogue);

        // Modern 32-bit sibling client completes CheckNameDuplicity (1302 -> 1302) cleanly.
        let mut healthy = TcpStream::connect(addr).await?;
        healthy.read_exact(&mut greeting).await?;
        healthy.write_all(&hs_reply).await?;
        let name = b"SafeTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());
        healthy.write_all(&name_req).await?;
        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut healthy))
                .await
                .expect("healthy sibling reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        healthy.shutdown().await?;
        drop(healthy);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 2);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, _rejected, active) = telemetry.snapshot();
        assert!(received >= 2);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn duplicate_post_auth_handshake_isolates_without_disrupting_sibling_client()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-dup-hs-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        // Healthy sibling client completes handshake + CheckNameDuplicity (1302 -> 1302) cleanly.
        let mut healthy = TcpStream::connect(addr).await?;
        healthy.read_exact(&mut greeting).await?;
        healthy.write_all(&hs_reply).await?;
        let name = b"SafeTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());
        healthy.write_all(&name_req).await?;
        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut healthy))
                .await
                .expect("healthy sibling reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        healthy.shutdown().await?;
        drop(healthy);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 2);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, _rejected, active) = telemetry.snapshot();
        assert!(received >= 3);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn keep_connection_heartbeats_preserve_session_and_follow_up_request()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-keepalive-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"KeepAliveTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut client = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        client.write_all(&hs_reply).await?;
        for _ in 0..3 {
            client.write_all(&keep_alive).await?;
        }
        client.write_all(&name_req).await?;

        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                .await
                .expect("post-heartbeat reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        client.shutdown().await?;
        drop(client);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 1);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 5, "expected >= 5 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn interleaved_coalesced_heartbeats_and_requests_yield_both_s2c_replies()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-interleaved-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"BurstTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut burst = Vec::with_capacity(20 + 2 * total_len);
        burst.extend_from_slice(&keep_alive);
        burst.extend_from_slice(&name_req);
        burst.extend_from_slice(&keep_alive);
        burst.extend_from_slice(&name_req);

        let mut client = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        client.write_all(&hs_reply).await?;
        client.write_all(&burst).await?;

        for _ in 0..2 {
            let reply =
                tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                    .await
                    .expect("interleaved burst reply timed out")?;
            assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        }
        client.shutdown().await?;
        drop(client);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 1);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 5, "expected >= 5 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn four_profile_mixed_workload_isolates_rogue_and_serves_all_healthy_clients()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-4profile-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"MixTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut bad_frame = [0_u8; 10];
        bad_frame[..4].copy_from_slice(&10_u32.to_le_bytes());
        bad_frame[4..6].copy_from_slice(&1302_i16.to_le_bytes());
        bad_frame[6..10].copy_from_slice(&((10_u32 ^ 0x2B4D1A3C) ^ 1).to_le_bytes());

        let req_a = name_req.clone();
        let task_a = tokio::spawn(async move {
            let mut c = TcpStream::connect(addr).await?;
            let mut g = [0_u8; 22];
            c.read_exact(&mut g).await?;
            c.write_all(&hs_reply).await?;
            let mut burst = Vec::with_capacity(req_a.len() * 2);
            burst.extend_from_slice(&req_a);
            burst.extend_from_slice(&req_a);
            c.write_all(&burst).await?;
            for _ in 0..2 {
                let r = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c))
                    .await
                    .expect("client A reply timed out")?;
                assert_eq!(PacketReader::from_frame(&r)?.packet_type, 1302);
            }
            c.shutdown().await?;
            Ok::<(), anyhow::Error>(())
        });

        let req_b = name_req.clone();
        let task_b = tokio::spawn(async move {
            let mut c = TcpStream::connect(addr).await?;
            let mut g = [0_u8; 22];
            c.read_exact(&mut g).await?;
            c.write_all(&hs_reply).await?;
            for chunk in req_b.chunks(2) {
                c.write_all(chunk).await?;
            }
            let r = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c))
                .await
                .expect("client B reply timed out")?;
            assert_eq!(PacketReader::from_frame(&r)?.packet_type, 1302);
            c.shutdown().await?;
            Ok::<(), anyhow::Error>(())
        });

        let task_c = tokio::spawn(async move {
            let mut c = TcpStream::connect(addr).await?;
            let mut g = [0_u8; 22];
            c.read_exact(&mut g).await?;
            c.write_all(&hs_reply).await?;
            c.write_all(&keep_alive).await?;
            c.write_all(&name_req).await?;
            let r = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c))
                .await
                .expect("client C reply timed out")?;
            assert_eq!(PacketReader::from_frame(&r)?.packet_type, 1302);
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
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 4);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 8, "expected >= 8 valid frames, got {received}");
        assert!(rejected >= 1, "expected >= 1 rejected frame, got {rejected}");
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn ten_request_long_lived_session_continuity_returns_all_ten_s2c_replies()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-long-lived-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"SteadyTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut client = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        client.write_all(&hs_reply).await?;

        for _ in 0..10 {
            client.write_all(&name_req).await?;
            let reply =
                tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                    .await
                    .expect("long-lived session reply timed out")?;
            assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        }
        client.shutdown().await?;
        drop(client);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 1);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 11, "expected >= 11 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn deterministic_telemetry_monotonicity_and_reject_accounting() -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-telemetry-mono-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"MonoTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut bad_frame = [0_u8; 10];
        bad_frame[..4].copy_from_slice(&10_u32.to_le_bytes());
        bad_frame[4..6].copy_from_slice(&1302_i16.to_le_bytes());
        bad_frame[6..10].copy_from_slice(&((10_u32 ^ 0x2B4D1A3C) ^ 1).to_le_bytes());

        // Client 1: handshake + 3 valid requests.
        let mut c1 = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        c1.read_exact(&mut greeting).await?;
        c1.write_all(&hs_reply).await?;
        for _ in 0..3 {
            c1.write_all(&name_req).await?;
            let r = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c1))
                .await
                .expect("client1 reply timed out")?;
            assert_eq!(PacketReader::from_frame(&r)?.packet_type, 1302);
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
        for _ in 0..2 {
            c3.write_all(&name_req).await?;
            let r = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c3))
                .await
                .expect("client3 reply timed out")?;
            assert_eq!(PacketReader::from_frame(&r)?.packet_type, 1302);
        }
        c3.shutdown().await?;
        drop(c3);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 3);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 8, "expected >= 8 valid frames, got {received}");
        assert!(rejected >= 1, "expected >= 1 rejected frame, got {rejected}");
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn concurrent_bad_checksum_flood_isolates_from_dual_healthy_clients() -> anyhow::Result<()>
    {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-flood-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"FloodSafe";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut bad_frame = [0_u8; 10];
        bad_frame[..4].copy_from_slice(&10_u32.to_le_bytes());
        bad_frame[4..6].copy_from_slice(&1302_i16.to_le_bytes());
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
            let req = name_req.clone();
            tasks.push(tokio::spawn(async move {
                let mut c = TcpStream::connect(addr).await?;
                let mut g = [0_u8; 22];
                c.read_exact(&mut g).await?;
                c.write_all(&hs_reply).await?;
                for _ in 0..2 {
                    c.write_all(&req).await?;
                    let r = tokio::time::timeout(
                        std::time::Duration::from_secs(5),
                        read_frame(&mut c),
                    )
                    .await
                    .expect("healthy client reply timed out")?;
                    assert_eq!(PacketReader::from_frame(&r)?.packet_type, 1302);
                }
                c.shutdown().await?;
                Ok::<(), anyhow::Error>(())
            }));
        }
        for task in tasks {
            task.await??;
        }

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 6);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 10, "expected >= 10 valid frames, got {received}");
        assert!(rejected >= 4, "expected >= 4 rejected frames, got {rejected}");
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn in_flight_requests_complete_and_drain_cleanly_on_immediate_shutdown()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-inflight-sd-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"RaceTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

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
            c.write_all(&name_req).await?;
        }
        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;

        for mut c in clients {
            let r = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c))
                .await
                .expect("in-flight reply timed out")?;
            assert_eq!(PacketReader::from_frame(&r)?.packet_type, 1302);
            c.shutdown().await?;
        }

        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 2);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 4, "expected >= 4 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn truncated_handshake_eof_and_pre_handshake_oversized_length_isolate()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-trunc-hs-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        // Healthy sibling completes handshake + CheckNameDuplicity (1302 -> 1302) cleanly.
        let mut healthy = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        healthy.read_exact(&mut greeting).await?;
        healthy.write_all(&hs_reply).await?;
        let name = b"SafeTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());
        healthy.write_all(&name_req).await?;
        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut healthy))
                .await
                .expect("healthy sibling reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        healthy.shutdown().await?;
        drop(healthy);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 3);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, _rejected, active) = telemetry.snapshot();
        assert!(received >= 2);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn extended_30_byte_handshake_completes_and_serves_valid_request() -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-ext-hs30-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"ExtHsTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut client = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        client.write_all(&hs_30).await?;
        client.write_all(&name_req).await?;

        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                .await
                .expect("30-byte handshake reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        client.shutdown().await?;
        drop(client);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 1);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 2);
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn coalesced_30_byte_handshake_and_first_request_pipelining_succeeds()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-coalesced-hs30-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"PipeHsTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut coalesced = Vec::with_capacity(30 + total_len);
        coalesced.extend_from_slice(&hs_30);
        coalesced.extend_from_slice(&name_req);

        let mut client = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        client.write_all(&coalesced).await?;

        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                .await
                .expect("coalesced handshake+request reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        client.shutdown().await?;
        drop(client);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 1);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 2);
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn fragmented_3_byte_chunked_30_byte_handshake_reassembles_cleanly() -> anyhow::Result<()>
    {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-frag-hs30-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"FragHsTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut client = TcpStream::connect(addr).await?;
        client.set_nodelay(true)?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        for chunk in hs_30.chunks(3) {
            client.write_all(chunk).await?;
        }
        client.write_all(&name_req).await?;

        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                .await
                .expect("fragmented 30-byte handshake reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        client.shutdown().await?;
        drop(client);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 1);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 2);
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn concurrent_mixed_16_and_30_byte_handshakes_serve_both_clients() -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-mixed-hs-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"DualHsTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let req1 = name_req.clone();
        let t1 = tokio::spawn(async move {
            let mut c = TcpStream::connect(addr).await?;
            let mut g = [0_u8; 22];
            c.read_exact(&mut g).await?;
            c.write_all(&hs_16).await?;
            c.write_all(&req1).await?;
            let r = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c))
                .await
                .expect("16-byte handshake client reply timed out")?;
            assert_eq!(PacketReader::from_frame(&r)?.packet_type, 1302);
            c.shutdown().await?;
            Ok::<(), anyhow::Error>(())
        });

        let t2 = tokio::spawn(async move {
            let mut c = TcpStream::connect(addr).await?;
            let mut g = [0_u8; 22];
            c.read_exact(&mut g).await?;
            c.write_all(&hs_30).await?;
            c.write_all(&name_req).await?;
            let r = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c))
                .await
                .expect("30-byte handshake client reply timed out")?;
            assert_eq!(PacketReader::from_frame(&r)?.packet_type, 1302);
            c.shutdown().await?;
            Ok::<(), anyhow::Error>(())
        });

        t1.await??;
        t2.await??;

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 2);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 4);
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn bad_checksum_30_byte_handshake_rejects_without_disrupting_sibling()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-bad-hs30-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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
        let name = b"SafeHs30";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());
        healthy.write_all(&name_req).await?;
        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut healthy))
                .await
                .expect("healthy 30-byte sibling reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        healthy.shutdown().await?;
        drop(healthy);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 2);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, _rejected, active) = telemetry.snapshot();
        assert!(received >= 2);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn empty_10_byte_handshake_rejects_without_disrupting_sibling() -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-empty-hs10-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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
        let name = b"SafeEmptyHs";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());
        healthy.write_all(&name_req).await?;
        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut healthy))
                .await
                .expect("healthy 30-byte sibling reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        healthy.shutdown().await?;
        drop(healthy);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 2);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, _rejected, active) = telemetry.snapshot();
        assert!(received >= 2);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn extended_30_byte_handshake_with_keep_connection_heartbeats_serves_request()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-hs30-ka-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"Hs30KaTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut client = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        client.write_all(&hs_30).await?;
        for _ in 0..2 {
            client.write_all(&keep_alive).await?;
        }
        client.write_all(&name_req).await?;

        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                .await
                .expect("30-byte handshake + heartbeat reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        client.shutdown().await?;
        drop(client);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 1);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 4, "expected >= 4 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn eight_client_concurrent_30_byte_handshake_burst_serves_all_cleanly()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-8hs30-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"BurstHs30";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut tasks = Vec::with_capacity(8);
        for _ in 0..8 {
            let req = name_req.clone();
            tasks.push(tokio::spawn(async move {
                let mut c = TcpStream::connect(addr).await?;
                let mut g = [0_u8; 22];
                c.read_exact(&mut g).await?;
                c.write_all(&hs_30).await?;
                c.write_all(&req).await?;
                let r =
                    tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c))
                        .await
                        .expect("8-client 30-byte burst reply timed out")?;
                assert_eq!(PacketReader::from_frame(&r)?.packet_type, 1302);
                c.shutdown().await?;
                Ok::<(), anyhow::Error>(())
            }));
        }
        for task in tasks {
            task.await??;
        }

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 8);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 16, "expected >= 16 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn alternating_16_and_30_byte_reconnect_cycles_preserve_clean_state() -> anyhow::Result<()>
    {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-alt-hs-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"AltHsTamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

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
            client.write_all(&name_req).await?;
            let reply =
                tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                    .await
                    .expect("alternating reconnect cycle reply timed out")?;
            assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
            client.shutdown().await?;
            drop(client);
        }

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 4);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 8, "expected >= 8 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn coalesced_16_byte_handshake_and_first_request_pipelining_succeeds()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-coalesced-hs16-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"PipeHs16";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut coalesced = Vec::with_capacity(16 + total_len);
        coalesced.extend_from_slice(&hs_16);
        coalesced.extend_from_slice(&name_req);

        let mut client = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        client.write_all(&coalesced).await?;

        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                .await
                .expect("coalesced 16-byte handshake+request reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        client.shutdown().await?;
        drop(client);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 1);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 2);
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn fragmented_2_byte_chunked_16_byte_handshake_reassembles_cleanly() -> anyhow::Result<()>
    {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-frag2-hs16-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"Frag2Hs16";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());
        client.write_all(&name_req).await?;

        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                .await
                .expect("fragmented 2-byte chunked 16-byte handshake reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        client.shutdown().await?;
        drop(client);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 1);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 2);
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn mixed_16_and_30_byte_dual_client_partial_disconnect_continuity_succeeds()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-mixed-pdisc-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"MixedPdisc";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut c1 = TcpStream::connect(addr).await?;
        let mut c2 = TcpStream::connect(addr).await?;
        let mut g1 = [0_u8; 22];
        let mut g2 = [0_u8; 22];
        c1.read_exact(&mut g1).await?;
        c2.read_exact(&mut g2).await?;
        assert_eq!(telemetry.snapshot().2, 2);

        c1.write_all(&hs_16).await?;
        c1.write_all(&name_req).await?;
        c2.write_all(&hs_30).await?;
        c2.write_all(&name_req).await?;

        let r1 = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c1))
            .await
            .expect("client1 reply timed out")?;
        let r2 = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c2))
            .await
            .expect("client2 first reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r1)?.packet_type, 1302);
        assert_eq!(PacketReader::from_frame(&r2)?.packet_type, 1302);

        c1.shutdown().await?;
        drop(c1);
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        while telemetry.snapshot().2 != 1 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for active == 1 after client1 disconnect"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        c2.write_all(&name_req).await?;
        let r2_next = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c2))
            .await
            .expect("client2 second reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r2_next)?.packet_type, 1302);
        c2.shutdown().await?;
        drop(c2);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 2);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 5, "expected >= 5 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn concurrent_heartbeat_interleaving_with_requests_preserves_continuity_and_metrics()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-hb-interleave-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"HbInterlv";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut c1 = TcpStream::connect(addr).await?;
        let mut c2 = TcpStream::connect(addr).await?;
        let mut g1 = [0_u8; 22];
        let mut g2 = [0_u8; 22];
        c1.read_exact(&mut g1).await?;
        c2.read_exact(&mut g2).await?;
        c1.write_all(&hs_16).await?;
        c2.write_all(&hs_16).await?;
        assert_eq!(telemetry.snapshot().2, 2);

        let mut coalesced = Vec::with_capacity(hb.len() + name_req.len());
        coalesced.extend_from_slice(&hb);
        coalesced.extend_from_slice(&name_req);

        c1.write_all(&name_req).await?;
        c2.write_all(&coalesced).await?;

        let r1_first =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c1))
                .await
                .expect("client1 first reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r1_first)?.packet_type, 1302);

        c1.write_all(&hb).await?;
        c1.write_all(&name_req).await?;

        let r1_second =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c1))
                .await
                .expect("client1 second reply timed out")?;
        let r2 = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c2))
            .await
            .expect("client2 coalesced hb+request reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r1_second)?.packet_type, 1302);
        assert_eq!(PacketReader::from_frame(&r2)?.packet_type, 1302);

        let (_received_mid, rejected_mid, active_mid) = telemetry.snapshot();
        assert_eq!(rejected_mid, 0);
        assert_eq!(active_mid, 2);

        c1.shutdown().await?;
        c2.shutdown().await?;
        drop(c1);
        drop(c2);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 2);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 7, "expected >= 7 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn sequential_rapid_session_churn_preserves_telemetry_and_clean_shutdown()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-churn8-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"Churn8Tamer";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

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
            client.write_all(&name_req).await?;
            let reply =
                tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                    .await
                    .expect("sequential churn reply timed out")?;
            assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
            client.shutdown().await?;
            drop(client);
        }

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 8);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert_eq!(received, 16);
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn rogue_frame_rejection_does_not_impair_subsequent_new_client_session()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-rogue-seq-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"RogueSeq";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut bad_frame = [0_u8; 10];
        bad_frame[..4].copy_from_slice(&10_u32.to_le_bytes());
        bad_frame[4..6].copy_from_slice(&1302_i16.to_le_bytes());
        bad_frame[6..10].copy_from_slice(&((10_u32 ^ 0x2B4D1A3C) ^ 0xFFFF_FFFF).to_le_bytes());

        let mut c1 = TcpStream::connect(addr).await?;
        let mut g1 = [0_u8; 22];
        c1.read_exact(&mut g1).await?;
        c1.write_all(&hs_16).await?;
        c1.write_all(&name_req).await?;
        let r1 = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c1))
            .await
            .expect("client1 reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r1)?.packet_type, 1302);

        c1.write_all(&bad_frame).await?;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        while telemetry.snapshot().1 < 1 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for rogue client1 rejection"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        c1.shutdown().await?;
        drop(c1);
        while telemetry.snapshot().2 != 0 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for rogue client1 close"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        let mut c2 = TcpStream::connect(addr).await?;
        let mut g2 = [0_u8; 22];
        c2.read_exact(&mut g2).await?;
        c2.write_all(&hs_16).await?;
        c2.write_all(&name_req).await?;
        let r2 = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c2))
            .await
            .expect("client2 reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r2)?.packet_type, 1302);
        c2.shutdown().await?;
        drop(c2);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 2);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 4, "expected >= 4 valid frames, got {received}");
        assert!(rejected >= 1, "expected >= 1 rejected frame, got {rejected}");
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn truncated_payload_eof_does_not_impair_authenticated_sibling_and_recovers()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-trunc-eof-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"TruncEof";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut partial_frame = [0_u8; 12];
        partial_frame[..4].copy_from_slice(&22_u32.to_le_bytes());
        partial_frame[4..6].copy_from_slice(&1302_i16.to_le_bytes());

        let mut c1 = TcpStream::connect(addr).await?;
        let mut g1 = [0_u8; 22];
        c1.read_exact(&mut g1).await?;
        c1.write_all(&hs_16).await?;
        c1.write_all(&name_req).await?;
        let r1_first =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c1))
                .await
                .expect("client1 first reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r1_first)?.packet_type, 1302);

        let mut c2 = TcpStream::connect(addr).await?;
        let mut g2 = [0_u8; 22];
        c2.read_exact(&mut g2).await?;
        c2.write_all(&hs_16).await?;
        c2.write_all(&partial_frame).await?;
        c2.shutdown().await?;
        drop(c2);

        c1.write_all(&name_req).await?;
        let r1_second =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c1))
                .await
                .expect("client1 second reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r1_second)?.packet_type, 1302);
        c1.shutdown().await?;
        drop(c1);

        let mut c3 = TcpStream::connect(addr).await?;
        let mut g3 = [0_u8; 22];
        c3.read_exact(&mut g3).await?;
        c3.write_all(&hs_16).await?;
        c3.write_all(&name_req).await?;
        let r3 = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c3))
            .await
            .expect("client3 reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r3)?.packet_type, 1302);
        c3.shutdown().await?;
        drop(c3);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 3);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (_received, _rejected, active) = telemetry.snapshot();
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn oversized_frame_rejection_does_not_impair_authenticated_sibling_and_recovers()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-oversized-sib-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"OverSib";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut oversized_hdr = [0_u8; 10];
        oversized_hdr[..4].copy_from_slice(&10_000_000_u32.to_le_bytes());
        oversized_hdr[4..6].copy_from_slice(&1302_i16.to_le_bytes());

        let mut c1 = TcpStream::connect(addr).await?;
        let mut g1 = [0_u8; 22];
        c1.read_exact(&mut g1).await?;
        c1.write_all(&hs_16).await?;
        c1.write_all(&name_req).await?;
        let r1_first =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c1))
                .await
                .expect("client1 first reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r1_first)?.packet_type, 1302);

        let mut c2 = TcpStream::connect(addr).await?;
        let mut g2 = [0_u8; 22];
        c2.read_exact(&mut g2).await?;
        c2.write_all(&hs_16).await?;
        c2.write_all(&oversized_hdr).await?;
        let _ = c2.shutdown().await;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        while telemetry.snapshot().2 != 1 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for oversized client2 close"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        drop(c2);

        c1.write_all(&name_req).await?;
        let r1_second =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c1))
                .await
                .expect("client1 second reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r1_second)?.packet_type, 1302);
        c1.shutdown().await?;
        drop(c1);

        let mut c3 = TcpStream::connect(addr).await?;
        let mut g3 = [0_u8; 22];
        c3.read_exact(&mut g3).await?;
        c3.write_all(&hs_16).await?;
        c3.write_all(&name_req).await?;
        let r3 = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c3))
            .await
            .expect("client3 reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r3)?.packet_type, 1302);
        c3.shutdown().await?;
        drop(c3);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 3);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, _rejected, active) = telemetry.snapshot();
        assert!(received >= 6, "expected >= 6 valid frames, got {received}");
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn underflow_frame_length_rejection_preserves_authenticated_sibling_and_recovers()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-underflow-sib-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"UnderSib";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut underflow_hdr = [0_u8; 6];
        underflow_hdr[..4].copy_from_slice(&6_u32.to_le_bytes());
        underflow_hdr[4..6].copy_from_slice(&1302_i16.to_le_bytes());

        let mut c1 = TcpStream::connect(addr).await?;
        let mut g1 = [0_u8; 22];
        c1.read_exact(&mut g1).await?;
        c1.write_all(&hs_16).await?;
        c1.write_all(&name_req).await?;
        let r1_first =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c1))
                .await
                .expect("client1 first reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r1_first)?.packet_type, 1302);

        let mut c2 = TcpStream::connect(addr).await?;
        let mut g2 = [0_u8; 22];
        c2.read_exact(&mut g2).await?;
        c2.write_all(&hs_16).await?;
        c2.write_all(&underflow_hdr).await?;
        let _ = c2.shutdown().await;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        while telemetry.snapshot().2 != 1 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for underflow client2 close"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        drop(c2);

        c1.write_all(&name_req).await?;
        let r1_second =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c1))
                .await
                .expect("client1 second reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r1_second)?.packet_type, 1302);
        c1.shutdown().await?;
        drop(c1);

        let mut c3 = TcpStream::connect(addr).await?;
        let mut g3 = [0_u8; 22];
        c3.read_exact(&mut g3).await?;
        c3.write_all(&hs_16).await?;
        c3.write_all(&name_req).await?;
        let r3 = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c3))
            .await
            .expect("client3 reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r3)?.packet_type, 1302);
        c3.shutdown().await?;
        drop(c3);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 3);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, _rejected, active) = telemetry.snapshot();
        assert!(received >= 6, "expected >= 6 valid frames, got {received}");
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn client_write_half_close_after_request_delivers_reply_and_cleans_up()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-halfclose-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"HalfClose";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut client = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        client.write_all(&hs_16).await?;
        client.write_all(&name_req).await?;
        client.shutdown().await?;

        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                .await
                .expect("half-close reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        drop(client);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 1);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 2);
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn triple_coalesced_requests_with_heartbeat_delivers_all_ordered_replies()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-triple-hb-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"TripleHb";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut burst = Vec::with_capacity(hb.len() + name_req.len() * 3);
        burst.extend_from_slice(&name_req);
        burst.extend_from_slice(&hb);
        burst.extend_from_slice(&name_req);
        burst.extend_from_slice(&name_req);

        let mut client = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        client.write_all(&hs_16).await?;
        client.write_all(&burst).await?;

        for idx in 0..3 {
            let reply =
                tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                    .await
                    .unwrap_or_else(|_| panic!("triple coalesced reply {idx} timed out"))?;
            assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        }
        client.shutdown().await?;
        drop(client);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 1);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 5, "expected >= 5 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn single_byte_streaming_handshake_and_request_reassembles_cleanly() -> anyhow::Result<()>
    {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-1byte-stream-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"OneByte";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut client = TcpStream::connect(addr).await?;
        client.set_nodelay(true)?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;

        for byte in hs_16.iter().chain(name_req.iter()) {
            client.write_all(&[*byte]).await?;
            client.flush().await?;
            tokio::task::yield_now().await;
        }

        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                .await
                .expect("single-byte streaming reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        client.shutdown().await?;
        drop(client);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 1);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 2);
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn single_byte_streaming_extended_30b_handshake_and_heartbeat_succeeds()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-1byte-hs30-hb-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"OneByte30";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut client = TcpStream::connect(addr).await?;
        client.set_nodelay(true)?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;

        for byte in hs_30.iter().chain(hb.iter()).chain(name_req.iter()) {
            client.write_all(&[*byte]).await?;
            client.flush().await?;
            tokio::task::yield_now().await;
        }

        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                .await
                .expect("single-byte 30B handshake+hb reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        client.shutdown().await?;
        drop(client);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 1);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 3, "expected >= 3 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn unhandled_opcode_frame_preserves_authenticated_sibling_and_recovers()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-unhandled-op-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"UnhandOp";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut unknown_op = [0_u8; 10];
        unknown_op[..4].copy_from_slice(&10_u32.to_le_bytes());
        unknown_op[4..6].copy_from_slice(&32767_i16.to_le_bytes());
        unknown_op[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

        let mut c1 = TcpStream::connect(addr).await?;
        let mut g1 = [0_u8; 22];
        c1.read_exact(&mut g1).await?;
        c1.write_all(&hs_16).await?;
        c1.write_all(&name_req).await?;
        let r1_first =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c1))
                .await
                .expect("client1 first reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r1_first)?.packet_type, 1302);

        let mut c2 = TcpStream::connect(addr).await?;
        let mut g2 = [0_u8; 22];
        c2.read_exact(&mut g2).await?;
        c2.write_all(&hs_16).await?;
        c2.write_all(&unknown_op).await?;
        c2.shutdown().await?;
        drop(c2);

        c1.write_all(&name_req).await?;
        let r1_second =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c1))
                .await
                .expect("client1 second reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r1_second)?.packet_type, 1302);
        c1.shutdown().await?;
        drop(c1);

        let mut c3 = TcpStream::connect(addr).await?;
        let mut g3 = [0_u8; 22];
        c3.read_exact(&mut g3).await?;
        c3.write_all(&hs_16).await?;
        c3.write_all(&name_req).await?;
        let r3 = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c3))
            .await
            .expect("client3 reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r3)?.packet_type, 1302);
        c3.shutdown().await?;
        drop(c3);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 3);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (_received, _rejected, active) = telemetry.snapshot();
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn truncated_domain_payload_does_not_panic_and_preserves_sibling_continuity()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-trunc-dom-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"TruncDom";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut empty_domain_req = [0_u8; 10];
        empty_domain_req[..4].copy_from_slice(&10_u32.to_le_bytes());
        empty_domain_req[4..6].copy_from_slice(&1302_i16.to_le_bytes());
        empty_domain_req[6..10].copy_from_slice(&(10_u32 ^ 0x2B4D1A3C).to_le_bytes());

        let mut c1 = TcpStream::connect(addr).await?;
        let mut g1 = [0_u8; 22];
        c1.read_exact(&mut g1).await?;
        c1.write_all(&hs_16).await?;
        c1.write_all(&name_req).await?;
        let r1_first =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c1))
                .await
                .expect("client1 first reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r1_first)?.packet_type, 1302);

        let mut c2 = TcpStream::connect(addr).await?;
        let mut g2 = [0_u8; 22];
        c2.read_exact(&mut g2).await?;
        c2.write_all(&hs_16).await?;
        c2.write_all(&empty_domain_req).await?;
        c2.shutdown().await?;
        drop(c2);

        c1.write_all(&name_req).await?;
        let r1_second =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c1))
                .await
                .expect("client1 second reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r1_second)?.packet_type, 1302);
        c1.shutdown().await?;
        drop(c1);

        let mut c3 = TcpStream::connect(addr).await?;
        let mut g3 = [0_u8; 22];
        c3.read_exact(&mut g3).await?;
        c3.write_all(&hs_16).await?;
        c3.write_all(&name_req).await?;
        let r3 = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut c3))
            .await
            .expect("client3 reply timed out")?;
        assert_eq!(PacketReader::from_frame(&r3)?.packet_type, 1302);
        c3.shutdown().await?;
        drop(c3);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 3);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (_received, _rejected, active) = telemetry.snapshot();
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn burst_of_five_consecutive_heartbeats_preserves_session_for_domain_request()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-5hb-burst-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"FiveHb";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut client = TcpStream::connect(addr).await?;
        let mut greeting = [0_u8; 22];
        client.read_exact(&mut greeting).await?;
        client.write_all(&hs_16).await?;
        client.write_all(&three_hb).await?;
        client.write_all(&hb).await?;
        client.write_all(&hb).await?;
        client.write_all(&name_req).await?;

        let reply =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut client))
                .await
                .expect("post-5-heartbeat reply timed out")?;
        assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        client.shutdown().await?;
        drop(client);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 1);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 7, "expected >= 7 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn four_concurrent_clients_staggered_heartbeats_and_disconnects_succeeds()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-4client-stagger-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"Stagger4";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut clients = Vec::with_capacity(4);
        for _ in 0..4 {
            let mut c = TcpStream::connect(addr).await?;
            let mut g = [0_u8; 22];
            c.read_exact(&mut g).await?;
            clients.push(c);
        }
        assert_eq!(telemetry.snapshot().2, 4);

        for (idx, c) in clients.iter_mut().enumerate() {
            let hs = if idx < 2 {
                hs_16.as_slice()
            } else {
                hs_30.as_slice()
            };
            c.write_all(hs).await?;
            c.write_all(&name_req).await?;
        }
        for (idx, c) in clients.iter_mut().enumerate() {
            let reply = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(c))
                .await
                .unwrap_or_else(|_| panic!("client {idx} first reply timed out"))?;
            assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
        }

        let mut survivors = clients.split_off(2);
        for mut c in clients {
            c.shutdown().await?;
            drop(c);
        }
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        while telemetry.snapshot().2 != 2 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for active == 2"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        for c in survivors.iter_mut() {
            c.write_all(&hb).await?;
            c.write_all(&name_req).await?;
        }
        for (idx, c) in survivors.iter_mut().enumerate() {
            let reply = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(c))
                .await
                .unwrap_or_else(|_| panic!("survivor {idx} second reply timed out"))?;
            assert_eq!(PacketReader::from_frame(&reply)?.packet_type, 1302);
            c.shutdown().await?;
        }
        drop(survivors);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 4);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (received, rejected, active) = telemetry.snapshot();
        assert!(received >= 12, "expected >= 12 valid frames, got {received}");
        assert_eq!(rejected, 0);
        assert_eq!(active, 0);
        Ok(())
    }

    #[tokio::test]
    async fn mixed_valid_and_malformed_concurrent_burst_preserves_healthy_clients()
    -> anyhow::Result<()> {
        let test_dir = std::env::temp_dir().join(format!(
            "odmo-character-mixed-malformed-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let repo = std::sync::Arc::new(odmo_persistence::JsonRepository::open_or_create(
            test_dir.join("db.json"),
        )?);
        let app = CharacterApplication::new(
            CharacterServiceConfig {
                game_server: GameServerTarget {
                    address: "127.0.0.1".to_string(),
                    port: 7607,
                },
                portal_state_dir: test_dir.join("portal"),
            },
            repo.clone(),
            repo,
        );
        let session_factory = CharacterSessionFactory::new();
        let telemetry = std::sync::Arc::new(ServiceTelemetry::default());
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_handles: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let loop_app = app.clone();
        let loop_telemetry = telemetry.clone();
        let loop_handles = server_handles.clone();
        let accept_task = tokio::spawn(async move {
            run_accept_loop(
                listener,
                async {
                    let _ = shutdown_rx.await;
                },
                move |socket, _addr| {
                    let app = loop_app.clone();
                    let telemetry = loop_telemetry.clone();
                    let mut session = session_factory.create();
                    session.account_id = Some(1);
                    let handle = tokio::spawn(async move {
                        let _ = serve_client(socket, &app, &mut session, &telemetry).await;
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

        let name = b"MixMalf";
        let total_len = 10 + 2 + name.len();
        let mut name_req = Vec::with_capacity(total_len);
        name_req.extend_from_slice(&(total_len as u32).to_le_bytes());
        name_req.extend_from_slice(&1302_i16.to_le_bytes());
        name_req.extend_from_slice(&(name.len() as u16).to_le_bytes());
        name_req.extend_from_slice(name);
        name_req.extend_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());

        let mut bad_csum = [0_u8; 10];
        bad_csum[..4].copy_from_slice(&10_u32.to_le_bytes());
        bad_csum[4..6].copy_from_slice(&1302_i16.to_le_bytes());
        bad_csum[6..10].copy_from_slice(&((10_u32 ^ 0x2B4D1A3C) ^ 0xFFFF_FFFF).to_le_bytes());

        let mut oversized_hdr = [0_u8; 10];
        oversized_hdr[..4].copy_from_slice(&10_000_000_u32.to_le_bytes());
        oversized_hdr[4..6].copy_from_slice(&1302_i16.to_le_bytes());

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
        h1.write_all(&name_req).await?;
        h2.write_all(&hs_16).await?;
        h2.write_all(&name_req).await?;
        r1.write_all(&hs_16).await?;
        r1.write_all(&bad_csum).await?;
        let _ = r1.shutdown().await;
        r2.write_all(&hs_16).await?;
        r2.write_all(&oversized_hdr).await?;
        let _ = r2.shutdown().await;

        let rep_h1 = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut h1))
            .await
            .expect("healthy1 first reply timed out")?;
        let rep_h2 = tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut h2))
            .await
            .expect("healthy2 first reply timed out")?;
        assert_eq!(PacketReader::from_frame(&rep_h1)?.packet_type, 1302);
        assert_eq!(PacketReader::from_frame(&rep_h2)?.packet_type, 1302);

        drop(r1);
        drop(r2);

        h1.write_all(&name_req).await?;
        h2.write_all(&name_req).await?;
        let rep_h1_next =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut h1))
                .await
                .expect("healthy1 second reply timed out")?;
        let rep_h2_next =
            tokio::time::timeout(std::time::Duration::from_secs(5), read_frame(&mut h2))
                .await
                .expect("healthy2 second reply timed out")?;
        assert_eq!(PacketReader::from_frame(&rep_h1_next)?.packet_type, 1302);
        assert_eq!(PacketReader::from_frame(&rep_h2_next)?.packet_type, 1302);

        h1.shutdown().await?;
        h2.shutdown().await?;
        drop(h1);
        drop(h2);

        let _ = shutdown_tx.send(());
        tokio::time::timeout(std::time::Duration::from_secs(5), accept_task)
            .await
            .expect("accept loop shutdown timed out")??;
        let handles = std::mem::take(&mut *server_handles.lock().expect("handles lock"));
        assert_eq!(handles.len(), 4);
        for handle in handles {
            tokio::time::timeout(std::time::Duration::from_secs(5), handle)
                .await
                .expect("server session task timed out")?;
        }

        let (_received, _rejected, active) = telemetry.snapshot();
        assert_eq!(active, 0);
        Ok(())
    }
}
