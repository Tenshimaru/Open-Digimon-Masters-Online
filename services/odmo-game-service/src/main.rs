use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Context;
use dashmap::DashMap;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
use tracing::{debug, error, info, warn};
use tracing_subscriber::EnvFilter;

use odmo_application::game::{GameApplication, GameFlowError, GameSessionFactory};
use odmo_persistence::{RetentionConfig, ServiceRole};
use odmo_protocol::{GameRequest, PacketReader};

#[cfg(test)]
mod tests;

#[derive(Default)]
struct ServiceTelemetry {
    frames_received: AtomicU64,
    frames_rejected: AtomicU64,
    world_ticks_executed: AtomicU64,
    active_connections: AtomicU64,
}

impl ServiceTelemetry {
    fn track_connection(self: &Arc<Self>) -> ActiveConnectionGuard {
        self.active_connections.fetch_add(1, Ordering::Relaxed);
        ActiveConnectionGuard {
            telemetry: Arc::clone(self),
        }
    }

    fn record_frame_received(&self) {
        self.frames_received.fetch_add(1, Ordering::Relaxed);
    }

    fn record_frame_rejected(&self) {
        self.frames_rejected.fetch_add(1, Ordering::Relaxed);
    }

    fn snapshot(&self) -> (u64, u64, u64, u64) {
        (
            self.frames_received.load(Ordering::Relaxed),
            self.frames_rejected.load(Ordering::Relaxed),
            self.world_ticks_executed.load(Ordering::Relaxed),
            self.active_connections.load(Ordering::Relaxed),
        )
    }
}

struct ActiveConnectionGuard {
    telemetry: Arc<ServiceTelemetry>,
}

impl Drop for ActiveConnectionGuard {
    fn drop(&mut self) {
        self.telemetry
            .active_connections
            .fetch_sub(1, Ordering::Relaxed);
    }
}

#[derive(Clone)]
struct SessionBroadcast {
    senders: Arc<DashMap<u64, mpsc::Sender<Vec<u8>>>>,
    locations: Arc<DashMap<u64, (i16, u8)>>,
    telemetry: Arc<ServiceTelemetry>,
}

impl SessionBroadcast {
    fn new() -> Self {
        Self {
            senders: Arc::new(DashMap::new()),
            locations: Arc::new(DashMap::new()),
            telemetry: Arc::new(ServiceTelemetry::default()),
        }
    }

    fn register(&self, character_id: u64) -> mpsc::Receiver<Vec<u8>> {
        let (tx, rx) = mpsc::channel(256);
        self.senders.insert(character_id, tx);
        rx
    }

    fn unregister(&self, character_id: u64) {
        self.senders.remove(&character_id);
        self.locations.remove(&character_id);
    }

    fn active_map_channels(&self) -> Vec<(i16, u8)> {
        let mut seen = std::collections::HashSet::new();
        for entry in self.locations.iter() {
            seen.insert(*entry.value());
        }
        seen.into_iter().collect()
    }
}

fn apply_runtime_catalogs(
    mut app: GameApplication,
    catalog_dir: Option<&std::path::Path>,
    map_list_path: Option<&std::path::Path>,
    portal_catalog_path: Option<&std::path::Path>,
    quest_catalog_path: Option<&std::path::Path>,
) -> anyhow::Result<GameApplication> {
    if let Some(dir) = catalog_dir
        && dir.exists()
    {
        let dir_map_list = dir.join("map_list.json");
        if map_list_path.is_none() && dir_map_list.exists() {
            app = app.with_map_list_json_file(&dir_map_list)?;
            info!(path = %dir_map_list.display(), "loaded runtime MapList catalog");
        }
        let dir_portals = dir.join("portals.json");
        if portal_catalog_path.is_none() && dir_portals.exists() {
            app = app.with_portal_catalog_json_file(&dir_portals)?;
            info!(path = %dir_portals.display(), "loaded runtime portal catalog");
        }
        let dir_quests = dir.join("quests.json");
        if quest_catalog_path.is_none() && dir_quests.exists() {
            app = app.with_quest_catalog_json_file(&dir_quests)?;
            info!(path = %dir_quests.display(), "loaded runtime quest catalog");
        }
        let dir_table_catalog = dir.join("pack03_ground_truth.json");
        if dir_table_catalog.exists() {
            app = app.with_table_catalog_json_file(&dir_table_catalog)?;
            info!(path = %dir_table_catalog.display(), "loaded runtime table catalog");
        }
    }
    if let Some(path) = map_list_path {
        app = app.with_map_list_json_file(path)?;
        info!(path = %path.display(), "loaded runtime MapList catalog");
    }
    if let Some(path) = portal_catalog_path {
        app = app.with_portal_catalog_json_file(path)?;
        info!(path = %path.display(), "loaded runtime portal catalog");
    }
    if let Some(path) = quest_catalog_path {
        app = app.with_quest_catalog_json_file(path)?;
        info!(path = %path.display(), "loaded runtime quest catalog");
    }
    Ok(app)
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

fn spawn_world_tick_task(
    app: GameApplication,
    broadcast: Arc<SessionBroadcast>,
    interval: Duration,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // Skip the immediate startup tick so boot stays quiet.
        ticker.tick().await;
        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
                _ = ticker.tick() => {
                    broadcast.telemetry.world_ticks_executed.fetch_add(1, Ordering::Relaxed);
                    let map_channels = broadcast.active_map_channels();
                    if map_channels.is_empty() {
                        continue;
                    }
                    let now_unix_u64 = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|duration| duration.as_secs())
                        .unwrap_or(0);
                    let now_unix_i64 = i64::try_from(now_unix_u64).unwrap_or(i64::MAX);
                    for (map_id, channel) in map_channels {
                        if let Err(error) = app.tick_world_mobs(map_id, channel, now_unix_i64).await {
                            warn!(map_id, channel, "world mob tick failed: {error}");
                        }
                        if let Err(error) = app.tick_world_drops(map_id, channel, now_unix_u64).await {
                            warn!(map_id, channel, "world drop tick failed: {error}");
                        }
                    }
                }
            }
        }
    })
}

impl odmo_application::BroadcastSink for SessionBroadcast {
    fn send_to(&self, character_id: u64, packet: &[u8]) -> anyhow::Result<()> {
        if let Some(tx) = self.senders.get(&character_id) {
            let _ = tx.try_send(packet.to_vec());
        }
        Ok(())
    }

    fn is_online(&self, character_id: u64) -> bool {
        self.senders.contains_key(&character_id)
    }

    fn send_to_visible(
        &self,
        map_id: i16,
        channel: u8,
        exclude_character_id: u64,
        packet: &[u8],
    ) -> anyhow::Result<()> {
        for entry in self.locations.iter() {
            let cid = *entry.key();
            let (loc_map, loc_chan) = *entry.value();
            if cid != exclude_character_id
                && loc_map == map_id
                && loc_chan == channel
                && let Some(tx) = self.senders.get(&cid)
            {
                let _ = tx.try_send(packet.to_vec());
            }
        }
        Ok(())
    }

    fn send_to_all_except(
        &self,
        exclude_character_id: u64,
        packet: &[u8],
    ) -> anyhow::Result<()> {
        for entry in self.senders.iter() {
            let cid = *entry.key();
            if cid != exclude_character_id {
                let _ = entry.value().try_send(packet.to_vec());
            }
        }
        Ok(())
    }

    fn update_location(&self, character_id: u64, map_id: i16, channel: u8) {
        self.locations.insert(character_id, (map_id, channel));
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let env_filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,sqlx::query=warn,sqlx::postgres::notice=warn"));
    tracing_subscriber::fmt()
        .with_env_filter(env_filter)
        .with_target(false)
        .compact()
        .init();

    let bind = std::env::var("ODMO_GAME_BIND").unwrap_or_else(|_| "127.0.0.1:7607".to_string());
    let portal_state_dir = std::env::var("ODMO_PORTAL_STATE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("odmo-portal"));
    let game_server_address =
        std::env::var("ODMO_GAME_ADDRESS").unwrap_or_else(|_| "127.0.0.1".to_string());
    let game_server_port: i32 = std::env::var("ODMO_GAME_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(7607);

    let broadcast = Arc::new(SessionBroadcast::new());

    let backend = Arc::new(odmo_persistence::initialize_backend_for(ServiceRole::Game).await?);
    let app =
        GameApplication::try_from_persistence(backend.game_persistence(portal_state_dir)?).await?
            .with_broadcast(broadcast.clone())
            .with_game_server(game_server_address, game_server_port);
    let catalog_dir = std::env::var("ODMO_CATALOG_DIR")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(std::path::PathBuf::from);
    let map_list_path = std::env::var("ODMO_MAP_LIST_JSON")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(std::path::PathBuf::from);
    let portal_catalog_path = std::env::var("ODMO_PORTAL_CATALOG_JSON")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(std::path::PathBuf::from);
    let quest_catalog_path = std::env::var("ODMO_QUEST_CATALOG_JSON")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(std::path::PathBuf::from);
    let mut app = apply_runtime_catalogs(
        app,
        catalog_dir.as_deref(),
        map_list_path.as_deref(),
        portal_catalog_path.as_deref(),
        quest_catalog_path.as_deref(),
    )?;
    if let Some(table_path) = std::env::var("ODMO_TABLE_CATALOG_JSON")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(std::path::PathBuf::from)
    {
        app = app.with_table_catalog_json_file(&table_path)?;
        info!(path = %table_path.display(), "loaded runtime table catalog");
    } else if catalog_dir.is_none() {
        let workspace_default = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/catalogs/pack03_ground_truth.json");
        let cwd_default = std::path::PathBuf::from("data/catalogs/pack03_ground_truth.json");
        let candidate = if cwd_default.is_file() {
            Some(cwd_default)
        } else if workspace_default.is_file() {
            Some(workspace_default)
        } else {
            None
        };
        if let Some(path) = candidate {
            app = app.with_table_catalog_json_file(&path)?;
            info!(path = %path.display(), "loaded default runtime table catalog");
        }
    }

    let maintenance_task = backend.pg_repository().map(|pg| {
        let interval_secs = std::env::var("ODMO_PG_RETENTION_INTERVAL_SECS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(60);
        tokio::spawn(async move {
            if interval_secs == 0 {
                info!("PostgreSQL retention sweeper disabled (ODMO_PG_RETENTION_INTERVAL_SECS=0)");
                return;
            }
            let retention = RetentionConfig::default();
            let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            // Skip immediate tick so startup stays quiet; first sweep runs after one interval.
            ticker.tick().await;
            loop {
                ticker.tick().await;
                let pool = pg.pool();
                let size = pool.size();
                let idle = u32::try_from(pool.num_idle()).unwrap_or(u32::MAX);
                let active = size.saturating_sub(idle);
                let max_connections = pool.options().get_max_connections();
                let telemetry = pg.telemetry_snapshot();
                if max_connections > 0 && active.saturating_mul(100) >= max_connections.saturating_mul(80) {
                    warn!(
                        active,
                        idle,
                        size,
                        max_connections,
                        hydrate_calls = telemetry.hydrate_calls,
                        hydrate_avg_us = telemetry.hydrate_avg_us,
                        asset_cache_hits = telemetry.asset_cache_hits,
                        asset_cache_misses = telemetry.asset_cache_misses,
                        "PostgreSQL connection pool utilization >= 80%"
                    );
                } else {
                    debug!(
                        active,
                        idle,
                        size,
                        max_connections,
                        hydrate_calls = telemetry.hydrate_calls,
                        hydrate_avg_us = telemetry.hydrate_avg_us,
                        asset_cache_hits = telemetry.asset_cache_hits,
                        asset_cache_misses = telemetry.asset_cache_misses,
                        "PostgreSQL pool & hot-path telemetry"
                    );
                }

                let now_unix = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|duration| duration.as_secs())
                    .unwrap_or(0);
                match pg.run_retention_sweep(&retention, now_unix).await {
                    Ok(report) => {
                        if report.total_pruned() > 0 {
                            info!(?report, "PostgreSQL retention sweep pruned expired rows");
                        } else {
                            debug!("PostgreSQL retention sweep completed with 0 rows pruned");
                        }
                    }
                    Err(error) => {
                        warn!("PostgreSQL retention sweep failed: {error:#}");
                    }
                }
            }
        })
    });

    let world_tick_interval_secs = std::env::var("ODMO_WORLD_TICK_INTERVAL_SECS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(5);
    let (world_tick_shutdown_tx, world_tick_shutdown_rx) = tokio::sync::watch::channel(false);
    let world_tick_task = if world_tick_interval_secs > 0 {
        Some(spawn_world_tick_task(
            app.clone(),
            broadcast.clone(),
            Duration::from_secs(world_tick_interval_secs),
            world_tick_shutdown_rx,
        ))
    } else {
        info!("world tick scheduler disabled (ODMO_WORLD_TICK_INTERVAL_SECS=0)");
        None
    };

    let session_factory = GameSessionFactory::new();
    let listener = TcpListener::bind(&bind)
        .await
        .with_context(|| format!("failed to bind game service on {bind}"))?;

    info!("game service listening on {bind}");

    run_accept_loop(
        listener,
        async {
            if let Err(error) = tokio::signal::ctrl_c().await {
                warn!("failed waiting for shutdown signal: {error}");
            }
            info!("shutdown signal received; stopping game service");
        },
        |socket, address| {
            info!("accepted game connection from {address}");
            let app = app.clone();
            let broadcast = broadcast.clone();
            let mut session = session_factory.create();
            tokio::spawn(async move {
                if let Err(error) = serve_client(socket, &app, &mut session, &broadcast).await {
                    error!("game session ended with error: {error:#}");
                }
            });
        },
    )
    .await?;

    let _ = world_tick_shutdown_tx.send(true);
    if let Some(handle) = world_tick_task {
        let _ = tokio::time::timeout(Duration::from_secs(5), handle).await;
    }
    if let Some(handle) = maintenance_task {
        handle.abort();
    }
    let drained_sessions = broadcast.senders.len();
    let (frames_received, frames_rejected, world_ticks_executed, active_connections) =
        broadcast.telemetry.snapshot();
    info!(
        drained_sessions,
        frames_received,
        frames_rejected,
        world_ticks_executed,
        active_connections,
        "game service telemetry summary on shutdown"
    );
    broadcast.senders.clear();
    broadcast.locations.clear();
    if let Some(pg) = backend.pg_repository() {
        let telemetry = pg.telemetry_snapshot();
        info!(
            drained_sessions,
            hydrate_calls = telemetry.hydrate_calls,
            hydrate_avg_us = telemetry.hydrate_avg_us,
            asset_cache_hits = telemetry.asset_cache_hits,
            asset_cache_misses = telemetry.asset_cache_misses,
            "game service shutdown drain complete"
        );
        pg.pool().close().await;
    }
    Ok(())
}

async fn serve_client(
    socket: TcpStream,
    app: &GameApplication,
    session: &mut odmo_application::game::GameSession,
    broadcast: &SessionBroadcast,
) -> anyhow::Result<()> {
    let _conn_guard = broadcast.telemetry.track_connection();
    let result = run_client(socket, app, session, broadcast).await;
    if let Some(character_id) = session.character_id {
        broadcast.unregister(character_id);
    }
    match app.handle_disconnect(session).await {
        Ok(()) => result,
        Err(error) => {
            warn!("failed to handle game disconnect cleanup: {error}");
            match result {
                Ok(()) => Err(error.into()),
                Err(original) => {
                    Err(original.context(format!("disconnect cleanup also failed: {error}")))
                }
            }
        }
    }
}

async fn run_client(
    mut socket: TcpStream,
    app: &GameApplication,
    session: &mut odmo_application::game::GameSession,
    broadcast: &SessionBroadcast,
) -> anyhow::Result<()> {
    let mut initial_handshake = vec![0u8; 22];
    initial_handshake[0..4].copy_from_slice(&22u32.to_le_bytes());
    initial_handshake[4..6].copy_from_slice(&(-1i16).to_le_bytes());
    initial_handshake[6..8].copy_from_slice(&session.handshake_seed.to_le_bytes());
    let checksum: u32 = 22u32 ^ 0x2B4D1A3Cu32;
    initial_handshake[18..22].copy_from_slice(&checksum.to_le_bytes());

    info!(
        "sending initial game handshake (22 bytes, seed={}): {:02X?}",
        session.handshake_seed,
        &initial_handshake[..]
    );
    socket.write_all(&initial_handshake).await?;
    socket.flush().await?;
    info!("game handshake sent, waiting for client response...");

    let mut session_error: Option<anyhow::Error> = None;
    let mut broadcast_rx: Option<mpsc::Receiver<Vec<u8>>> = None;
    let mut reader = FrameReader::default();

    loop {
        let frame = if let Some(rx) = broadcast_rx.as_mut() {
            tokio::select! {
                result = reader.read_frame(&mut socket) => {
                    match result {
                        Ok(frame) => Some(frame),
                        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => None,
                        Err(error) => {
                            session_error = Some(error.into());
                            None
                        }
                    }
                }
                Some(broadcast_data) = rx.recv() => {
                    let modern_data = ensure_modern_frame(&broadcast_data);
                    if let Err(e) = socket.write_all(&modern_data).await {
                        session_error = Some(e.into());
                        None
                    } else {
                        continue;
                    }
                }
            }
        } else {
            match reader.read_frame(&mut socket).await {
                Ok(frame) => Some(frame),
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => None,
                Err(error) => {
                    session_error = Some(error.into());
                    None
                }
            }
        };

        let frame = match frame {
            Some(f) => f,
            None => break,
        };

        let raw = match PacketReader::from_frame(&frame) {
            Ok(packet) => {
                broadcast.telemetry.record_frame_received();
                packet
            }
            Err(error) => {
                broadcast.telemetry.record_frame_rejected();
                warn!("dropping invalid game packet: {error}");
                continue;
            }
        };
        let raw_packet_type = raw.packet_type;
        let raw_payload_len = raw.payload.len();
        info!("incoming game request opcode={raw_packet_type} payload_bytes={raw_payload_len}");

        let request = match GameRequest::try_from(raw) {
            Ok(request) => request,
            Err(error) => {
                warn!("unsupported game request: {error}");
                continue;
            }
        };

        let is_encyclopedia_load = matches!(request, GameRequest::EncyclopediaLoad);
        if is_encyclopedia_load {
            if raw_packet_type == odmo_protocol::opcode::game::SEAL_REMOVE_LEADER
                && raw_payload_len == 0
            {
                info!("Routing no-payload packet 3233 as Encyclopedia load request.");
            } else {
                info!(
                    "Routing encyclopedia load request packet={} payload_bytes={}",
                    raw_packet_type, raw_payload_len
                );
            }
        }

        match app.handle_request(session, request).await {
            Ok(responses) => {
                if let (None, Some(character_id)) = (&broadcast_rx, session.character_id) {
                    let rx = broadcast.register(character_id);
                    broadcast_rx = Some(rx);
                    info!("registered broadcast for character {character_id}");
                }

                for response in responses {
                    let modern = ensure_modern_frame(&response);
                    if let Ok(raw_response) = PacketReader::from_frame(&response) {
                        info!(
                            "Game response sent packet={} payload_bytes={} wire_len={}",
                            raw_response.packet_type,
                            raw_response.payload.len(),
                            modern.len()
                        );
                    }
                    socket.write_all(&modern).await?;
                }
            }
            Err(error) => {
                warn!("game request rejected: {error}");
                if matches!(
                    error,
                    GameFlowError::Unauthenticated | GameFlowError::MissingSessionTicket(_)
                ) {
                    break;
                }
            }
        }
    }

    if let Some(error) = session_error {
        Err(error)
    } else {
        Ok(())
    }
}

fn ensure_modern_frame(frame: &[u8]) -> Vec<u8> {
    if frame.len() >= 10 {
        let u32_len = u32::from_le_bytes(frame[0..4].try_into().unwrap()) as usize;
        if u32_len == frame.len() {
            let checksum = u32::from_le_bytes(frame[frame.len() - 4..].try_into().unwrap());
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

#[derive(Default)]
struct FrameReader {
    buffer: Vec<u8>,
    received: usize,
    length: Option<usize>,
}

impl FrameReader {
    async fn read_frame(&mut self, socket: &mut TcpStream) -> std::io::Result<Vec<u8>> {
        loop {
            let target = self.length.unwrap_or(4);
            if self.received == target {
                if self.length.is_some() {
                    self.received = 0;
                    self.length = None;
                    return Ok(std::mem::take(&mut self.buffer));
                }
                let header: [u8; 4] = self.buffer[..4].try_into().unwrap();
                let length = if header[2] == 0 && header[3] == 0 && u32::from_le_bytes(header) >= 10
                {
                    u32::from_le_bytes(header) as usize
                } else {
                    u16::from_le_bytes([header[0], header[1]]) as usize
                };
                if length < 6 {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "frame length cannot contain its header and checksum",
                    ));
                }
                self.length = Some(length);
                continue;
            }
            self.buffer.resize(target, 0);
            // Preserve consumed bytes when a broadcast cancels the pending socket read.
            let count = socket.read(&mut self.buffer[self.received..target]).await?;
            if count == 0 {
                let kind = if self.received == 0 {
                    std::io::ErrorKind::UnexpectedEof
                } else {
                    std::io::ErrorKind::InvalidData
                };
                return Err(std::io::Error::new(
                    kind,
                    "connection ended while reading a frame",
                ));
            }
            self.received += count;
        }
    }
}
