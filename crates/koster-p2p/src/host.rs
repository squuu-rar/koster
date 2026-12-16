use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use iroh::endpoint::{Builder, Connection, RecvStream, SendStream, presets};
use iroh::Endpoint;
use koster_core::{LaunchCancelToken, ModLoader};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::RwLock;
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

use crate::error::{P2pError, Result};
use crate::protocol::{
    ConnectedPeerInfo, ControlRequest, ControlResponse, HostStatusSnapshot, KOSTER_CONTROL_ALPN,
    KOSTER_TUNNEL_ALPN, RoomManifest, SharedModSpec, encode_room_key, read_control_frame,
    write_control_frame,
};

const ONLINE_WAIT_TIMEOUT: Duration = Duration::from_secs(10);
const RELAY_BUF_BYTES: usize = 16 * 1024;

/// Parameters for creating a new P2P host room.
#[derive(Debug, Clone)]
pub struct HostStartConfig {
    pub instance_id: String,
    pub host_name: String,
    pub room_name: String,
    pub mc_version: String,
    pub loader: ModLoader,
    pub mods: Vec<SharedModSpec>,
    pub initial_lan_port: Option<u16>,
    pub lan_port_auto_detected: bool,
}

struct PeerState {
    peer_id: String,
    player_name: String,
    connected_at_unix: u64,
    active_streams: Arc<AtomicU32>,
    bytes_tx: Arc<AtomicU64>,
    bytes_rx: Arc<AtomicU64>,
}

struct HostShared {
    instance_id: String,
    host_name: String,
    room_name: String,
    mc_version: String,
    loader: ModLoader,
    mods: Vec<SharedModSpec>,
    room_key: String,
    lan_port: AtomicU16,
    lan_port_auto: AtomicBool,
    running: AtomicBool,
    peers: RwLock<HashMap<String, PeerState>>,
    total_bytes_tx: AtomicU64,
    total_bytes_rx: AtomicU64,
}

impl HostShared {
    fn build_manifest(&self) -> RoomManifest {
        RoomManifest {
            host_name: self.host_name.clone(),
            room_name: self.room_name.clone(),
            mc_version: self.mc_version.clone(),
            loader: self.loader.clone(),
            lan_port_ready: self.lan_port.load(Ordering::SeqCst) > 0,
            mods: self.mods.clone(),
        }
    }

    async fn snapshot(&self) -> HostStatusSnapshot {
        let port_raw = self.lan_port.load(Ordering::SeqCst);
        let peers_guard = self.peers.read().await;
        let mut peers: Vec<ConnectedPeerInfo> = peers_guard
            .values()
            .map(|p| ConnectedPeerInfo {
                peer_id: p.peer_id.clone(),
                player_name: p.player_name.clone(),
                connected_at_unix: p.connected_at_unix,
                active_streams: p.active_streams.load(Ordering::Relaxed),
                bytes_tx: p.bytes_tx.load(Ordering::Relaxed),
                bytes_rx: p.bytes_rx.load(Ordering::Relaxed),
            })
            .collect();
        peers.sort_by_key(|p| p.connected_at_unix);

        HostStatusSnapshot {
            running: self.running.load(Ordering::SeqCst),
            room_key: self.room_key.clone(),
            instance_id: self.instance_id.clone(),
            room_name: self.room_name.clone(),
            mc_version: self.mc_version.clone(),
            loader: self.loader.clone(),
            lan_port: (port_raw > 0).then_some(port_raw),
            lan_port_auto_detected: self.lan_port_auto.load(Ordering::SeqCst),
            mods_count: self.mods.len(),
            peers,
            total_bytes_tx: self.total_bytes_tx.load(Ordering::Relaxed),
            total_bytes_rx: self.total_bytes_rx.load(Ordering::Relaxed),
        }
    }

    async fn ensure_peer(&self, peer_id: &str, player_name: Option<String>) -> (Arc<AtomicU32>, Arc<AtomicU64>, Arc<AtomicU64>) {
        let mut guard = self.peers.write().await;
        if let Some(existing) = guard.get_mut(peer_id) {
            if let Some(name) = player_name
                && !name.trim().is_empty()
            {
                existing.player_name = name;
            }
            return (
                Arc::clone(&existing.active_streams),
                Arc::clone(&existing.bytes_tx),
                Arc::clone(&existing.bytes_rx),
            );
        }

        let display = player_name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| short_peer_label(peer_id));
        let active_streams = Arc::new(AtomicU32::new(0));
        let bytes_tx = Arc::new(AtomicU64::new(0));
        let bytes_rx = Arc::new(AtomicU64::new(0));
        guard.insert(
            peer_id.to_string(),
            PeerState {
                peer_id: peer_id.to_string(),
                player_name: display,
                connected_at_unix: now_unix_secs(),
                active_streams: Arc::clone(&active_streams),
                bytes_tx: Arc::clone(&bytes_tx),
                bytes_rx: Arc::clone(&bytes_rx),
            },
        );
        (active_streams, bytes_tx, bytes_rx)
    }
}

/// Active P2P room hosted by this launcher instance.
pub struct HostSession {
    endpoint: Endpoint,
    shared: Arc<HostShared>,
    cancel: LaunchCancelToken,
    accept_task: JoinHandle<()>,
}

impl HostSession {
    /// Starts a new P2P host room using default iroh N0 relay + NAT traversal + DNS discovery.
    pub async fn start(config: HostStartConfig) -> Result<Self> {
        let builder = Endpoint::builder(presets::N0);
        Self::start_with_builder(config, builder, true).await
    }

    /// Starts a host room with a custom `iroh::endpoint::Builder` (used for offline local tests).
    pub async fn start_with_builder(
        config: HostStartConfig,
        builder: Builder,
        wait_online: bool,
    ) -> Result<Self> {
        let endpoint = builder
            .alpns(vec![
                KOSTER_CONTROL_ALPN.to_vec(),
                KOSTER_TUNNEL_ALPN.to_vec(),
            ])
            .bind()
            .await
            .map_err(|err| P2pError::EndpointInit(err.to_string()))?;

        if wait_online
            && tokio::time::timeout(ONLINE_WAIT_TIMEOUT, endpoint.online())
                .await
                .is_err()
        {
            warn!("Timed out waiting for iroh relay/online status; using currently known endpoint address");
        }

        let addr = endpoint.addr();
        let room_key = encode_room_key(addr);
        let init_port = config.initial_lan_port.unwrap_or(0);

        let shared = Arc::new(HostShared {
            instance_id: config.instance_id,
            host_name: config.host_name,
            room_name: config.room_name,
            mc_version: config.mc_version,
            loader: config.loader,
            mods: config.mods,
            room_key,
            lan_port: AtomicU16::new(init_port),
            lan_port_auto: AtomicBool::new(init_port > 0 && config.lan_port_auto_detected),
            running: AtomicBool::new(true),
            peers: RwLock::new(HashMap::new()),
            total_bytes_tx: AtomicU64::new(0),
            total_bytes_rx: AtomicU64::new(0),
        });

        let cancel = LaunchCancelToken::new();
        let ep_loop = endpoint.clone();
        let shared_loop = Arc::clone(&shared);
        let cancel_loop = cancel.clone();

        let accept_task = tokio::spawn(async move {
            host_accept_loop(ep_loop, shared_loop, cancel_loop).await;
        });

        info!(
            instance_id = %shared.instance_id,
            lan_port = init_port,
            "Started Koster P2P host room"
        );

        Ok(Self {
            endpoint,
            shared,
            cancel,
            accept_task,
        })
    }

    /// Updates the local Minecraft LAN port forwarded to connected friends.
    pub fn set_lan_port(&self, port: Option<u16>, auto_detected: bool) {
        let raw = port.unwrap_or(0);
        self.shared.lan_port.store(raw, Ordering::SeqCst);
        self.shared
            .lan_port_auto
            .store(raw > 0 && auto_detected, Ordering::SeqCst);
        info!(port = raw, auto_detected, "Updated P2P host LAN port");
    }

    /// Returns whether the currently stored LAN port was auto-detected from game logs.
    pub fn is_lan_port_auto_detected(&self) -> bool {
        self.shared.lan_port_auto.load(Ordering::SeqCst)
    }

    /// Returns the shareable `KOSTER-...` room key.
    pub fn room_key(&self) -> &str {
        &self.shared.room_key
    }

    /// Returns a live status snapshot for the UI.
    pub async fn status(&self) -> HostStatusSnapshot {
        self.shared.snapshot().await
    }

    /// Stops accepting peers, terminates all active tunnels, and closes the `iroh::Endpoint`.
    pub async fn stop(self) {
        self.shared.running.store(false, Ordering::SeqCst);
        self.cancel.cancel();
        self.endpoint.close().await;
        let _ = tokio::time::timeout(Duration::from_secs(3), self.accept_task).await;
        info!("Stopped Koster P2P host room cleanly");
    }
}

async fn host_accept_loop(endpoint: Endpoint, shared: Arc<HostShared>, cancel: LaunchCancelToken) {
    let mut cancel_rx = cancel.subscribe();

    loop {
        let incoming = tokio::select! {
            biased;
            _ = wait_cancelled(&mut cancel_rx) => break,
            inc = endpoint.accept() => inc,
        };

        let Some(incoming) = incoming else {
            break;
        };

        let shared_conn = Arc::clone(&shared);
        let cancel_conn = cancel.clone();
        tokio::spawn(async move {
            let conn = match incoming.await {
                Ok(c) => c,
                Err(err) => {
                    debug!(error = %err, "Failed to establish incoming P2P connection");
                    return;
                }
            };

            let alpn = conn.alpn().to_vec();
            let peer_id = conn.remote_id().to_string();
            if alpn == KOSTER_CONTROL_ALPN {
                handle_control_connection(conn, peer_id, shared_conn, cancel_conn).await;
            } else if alpn == KOSTER_TUNNEL_ALPN {
                handle_tunnel_connection(conn, peer_id, shared_conn, cancel_conn).await;
            } else {
                debug!(peer_id, "Rejected incoming connection with unknown ALPN");
            }
        });
    }

    shared.running.store(false, Ordering::SeqCst);
}

async fn handle_control_connection(
    conn: Connection,
    peer_id: String,
    shared: Arc<HostShared>,
    cancel: LaunchCancelToken,
) {
    let mut cancel_rx = cancel.subscribe();
    loop {
        let bi = tokio::select! {
            biased;
            _ = wait_cancelled(&mut cancel_rx) => break,
            res = conn.accept_bi() => res,
        };
        let Ok((mut send, mut recv)) = bi else {
            break;
        };

        let req = match read_control_frame::<_, ControlRequest>(&mut recv).await {
            Ok(r) => r,
            Err(err) => {
                debug!(peer_id, error = %err, "Control frame read failed");
                let _ = write_control_frame(
                    &mut send,
                    &ControlResponse::Error {
                        message: err.to_string(),
                    },
                )
                .await;
                let _ = send.finish();
                continue;
            }
        };

        let resp = match req {
            ControlRequest::GetRoomInfo { player_name, .. } => {
                let _ = shared.ensure_peer(&peer_id, Some(player_name)).await;
                ControlResponse::RoomInfo(shared.build_manifest())
            }
            ControlRequest::Ping { nonce } => {
                let peer_count = shared.peers.read().await.len();
                ControlResponse::Pong {
                    nonce,
                    lan_port_ready: shared.lan_port.load(Ordering::SeqCst) > 0,
                    peer_count,
                }
            }
        };

        let _ = write_control_frame(&mut send, &resp).await;
        let _ = send.finish();
    }
}

async fn handle_tunnel_connection(
    conn: Connection,
    peer_id: String,
    shared: Arc<HostShared>,
    cancel: LaunchCancelToken,
) {
    let (peer_streams, peer_tx, peer_rx) = shared.ensure_peer(&peer_id, None).await;
    let mut cancel_rx = cancel.subscribe();

    loop {
        let bi = tokio::select! {
            biased;
            _ = wait_cancelled(&mut cancel_rx) => break,
            res = conn.accept_bi() => res,
        };
        let Ok((send, recv)) = bi else {
            break;
        };

        let lan_port = shared.lan_port.load(Ordering::SeqCst);
        if lan_port == 0 {
            debug!(peer_id, "Dropping tunnel stream because Minecraft LAN port is not open yet");
            let mut s = send;
            let _ = s.finish();
            continue;
        }

        let shared_stream = Arc::clone(&shared);
        let peer_streams_c = Arc::clone(&peer_streams);
        let peer_tx_c = Arc::clone(&peer_tx);
        let peer_rx_c = Arc::clone(&peer_rx);
        let cancel_stream = cancel.clone();
        let peer_id_c = peer_id.clone();

        tokio::spawn(async move {
            let tcp = match TcpStream::connect(("127.0.0.1", lan_port)).await {
                Ok(stream) => stream,
                Err(err) => {
                    debug!(
                        peer_id = %peer_id_c,
                        lan_port,
                        error = %err,
                        "Failed to connect to local Minecraft LAN port"
                    );
                    let mut s = send;
                    let _ = s.finish();
                    return;
                }
            };
            let _ = tcp.set_nodelay(true);

            let _guard = ActiveStreamGuard::new(peer_streams_c);
            let shared_stream_rx = Arc::clone(&shared_stream);
            relay_tcp_and_quic(
                tcp,
                send,
                recv,
                cancel_stream,
                move |n| {
                    peer_tx_c.fetch_add(n, Ordering::Relaxed);
                    shared_stream.total_bytes_tx.fetch_add(n, Ordering::Relaxed);
                },
                move |n| {
                    peer_rx_c.fetch_add(n, Ordering::Relaxed);
                    shared_stream_rx.total_bytes_rx.fetch_add(n, Ordering::Relaxed);
                },
            )
            .await;
        });
    }
}

/// Relays bidirectional bytes between a local TCP stream and a QUIC `(SendStream, RecvStream)`
/// pair with immediate cancellation and per-direction byte accounting.
pub(crate) async fn relay_tcp_and_quic_counted(
    tcp: TcpStream,
    mut quic_send: SendStream,
    mut quic_recv: RecvStream,
    cancel: LaunchCancelToken,
    on_to_quic: impl Fn(u64) + Send + Sync + 'static,
    on_from_quic: impl Fn(u64) + Send + Sync + 'static,
) {
    let (mut tcp_read, mut tcp_write) = tcp.into_split();
    let mut cancel_rx = cancel.subscribe();

    let to_quic = async {
        let mut buf = vec![0_u8; RELAY_BUF_BYTES];
        loop {
            match tcp_read.read(&mut buf).await {
                Ok(0) => {
                    let _ = quic_send.finish();
                    break;
                }
                Ok(n) => {
                    if quic_send.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                    on_to_quic(n as u64);
                }
                Err(_) => break,
            }
        }
    };

    let from_quic = async {
        let mut buf = vec![0_u8; RELAY_BUF_BYTES];
        loop {
            match quic_recv.read(&mut buf).await {
                Ok(Some(n)) if n > 0 => {
                    if tcp_write.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                    on_from_quic(n as u64);
                }
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => {
                    let _ = tcp_write.shutdown().await;
                    break;
                }
            }
        }
    };

    tokio::select! {
        biased;
        _ = wait_cancelled(&mut cancel_rx) => {}
        _ = async { tokio::join!(to_quic, from_quic) } => {}
    }
}

async fn relay_tcp_and_quic(
    tcp: TcpStream,
    quic_send: SendStream,
    quic_recv: RecvStream,
    cancel: LaunchCancelToken,
    on_to_quic: impl Fn(u64) + Send + Sync + 'static,
    on_from_quic: impl Fn(u64) + Send + Sync + 'static,
) {
    relay_tcp_and_quic_counted(tcp, quic_send, quic_recv, cancel, on_to_quic, on_from_quic).await;
}

pub(crate) struct ActiveStreamGuard {
    counter: Arc<AtomicU32>,
}

impl ActiveStreamGuard {
    pub(crate) fn new(counter: Arc<AtomicU32>) -> Self {
        counter.fetch_add(1, Ordering::Relaxed);
        Self { counter }
    }
}

impl Drop for ActiveStreamGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::Relaxed);
    }
}

pub(crate) async fn wait_cancelled(rx: &mut tokio::sync::watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    while rx.changed().await.is_ok() {
        if *rx.borrow() {
            return;
        }
    }
    std::future::pending::<()>().await;
}

fn short_peer_label(peer_id: &str) -> String {
    let prefix: String = peer_id.chars().take(8).collect();
    format!("Игрок-{prefix}")
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
