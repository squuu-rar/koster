use iroh::EndpointAddr;
use iroh_tickets::Ticket;
use iroh_tickets::endpoint::EndpointTicket;
use koster_core::{ModLoader, ModSource};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::error::{P2pError, Result};

/// ALPN identifier for control JSON RPC frames (room manifest, ping/pong).
pub const KOSTER_CONTROL_ALPN: &[u8] = b"koster/control/1";

/// ALPN identifier for raw bidirectional Minecraft TCP↔QUIC streams.
pub const KOSTER_TUNNEL_ALPN: &[u8] = b"koster/tunnel/1";

/// Human-friendly room key prefix displayed to users.
pub const ROOM_KEY_PREFIX: &str = "KOSTER-";

/// Strict upper limit for a single length-prefixed JSON control frame (4 MiB).
pub const MAX_CONTROL_FRAME_BYTES: usize = 4 * 1024 * 1024;

/// Encodes an `iroh::EndpointAddr` into a copy-friendly `KOSTER-...` room key.
pub fn encode_room_key(addr: EndpointAddr) -> String {
    let ticket = EndpointTicket::new(addr);
    format!("{ROOM_KEY_PREFIX}{}", ticket.encode_string())
}

/// Decodes a `KOSTER-...` (or raw `endpoint...`) room key into an `iroh::EndpointAddr`.
pub fn decode_room_key(raw: &str) -> Result<EndpointAddr> {
    let cleaned: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if cleaned.is_empty() {
        return Err(P2pError::InvalidRoomKey("ключ комнаты пуст".to_string()));
    }

    let body = if cleaned.len() >= ROOM_KEY_PREFIX.len()
        && cleaned[..ROOM_KEY_PREFIX.len()].eq_ignore_ascii_case(ROOM_KEY_PREFIX)
    {
        &cleaned[ROOM_KEY_PREFIX.len()..]
    } else {
        cleaned.as_str()
    };

    let lower = body.to_ascii_lowercase();
    let ticket = EndpointTicket::decode_string(&lower)
        .map_err(|err| P2pError::InvalidRoomKey(err.to_string()))?;
    Ok(ticket.endpoint_addr().clone())
}

/// Metadata for a single active mod shared in a room manifest (never raw JAR bytes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedModSpec {
    pub filename: String,
    pub title: String,
    pub sha1: String,
    pub file_size: u64,
    #[serde(default)]
    pub source: Option<ModSource>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub version_id: Option<String>,
}

/// Room metadata advertised by the host over `KOSTER_CONTROL_ALPN`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomManifest {
    pub host_name: String,
    pub room_name: String,
    pub mc_version: String,
    pub loader: ModLoader,
    pub lan_port_ready: bool,
    #[serde(default)]
    pub mods: Vec<SharedModSpec>,
}

/// Client → Host control request frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlRequest {
    GetRoomInfo {
        player_name: String,
        launcher_version: String,
    },
    Ping {
        nonce: u64,
    },
}

/// Host → Client control response frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlResponse {
    RoomInfo(RoomManifest),
    Pong {
        nonce: u64,
        lan_port_ready: bool,
        peer_count: usize,
    },
    Error {
        message: String,
    },
}

/// Live stats of a single connected friend seen by the host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectedPeerInfo {
    pub peer_id: String,
    pub player_name: String,
    pub connected_at_unix: u64,
    pub active_streams: u32,
    pub bytes_tx: u64,
    pub bytes_rx: u64,
}

/// Snapshot of an active host room exposed to UI / IPC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostStatusSnapshot {
    pub running: bool,
    pub room_key: String,
    pub instance_id: String,
    pub room_name: String,
    pub mc_version: String,
    pub loader: ModLoader,
    pub lan_port: Option<u16>,
    pub lan_port_auto_detected: bool,
    pub mods_count: usize,
    pub peers: Vec<ConnectedPeerInfo>,
    pub total_bytes_tx: u64,
    pub total_bytes_rx: u64,
}

/// Snapshot of an active friend client tunnel exposed to UI / IPC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientStatusSnapshot {
    pub connected: bool,
    pub local_bind_addr: String,
    pub local_port: u16,
    pub rtt_ms: Option<u64>,
    pub manifest: RoomManifest,
    pub active_streams: u32,
    pub total_bytes_tx: u64,
    pub total_bytes_rx: u64,
}

/// Writes a length-prefixed (`u32` big-endian) JSON control frame to `writer`.
pub async fn write_control_frame<W, T>(writer: &mut W, payload: &T) -> Result<()>
where
    W: AsyncWrite + Unpin,
    T: Serialize,
{
    let bytes = serde_json::to_vec(payload)
        .map_err(|err| P2pError::Protocol(format!("не удалось сериализовать кадр: {err}")))?;
    if bytes.len() > MAX_CONTROL_FRAME_BYTES {
        return Err(P2pError::Protocol(format!(
            "размер управляющего кадра ({} Б) превышает лимит {} Б",
            bytes.len(),
            MAX_CONTROL_FRAME_BYTES
        )));
    }
    let len = u32::try_from(bytes.len())
        .map_err(|_| P2pError::Protocol("переполнение длины управляющего кадра".to_string()))?;
    writer.write_all(&len.to_be_bytes()).await?;
    writer.write_all(&bytes).await?;
    writer.flush().await?;
    Ok(())
}

/// Reads a length-prefixed (`u32` big-endian) JSON control frame from `reader`.
pub async fn read_control_frame<R, T>(reader: &mut R) -> Result<T>
where
    R: AsyncRead + Unpin,
    T: DeserializeOwned,
{
    let mut len_buf = [0_u8; 4];
    reader.read_exact(&mut len_buf).await?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len == 0 || len > MAX_CONTROL_FRAME_BYTES {
        return Err(P2pError::Protocol(format!(
            "некорректный размер управляющего кадра: {len} байт"
        )));
    }
    let mut payload = vec![0_u8; len];
    reader.read_exact(&mut payload).await?;
    serde_json::from_slice(&payload)
        .map_err(|err| P2pError::Protocol(format!("некорректный JSON кадра: {err}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::{PublicKey, TransportAddr};
    use std::str::FromStr;

    #[test]
    fn room_key_encode_decode_roundtrip_and_prefix_handling() {
        let key =
            PublicKey::from_str("ae58ff8833241ac82d6ff7611046ed67b5072d142c588d0063e942d9a75502b6")
                .unwrap();
        let addr = EndpointAddr::from_parts(
            key,
            [TransportAddr::Ip("127.0.0.1:45123".parse().unwrap())],
        );

        let encoded = encode_room_key(addr.clone());
        assert!(encoded.starts_with(ROOM_KEY_PREFIX));

        // Exact roundtrip
        let decoded = decode_room_key(&encoded).unwrap();
        assert_eq!(decoded, addr);

        // Case-insensitive prefix + whitespace/newlines stripped cleanly
        let messy = format!("  koster-{}\n", encoded.strip_prefix(ROOM_KEY_PREFIX).unwrap());
        let decoded_messy = decode_room_key(&messy).unwrap();
        assert_eq!(decoded_messy, addr);

        // Raw ticket without KOSTER- prefix also decodes
        let raw = encoded.strip_prefix(ROOM_KEY_PREFIX).unwrap();
        assert_eq!(decode_room_key(raw).unwrap(), addr);

        // Invalid / empty keys fail cleanly
        assert!(decode_room_key("   ").is_err());
        assert!(decode_room_key("KOSTER-not-a-valid-ticket").is_err());
    }
}
