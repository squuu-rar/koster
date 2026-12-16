use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Duration;

use koster_core::LaunchCancelToken;
use tokio::net::UdpSocket;
use tracing::debug;

/// Standard Minecraft Java Edition LAN discovery multicast group (`224.0.2.60:4445`).
pub const MINECRAFT_LAN_MULTICAST_ADDR: SocketAddrV4 =
    SocketAddrV4::new(Ipv4Addr::new(224, 0, 2, 60), 4445);

const LAN_BROADCAST_INTERVAL: Duration = Duration::from_millis(1500);

const LAN_PORT_PHRASES: [&str; 6] = [
    "hosted on port",
    "started serving on",
    "запущен на порту",
    "запущена на порту",
    "локального сервера",
    "lan server on port",
];

/// Parses a Minecraft LAN host port (`1024..=65535`) from a stdout/stderr game log line.
///
/// Recognizes English, Russian, and legacy Minecraft LAN log messages while rejecting
/// unrelated numbers, timestamps, or privileged ports (`< 1024`).
pub fn parse_minecraft_lan_port(log_line: &str) -> Option<u16> {
    let lower = log_line.to_lowercase();

    for phrase in LAN_PORT_PHRASES {
        if let Some(pos) = lower.find(phrase) {
            let tail = &lower[pos + phrase.len()..];
            if let Some(port) = extract_first_valid_port(tail) {
                return Some(port);
            }
        }
    }

    None
}

fn extract_first_valid_port(tail: &str) -> Option<u16> {
    for raw_token in tail.split_whitespace() {
        let digits_only = raw_token.trim_matches(|c: char| !c.is_ascii_digit());
        if digits_only.is_empty() || !digits_only.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if let Ok(port) = digits_only.parse::<u16>()
            && port >= 1024
        {
            return Some(port);
        }
    }
    None
}

/// Formats a standard Minecraft LAN announcement packet payload, stripping unsafe delimiters.
pub fn format_lan_announcement(motd: &str, local_port: u16) -> String {
    let clean_motd: String = motd
        .chars()
        .filter(|&c| c != '[' && c != ']' && c != '\r' && c != '\n')
        .collect();
    let trimmed = clean_motd.trim();
    let display = if trimmed.is_empty() {
        "Костёр P2P"
    } else {
        trimmed
    };
    format!("[MOTD]{display}[/MOTD][AD]{local_port}[/AD]")
}

async fn wait_cancelled(rx: &mut tokio::sync::watch::Receiver<bool>) {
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

/// Spawns a background UDP task broadcasting a Minecraft LAN world announcement
/// to `224.0.2.60:4445` every 1.5 seconds until `cancel` is triggered.
///
/// Socket errors are logged at `debug!` level and never crash the P2P tunnel.
pub fn spawn_lan_broadcaster(
    motd: String,
    local_port: u16,
    cancel: LaunchCancelToken,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let packet = format_lan_announcement(&motd, local_port).into_bytes();
        let socket = match UdpSocket::bind("0.0.0.0:0").await {
            Ok(sock) => sock,
            Err(err) => {
                debug!(error = %err, "Failed to bind UDP socket for LAN discovery broadcaster");
                return;
            }
        };
        let _ = socket.set_multicast_loop_v4(true);
        let _ = socket.set_multicast_ttl_v4(1);

        let mut cancel_rx = cancel.subscribe();
        loop {
            if cancel.is_cancelled() {
                break;
            }
            if let Err(err) = socket.send_to(&packet, MINECRAFT_LAN_MULTICAST_ADDR).await {
                debug!(error = %err, "Failed to send Minecraft LAN multicast announcement");
            }
            tokio::select! {
                biased;
                _ = wait_cancelled(&mut cancel_rx) => break,
                _ = tokio::time::sleep(LAN_BROADCAST_INTERVAL) => {}
            }
        }
        debug!(local_port, "Stopped Minecraft LAN multicast broadcaster");
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_minecraft_lan_port_detects_en_ru_and_legacy_lines() {
        // Modern English
        assert_eq!(
            parse_minecraft_lan_port(
                "[14:22:01] [Render thread/INFO]: [System] [CHAT] Local game hosted on port 54321"
            ),
            Some(54321)
        );
        // Legacy / IntegratedServer
        assert_eq!(
            parse_minecraft_lan_port("[14:22:01] [Server thread/INFO]: Started serving on 49152"),
            Some(49152)
        );
        // Russian translations (with trailing punctuation / brackets)
        assert_eq!(
            parse_minecraft_lan_port(
                "[14:22:01] [Render thread/INFO]: [CHAT] Локальный сервер запущен на порту 38412."
            ),
            Some(38412)
        );
        assert_eq!(
            parse_minecraft_lan_port("Локальная игра запущена на порту 25565]"),
            Some(25565)
        );
        assert_eq!(
            parse_minecraft_lan_port("[CHAT] Порт локального сервера: 41234"),
            Some(41234)
        );

        // Negative cases: ordinary logs, dates, privileged ports < 1024, overflow > 65535
        assert_eq!(
            parse_minecraft_lan_port("[14:22:01] [Render thread/INFO]: Loaded 12345 chunks"),
            None
        );
        assert_eq!(
            parse_minecraft_lan_port("Local game hosted on port 80"),
            None
        );
        assert_eq!(
            parse_minecraft_lan_port("Local game hosted on port 99999"),
            None
        );
        assert_eq!(
            parse_minecraft_lan_port("Started serving on invalid_port"),
            None
        );
    }

    #[test]
    fn format_lan_announcement_sanitizes_brackets_and_newlines() {
        let msg = format_lan_announcement("Костёр · [Host]\nWorld", 45678);
        assert_eq!(msg, "[MOTD]Костёр · HostWorld[/MOTD][AD]45678[/AD]");
    }
}
