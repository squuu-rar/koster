pub mod client;
pub mod error;
pub mod host;
pub mod lan;
pub mod mods_sync;
pub mod protocol;

pub use client::ClientSession;
pub use error::{P2pError, Result};
pub use host::{HostSession, HostStartConfig};
pub use lan::{
    MINECRAFT_LAN_MULTICAST_ADDR, format_lan_announcement, parse_minecraft_lan_port,
    spawn_lan_broadcaster,
};
pub use mods_sync::{ModSyncReport, collect_instance_shared_mods, compare_room_mods};
pub use protocol::{
    ClientStatusSnapshot, ConnectedPeerInfo, ControlRequest, ControlResponse, HostStatusSnapshot,
    KOSTER_CONTROL_ALPN, KOSTER_TUNNEL_ALPN, MAX_CONTROL_FRAME_BYTES, ROOM_KEY_PREFIX,
    RoomManifest, SharedModSpec, decode_room_key, encode_room_key, read_control_frame,
    write_control_frame,
};

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::endpoint::presets;
    use iroh::{Endpoint, RelayMode};
    use koster_core::{ModLoader, ModSource};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    #[tokio::test]
    async fn end_to_end_local_p2p_control_and_tcp_tunnel() {
        // 1. Spawn a mock local Minecraft TCP echo server
        let mock_mc = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let mock_mc_port = mock_mc.local_addr().unwrap().port();
        let echo_task = tokio::spawn(async move {
            if let Ok((mut sock, _)) = mock_mc.accept().await {
                let mut buf = [0_u8; 4096];
                while let Ok(n) = sock.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    if sock.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                }
            }
        });

        // 2. Start HostSession with offline minimal endpoint (no external relay/internet needed)
        let host_builder = Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled);
        let host = HostSession::start_with_builder(
            HostStartConfig {
                instance_id: "survival-test".to_string(),
                host_name: "HostSteve".to_string(),
                room_name: "Выживание 1.21.4".to_string(),
                mc_version: "1.21.4".to_string(),
                loader: ModLoader::Fabric {
                    version: "0.16.10".to_string(),
                },
                mods: vec![SharedModSpec {
                    filename: "sodium.jar".to_string(),
                    title: "Sodium".to_string(),
                    sha1: "aabbccddeeff00112233445566778899aabbccdd".to_string(),
                    file_size: 123_456,
                    source: Some(ModSource::Modrinth),
                    project_id: Some("AANobbMI".to_string()),
                    version_id: Some("v1".to_string()),
                }],
                initial_lan_port: Some(mock_mc_port),
                lan_port_auto_detected: true,
            },
            host_builder,
            false,
        )
        .await
        .unwrap();

        let room_key = host.room_key().to_string();
        assert!(room_key.starts_with(ROOM_KEY_PREFIX));

        // 3. Connect ClientSession over loopback QUIC using the KOSTER- key
        let client_builder = Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled);
        let client = ClientSession::connect_with_builder(
            &room_key,
            "FriendAlex".to_string(),
            "0.1.0".to_string(),
            client_builder,
            false,
        )
        .await
        .unwrap();

        let client_status = client.status().await;
        assert!(client_status.connected);
        assert_eq!(client_status.manifest.host_name, "HostSteve");
        assert_eq!(client_status.manifest.mc_version, "1.21.4");
        assert!(client_status.manifest.lan_port_ready);
        assert_eq!(client_status.manifest.mods.len(), 1);
        assert!(client_status.local_port > 0);

        // 4. Send real TCP payload through local tunnel port -> QUIC -> Host -> Mock Echo -> Client
        let mut tcp = TcpStream::connect(("127.0.0.1", client_status.local_port))
            .await
            .unwrap();
        let payload = b"minecraft-handshake-packet-koster-p2p-ok";
        tcp.write_all(payload).await.unwrap();
        let mut echoed = vec![0_u8; payload.len()];
        tcp.read_exact(&mut echoed).await.unwrap();
        assert_eq!(echoed, payload);
        drop(tcp);

        // Give host counters a brief moment to settle
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;

        let host_status = host.status().await;
        assert!(host_status.running);
        assert_eq!(host_status.lan_port, Some(mock_mc_port));
        assert!(host_status.lan_port_auto_detected);
        assert_eq!(host_status.peers.len(), 1);
        assert_eq!(host_status.peers[0].player_name, "FriendAlex");
        assert!(host_status.total_bytes_tx >= payload.len() as u64);

        let final_client_status = client.status().await;
        assert!(final_client_status.total_bytes_tx >= payload.len() as u64);
        assert!(final_client_status.total_bytes_rx >= payload.len() as u64);

        // 5. Clean shutdown of both client and host
        client.disconnect().await;
        host.stop().await;
        let _ = echo_task.await;
    }
}
