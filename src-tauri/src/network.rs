use std::net::UdpSocket;
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::models::HostStatus;

const TCP_CHECK_TIMEOUT_MS: u64 = 1500;
const WOL_PORT: u16 = 9;

fn format_socket_target(host: &str, port: u16) -> String {
    let trimmed = host.trim();
    if trimmed.contains(':') && !trimmed.starts_with('[') && !trimmed.ends_with(']') {
        format!("[{trimmed}]:{port}")
    } else {
        format!("{trimmed}:{port}")
    }
}

/// Performs an async TCP connect check with configurable timeout.
pub async fn check_tcp_reachable(host: &str, port: u16, timeout_ms: u64) -> HostStatus {
    let trimmed = host.trim();
    if trimmed.is_empty() || port == 0 {
        return HostStatus {
            online: false,
            latency_ms: None,
            error: Some("Geçersiz host veya port".to_string()),
        };
    }

    let target = format_socket_target(trimmed, port);
    let started = Instant::now();

    match timeout(Duration::from_millis(timeout_ms), TcpStream::connect(&target)).await {
        Ok(Ok(stream)) => {
            let latency = started.elapsed().as_millis() as u64;
            drop(stream);
            HostStatus {
                online: true,
                latency_ms: Some(latency),
                error: None,
            }
        }
        Ok(Err(err)) => HostStatus {
            online: false,
            latency_ms: None,
            error: Some(err.to_string()),
        },
        Err(_) => HostStatus {
            online: false,
            latency_ms: None,
            error: Some("Zaman aşımı".to_string()),
        },
    }
}

/// Performs an async TCP connect check to verify whether a TailRemote host port is reachable.
#[tauri::command]
pub async fn check_host_online(host: String, port: u16) -> Result<HostStatus, String> {
    Ok(check_tcp_reachable(&host, port, TCP_CHECK_TIMEOUT_MS).await)
}

fn parse_mac_address(raw: &str) -> Result<[u8; 6], String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect();

    if cleaned.len() != 12 {
        return Err("Geçersiz MAC adresi. Örnek format: AA:BB:CC:DD:EE:FF".to_string());
    }

    let mut mac = [0u8; 6];
    for (idx, chunk) in cleaned.as_bytes().chunks_exact(2).enumerate() {
        let hex_pair = std::str::from_utf8(chunk)
            .map_err(|_| "MAC adresi ayrıştırılamadı.".to_string())?;
        mac[idx] = u8::from_str_radix(hex_pair, 16)
            .map_err(|_| "MAC adresinde geçersiz hexadecimal karakter.".to_string())?;
    }

    Ok(mac)
}

fn build_magic_packet(mac: [u8; 6]) -> [u8; 102] {
    let mut packet = [0xFFu8; 102];
    for i in 0..16 {
        let offset = 6 + i * 6;
        packet[offset..offset + 6].copy_from_slice(&mac);
    }
    packet
}

/// Sends a Wake-on-LAN Magic Packet over UDP broadcast (port 9).
#[tauri::command]
pub async fn send_wol(mac_address: String) -> Result<(), String> {
    let mac = parse_mac_address(&mac_address)?;
    let packet = build_magic_packet(mac);

    let socket = UdpSocket::bind("0.0.0.0:0")
        .map_err(|e| format!("UDP soketi açılamadı: {e}"))?;
    socket
        .set_broadcast(true)
        .map_err(|e| format!("UDP broadcast etkinleştirilemedi: {e}"))?;

    socket
        .send_to(&packet, ("255.255.255.255", WOL_PORT))
        .map_err(|e| format!("Magic Packet gönderilemedi: {e}"))?;

    Ok(())
}
