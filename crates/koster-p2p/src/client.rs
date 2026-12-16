use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use iroh::endpoint::{Builder, Connection, presets};
use iroh::Endpoint;
use koster_core::LaunchCancelToken;
use tokio::net::TcpListener;
use tokio::sync::RwLock;
use tokio::task::JoinHandle;
use tracing::{debug, info};

use crate::error::{P2pError, Result};
use crate::host::{ActiveStreamGuard, relay_tcp_and_quic_counted, wait_cancelled};
use crate::lan::spawn_lan_broadcaster;
use crate::protocol::{
    ClientStatusSnapshot, ControlRequest, ControlResponse, KOSTER_CONTROL_ALPN,
    KOSTER_TUNNEL_ALPN, RoomManifest, decode_room_key, read_control_frame, write_control_frame,
};

const PING_INTERVAL: Duration = Duration::from_secs(5);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const RPC_TIMEOUT: Duration = Duration::from_secs(10);

struct ClientShared {
    local_bind_addr: String,
    local_port: u16,
    connected: AtomicBool,
    rtt_ms: AtomicU64,
    has_rtt: AtomicBool,
    manifest: RwLock<RoomManifest>,
    active_streams: Arc<AtomicU32>,
    total_bytes_tx: Arc<AtomicU64>,
    total_bytes_rx: Arc<AtomicU64>,
}

/// Active friend client tunnel connected to a host room and listening on `127.0.0.1:<local_port>`.
pub struct ClientSession {
    endpoint: Endpoint,
    control_conn: Connection,
    player_name: String,
    launcher_version: String,
    shared: Arc<ClientShared>,
    cancel: LaunchCancelToken,
    listener_task: JoinHandle<()>,
    ping_task: JoinHandle<()>,
    broadcaster_task: Option<JoinHandle<()>>,
}

impl ClientSession {
    /// Connects to a friend's room by `KOSTER-...` room key using default iroh N0 relay/NAT traversal.
    pub async fn connect(
        room_key: &str,
        player_name: String,
        launcher_version: String,
    ) -> Result<Self> {
        let builder = Endpoint::builder(presets::N0);
        Self::connect_with_builder(room_key, player_name, launcher_version, builder, true).await
    }

    /// Connects using a custom `iroh::endpoint::Builder` (used for deterministic offline unit tests).
    pub async fn connect_with_builder(
        room_key: &str,
        player_name: String,
        launcher_version: String,
        builder: Builder,
        enable_lan_broadcast: bool,
    ) -> Result<Self> {
        let addr = decode_room_key(room_key)?;

        let endpoint = builder
            .bind()
            .await
            .map_err(|err| P2pError::EndpointInit(err.to_string()))?;

        let control_conn = match tokio::time::timeout(
            CONNECT_TIMEOUT,
            endpoint.connect(addr.clone(), KOSTER_CONTROL_ALPN),
        )
        .await
        {
            Ok(Ok(conn)) => conn,
            Ok(Err(err)) => {
                endpoint.close().await;
                return Err(P2pError::ConnectFailed(err.to_string()));
            }
            Err(_) => {
                endpoint.close().await;
                return Err(P2pError::ConnectFailed(
                    "истекло время подключения к комнате хоста (20 с)".to_string(),
                ));
            }
        };

        let t0 = Instant::now();
        let manifest = match request_room_manifest(
            &control_conn,
            player_name.clone(),
            launcher_version.clone(),
        )
        .await
        {
            Ok(m) => m,
            Err(err) => {
                endpoint.close().await;
                return Err(err);
            }
        };
        let initial_rtt_ms = t0.elapsed().as_millis() as u64;

        let tunnel_conn = match tokio::time::timeout(
            CONNECT_TIMEOUT,
            endpoint.connect(addr, KOSTER_TUNNEL_ALPN),
        )
        .await
        {
            Ok(Ok(conn)) => conn,
            Ok(Err(err)) => {
                endpoint.close().await;
                return Err(P2pError::ConnectFailed(err.to_string()));
            }
            Err(_) => {
                endpoint.close().await;
                return Err(P2pError::ConnectFailed(
                    "истекло время открытия туннеля данных (20 с)".to_string(),
                ));
            }
        };

        let listener = match TcpListener::bind(("127.0.0.1", 0)).await {
            Ok(l) => l,
            Err(err) => {
                endpoint.close().await;
                return Err(P2pError::Io(err));
            }
        };
        let local_port = listener.local_addr()?.port();
        let local_bind_addr = format!("127.0.0.1:{local_port}");

        let motd = format!("Костёр · {} ({})", manifest.host_name, manifest.room_name);

        let shared = Arc::new(ClientShared {
            local_bind_addr: local_bind_addr.clone(),
            local_port,
            connected: AtomicBool::new(true),
            rtt_ms: AtomicU64::new(initial_rtt_ms),
            has_rtt: AtomicBool::new(true),
            manifest: RwLock::new(manifest),
            active_streams: Arc::new(AtomicU32::new(0)),
            total_bytes_tx: Arc::new(AtomicU64::new(0)),
            total_bytes_rx: Arc::new(AtomicU64::new(0)),
        });

        let cancel = LaunchCancelToken::new();

        // 1. Local TCP accept loop -> QUIC tunnel streams
        let shared_tcp = Arc::clone(&shared);
        let cancel_tcp = cancel.clone();
        let listener_task = tokio::spawn(async move {
            client_tcp_accept_loop(listener, tunnel_conn, shared_tcp, cancel_tcp).await;
        });

        // 2. Periodic 5s ping loop updating RTT and host lan_port_ready status
        let control_ping = control_conn.clone();
        let shared_ping = Arc::clone(&shared);
        let cancel_ping = cancel.clone();
        let ping_task = tokio::spawn(async move {
            client_ping_loop(control_ping, shared_ping, cancel_ping).await;
        });

        // 3. Local Minecraft LAN multicast broadcaster (224.0.2.60:4445)
        let broadcaster_task = if enable_lan_broadcast {
            Some(spawn_lan_broadcaster(motd, local_port, cancel.clone()))
        } else {
            None
        };

        info!(
            local_bind_addr = %local_bind_addr,
            initial_rtt_ms,
            "Connected to Koster P2P host room"
        );

        Ok(Self {
            endpoint,
            control_conn,
            player_name,
            launcher_version,
            shared,
            cancel,
            listener_task,
            ping_task,
            broadcaster_task,
        })
    }

    /// Re-fetches the latest [`RoomManifest`] from the host over `control_conn`.
    pub async fn refresh_manifest(&self) -> Result<RoomManifest> {
        let fresh = request_room_manifest(
            &self.control_conn,
            self.player_name.clone(),
            self.launcher_version.clone(),
        )
        .await?;
        *self.shared.manifest.write().await = fresh.clone();
        Ok(fresh)
    }

    /// Returns a live status snapshot for the UI.
    pub async fn status(&self) -> ClientStatusSnapshot {
        let manifest = self.shared.manifest.read().await.clone();
        let rtt_ms = self
            .shared
            .has_rtt
            .load(Ordering::Relaxed)
            .then(|| self.shared.rtt_ms.load(Ordering::Relaxed));

        ClientStatusSnapshot {
            connected: self.shared.connected.load(Ordering::SeqCst),
            local_bind_addr: self.shared.local_bind_addr.clone(),
            local_port: self.shared.local_port,
            rtt_ms,
            manifest,
            active_streams: self.shared.active_streams.load(Ordering::Relaxed),
            total_bytes_tx: self.shared.total_bytes_tx.load(Ordering::Relaxed),
            total_bytes_rx: self.shared.total_bytes_rx.load(Ordering::Relaxed),
        }
    }

    /// Immediately cancels listener, ping loop, UDP broadcaster, active tunnels, and closes the endpoint.
    pub async fn disconnect(self) {
        self.shared.connected.store(false, Ordering::SeqCst);
        self.cancel.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(2), self.listener_task).await;
        let _ = tokio::time::timeout(Duration::from_secs(2), self.ping_task).await;
        if let Some(bc) = self.broadcaster_task {
            let _ = tokio::time::timeout(Duration::from_secs(2), bc).await;
        }
        self.endpoint.close().await;
        info!("Disconnected from Koster P2P host room cleanly");
    }
}

async fn request_room_manifest(
    control_conn: &Connection,
    player_name: String,
    launcher_version: String,
) -> Result<RoomManifest> {
    let rpc = async {
        let (mut send, mut recv) = control_conn
            .open_bi()
            .await
            .map_err(|err| P2pError::ConnectFailed(err.to_string()))?;
        write_control_frame(
            &mut send,
            &ControlRequest::GetRoomInfo {
                player_name,
                launcher_version,
            },
        )
        .await?;
        let _ = send.finish();

        let resp: ControlResponse = read_control_frame(&mut recv).await?;
        match resp {
            ControlResponse::RoomInfo(manifest) => Ok(manifest),
            ControlResponse::Error { message } => Err(P2pError::Protocol(message)),
            other => Err(P2pError::Protocol(format!(
                "неожиданный ответ хоста: {other:?}"
            ))),
        }
    };

    match tokio::time::timeout(RPC_TIMEOUT, rpc).await {
        Ok(res) => res,
        Err(_) => Err(P2pError::ConnectFailed(
            "таймаут получения информации о комнате хоста".to_string(),
        )),
    }
}

async fn client_tcp_accept_loop(
    listener: TcpListener,
    tunnel_conn: Connection,
    shared: Arc<ClientShared>,
    cancel: LaunchCancelToken,
) {
    let mut cancel_rx = cancel.subscribe();

    loop {
        let accepted = tokio::select! {
            biased;
            _ = wait_cancelled(&mut cancel_rx) => break,
            res = listener.accept() => res,
        };

        let Ok((tcp, _peer_addr)) = accepted else {
            break;
        };
        let _ = tcp.set_nodelay(true);

        let conn_c = tunnel_conn.clone();
        let shared_c = Arc::clone(&shared);
        let cancel_c = cancel.clone();

        tokio::spawn(async move {
            let Ok((send, recv)) = conn_c.open_bi().await else {
                debug!("Failed to open QUIC tunnel bi-stream for incoming local Minecraft client");
                return;
            };

            let _guard = ActiveStreamGuard::new(Arc::clone(&shared_c.active_streams));
            let tx_counter = Arc::clone(&shared_c.total_bytes_tx);
            let rx_counter = Arc::clone(&shared_c.total_bytes_rx);

            relay_tcp_and_quic_counted(
                tcp,
                send,
                recv,
                cancel_c,
                move |n| {
                    tx_counter.fetch_add(n, Ordering::Relaxed);
                },
                move |n| {
                    rx_counter.fetch_add(n, Ordering::Relaxed);
                },
            )
            .await;
        });
    }
}

async fn client_ping_loop(
    control_conn: Connection,
    shared: Arc<ClientShared>,
    cancel: LaunchCancelToken,
) {
    let mut cancel_rx = cancel.subscribe();
    let mut nonce: u64 = 1;
    let mut consecutive_failures: u32 = 0;

    loop {
        tokio::select! {
            biased;
            _ = wait_cancelled(&mut cancel_rx) => break,
            _ = tokio::time::sleep(PING_INTERVAL) => {}
        }

        if cancel.is_cancelled() {
            break;
        }

        let t0 = Instant::now();
        let ping_res = tokio::time::timeout(RPC_TIMEOUT, async {
            let (mut send, mut recv) = control_conn
                .open_bi()
                .await
                .map_err(|err| P2pError::Protocol(err.to_string()))?;
            write_control_frame(&mut send, &ControlRequest::Ping { nonce }).await?;
            let _ = send.finish();
            read_control_frame::<_, ControlResponse>(&mut recv).await
        })
        .await;

        nonce = nonce.wrapping_add(1);

        match ping_res {
            Ok(Ok(ControlResponse::Pong { lan_port_ready, .. })) => {
                consecutive_failures = 0;
                shared
                    .rtt_ms
                    .store(t0.elapsed().as_millis() as u64, Ordering::Relaxed);
                shared.has_rtt.store(true, Ordering::Relaxed);
                shared.connected.store(true, Ordering::SeqCst);
                shared.manifest.write().await.lan_port_ready = lan_port_ready;
            }
            _ => {
                consecutive_failures += 1;
                debug!(consecutive_failures, "P2P host ping failed");
                if consecutive_failures >= 3 {
                    shared.connected.store(false, Ordering::SeqCst);
                    break;
                }
            }
        }
    }
}
