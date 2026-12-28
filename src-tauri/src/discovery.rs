use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

const MDNS_ADDR: &str = "224.0.0.251:5353";
const TAILREMOTE_MDNS_SERVICE: &str = "_tailremote._tcp.local.";
const MDNS_LISTEN_MS: u64 = 750;
const REVERSE_LOOKUP_MS: u64 = 500;
const LAN_CONNECT_TIMEOUT_MS: u64 = 320;
const TAILSCALE_CONNECT_TIMEOUT_MS: u64 = 550;
const PROBE_READ_TIMEOUT_MS: u64 = 400;
const MAX_LAN_SUBNETS: usize = 2;

#[derive(Debug, Clone, Serialize)]
pub struct DiscoveredHost {
    pub name: String,
    pub host: String,
    pub hostname: Option<String>,
    pub port: u16,
    pub protocol: String,
    pub path: Option<String>,
    pub source: String,
    pub latency_ms: Option<u64>,
    /// Every lowercase address and host name known for this machine, used to recognise it
    /// when the same device is saved or found again under a different address.
    pub aliases: Vec<String>,
    #[serde(skip)]
    device_id: Option<String>,
}

/// Host names that say nothing about which machine they belong to.
fn is_generic_name(name: &str) -> bool {
    matches!(name, "" | "localhost" | "tailremote" | "tailscale host")
}

/// Expands an address or host name to its comparable forms: `nuc.tail1.ts.net` also gives `nuc`.
fn alias_forms(raw: &str) -> Vec<String> {
    let full = raw
        .trim()
        .trim_matches(['[', ']'])
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if full.parse::<IpAddr>().is_ok() {
        return vec![full];
    }
    let short = full.split('.').next().unwrap_or("").to_string();
    let mut out = Vec::new();
    for name in [full, short] {
        if !is_generic_name(&name) && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

fn collect_aliases<'a>(raw: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for alias in raw.into_iter().flat_map(alias_forms) {
        if !out.contains(&alias) {
            out.push(alias);
        }
    }
    out
}

fn is_same_device(a: &DiscoveredHost, b: &DiscoveredHost) -> bool {
    if let (Some(x), Some(y)) = (&a.device_id, &b.device_id) {
        return x == y;
    }
    a.aliases.iter().any(|alias| b.aliases.contains(alias))
}

/// Collapses all endpoints of one machine (LAN, Tailscale, mDNS, several ports) into one entry.
/// `items` must be ordered by preference: the first endpoint of a machine is the one shown.
fn merge_same_devices(items: Vec<DiscoveredHost>) -> Vec<DiscoveredHost> {
    let mut merged: Vec<DiscoveredHost> = Vec::new();
    for item in items {
        // One entry can link two groups that looked unrelated so far.
        let (mut same, rest): (Vec<_>, Vec<_>) =
            merged.into_iter().partition(|m| is_same_device(m, &item));
        merged = rest;
        same.push(item);

        let mut group = same.into_iter();
        let Some(mut first) = group.next() else {
            continue;
        };
        for other in group {
            if first.latency_ms.is_none() && first.host == other.host && first.port == other.port {
                first.latency_ms = other.latency_ms;
            }
            first.hostname = first.hostname.or(other.hostname);
            first.device_id = first.device_id.or(other.device_id);
            for alias in other.aliases {
                if !first.aliases.contains(&alias) {
                    first.aliases.push(alias);
                }
            }
        }
        merged.push(first);
    }
    merged
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ProbeResult {
    HttpTailRemote,
    HttpOther,
    HttpsConfirmed,
    UnknownTcp,
}

/// Encodes a DNS name (e.g. `_tailremote._tcp.local.`) into wire-format labels.
fn encode_dns_name(name: &str) -> Vec<u8> {
    let mut buf = Vec::new();
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            continue;
        }
        buf.push(label.len() as u8);
        buf.extend_from_slice(label.as_bytes());
    }
    buf.push(0);
    buf
}

/// Builds a standard DNS-SD PTR query packet. Setting `unicast_response = true` sets the QU bit
/// so responders can reply directly to our ephemeral UDP port without requiring root/5353 bind.
fn build_mdns_ptr_query(service: &str, unicast_response: bool) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(64);
    // Transaction ID (0 for mDNS), Flags (0 = standard query), QDCOUNT = 1, AN/NS/AR = 0
    pkt.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    pkt.extend_from_slice(&encode_dns_name(service));
    // QTYPE = PTR (12)
    pkt.extend_from_slice(&12u16.to_be_bytes());
    // QCLASS = IN (1), optionally with QU bit (0x8000)
    let qclass: u16 = if unicast_response { 0x8001 } else { 0x0001 };
    pkt.extend_from_slice(&qclass.to_be_bytes());
    pkt
}

/// Reads a compressed DNS domain name safely with pointer-loop protection.
fn read_dns_name(pkt: &[u8], start: usize) -> Option<(String, usize)> {
    let mut labels = Vec::new();
    let mut pos = start;
    let mut end_pos = None;
    let mut jumps = 0usize;

    loop {
        if pos >= pkt.len() || jumps > 16 {
            return None;
        }
        let len = pkt[pos];
        if len == 0 {
            if end_pos.is_none() {
                end_pos = Some(pos + 1);
            }
            break;
        }
        if (len & 0xC0) == 0xC0 {
            if pos + 1 >= pkt.len() {
                return None;
            }
            let ptr = (((len & 0x3F) as usize) << 8) | (pkt[pos + 1] as usize);
            if ptr >= pkt.len() {
                return None;
            }
            if end_pos.is_none() {
                end_pos = Some(pos + 2);
            }
            pos = ptr;
            jumps += 1;
            continue;
        }
        if (len & 0xC0) != 0 {
            return None;
        }
        let label_len = len as usize;
        pos += 1;
        if pos + label_len > pkt.len() {
            return None;
        }
        labels.push(String::from_utf8_lossy(&pkt[pos..pos + label_len]).to_string());
        pos += label_len;
    }

    Some((labels.join("."), end_pos.unwrap_or(pos)))
}

#[derive(Default)]
struct MdnsParsed {
    ptrs: Vec<(String, String)>,
    srvs: HashMap<String, (u16, String)>,
    txts: HashMap<String, HashMap<String, String>>,
    addrs: HashMap<String, Vec<IpAddr>>,
}

fn parse_txt_rdata(rdata: &[u8]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut pos = 0;
    while pos < rdata.len() {
        let len = rdata[pos] as usize;
        pos += 1;
        if pos + len > rdata.len() {
            break;
        }
        let item = String::from_utf8_lossy(&rdata[pos..pos + len]);
        if let Some((k, v)) = item.split_once('=') {
            out.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        } else if !item.trim().is_empty() {
            out.insert(item.trim().to_ascii_lowercase(), "true".to_string());
        }
        pos += len;
    }
    out
}

fn parse_mdns_packet(pkt: &[u8], acc: &mut MdnsParsed) {
    if pkt.len() < 12 {
        return;
    }
    let qdcount = u16::from_be_bytes([pkt[4], pkt[5]]) as usize;
    let ancount = u16::from_be_bytes([pkt[6], pkt[7]]) as usize;
    let nscount = u16::from_be_bytes([pkt[8], pkt[9]]) as usize;
    let arcount = u16::from_be_bytes([pkt[10], pkt[11]]) as usize;

    let mut pos = 12;
    for _ in 0..qdcount {
        let Some((_, next)) = read_dns_name(pkt, pos) else {
            return;
        };
        if next + 4 > pkt.len() {
            return;
        }
        pos = next + 4;
    }

    let total_rr = ancount.saturating_add(nscount).saturating_add(arcount);
    for _ in 0..total_rr {
        let Some((name, next)) = read_dns_name(pkt, pos) else {
            return;
        };
        if next + 10 > pkt.len() {
            return;
        }
        let rtype = u16::from_be_bytes([pkt[next], pkt[next + 1]]);
        let rdlength = u16::from_be_bytes([pkt[next + 8], pkt[next + 9]]) as usize;
        let rdata_start = next + 10;
        let rdata_end = rdata_start + rdlength;
        if rdata_end > pkt.len() {
            return;
        }
        let rdata = &pkt[rdata_start..rdata_end];
        let key = name.trim_end_matches('.').to_ascii_lowercase();

        match rtype {
            // A
            1 if rdata.len() == 4 => {
                let ip = IpAddr::V4(Ipv4Addr::new(rdata[0], rdata[1], rdata[2], rdata[3]));
                acc.addrs.entry(key).or_default().push(ip);
            }
            // PTR
            12 => {
                if let Some((target, _)) = read_dns_name(pkt, rdata_start) {
                    acc.ptrs.push((key, target.trim_end_matches('.').to_string()));
                }
            }
            // TXT
            16 => {
                let map = parse_txt_rdata(rdata);
                if !map.is_empty() {
                    acc.txts.entry(key).or_default().extend(map);
                }
            }
            // AAAA
            28 if rdata.len() == 16 => {
                let octets: [u8; 16] = rdata.try_into().unwrap();
                let ip = IpAddr::V6(std::net::Ipv6Addr::from(octets));
                acc.addrs.entry(key).or_default().push(ip);
            }
            // SRV
            33 if rdata.len() >= 6 => {
                let port = u16::from_be_bytes([rdata[4], rdata[5]]);
                if let Some((target, _)) = read_dns_name(pkt, rdata_start + 6) {
                    acc.srvs
                        .insert(key, (port, target.trim_end_matches('.').to_string()));
                }
            }
            _ => {}
        }

        pos = rdata_end;
    }
}

fn friendly_instance_name(instance: &str, target: Option<&str>) -> String {
    let base = instance
        .strip_suffix("._tailremote._tcp.local")
        .or_else(|| instance.strip_suffix("._tailremote._tcp"))
        .unwrap_or(instance)
        .trim();
    if !base.is_empty() {
        return base.to_string();
    }
    target
        .unwrap_or("TailRemote Host")
        .trim_end_matches(".local")
        .to_string()
}

fn discover_mdns_sync() -> Vec<DiscoveredHost> {
    let Ok(socket) = UdpSocket::bind("0.0.0.0:0") else {
        return Vec::new();
    };
    let _ = socket.set_read_timeout(Some(Duration::from_millis(120)));
    let _ = socket.set_multicast_ttl_v4(255);

    let qu_query = build_mdns_ptr_query(TAILREMOTE_MDNS_SERVICE, true);
    let qm_query = build_mdns_ptr_query(TAILREMOTE_MDNS_SERVICE, false);
    let _ = socket.send_to(&qu_query, MDNS_ADDR);
    let _ = socket.send_to(&qm_query, MDNS_ADDR);

    let mut parsed = MdnsParsed::default();
    let mut buf = [0u8; 4096];
    let deadline = Instant::now() + Duration::from_millis(MDNS_LISTEN_MS);

    while Instant::now() < deadline {
        match socket.recv_from(&mut buf) {
            Ok((n, _src)) if n > 12 => {
                parse_mdns_packet(&buf[..n], &mut parsed);
            }
            _ => {}
        }
    }

    let mut out = Vec::new();
    let mut seen_instances = HashSet::new();

    for (service_key, instance) in &parsed.ptrs {
        if service_key != "_tailremote._tcp.local" {
            continue;
        }
        let inst_key = instance.to_ascii_lowercase();
        if !seen_instances.insert(inst_key.clone()) {
            continue;
        }
        let Some((port, target)) = parsed.srvs.get(&inst_key) else {
            continue;
        };
        let target_key = target.to_ascii_lowercase();
        let txt = parsed.txts.get(&inst_key);

        let ip_opt = parsed.addrs.get(&target_key).and_then(|ips| {
            ips.iter()
                .find(|ip| ip.is_ipv4())
                .or_else(|| ips.first())
                .copied()
        });

        let mut host_addr = ip_opt
            .map(|ip| ip.to_string())
            .unwrap_or_else(|| target.clone());
        let mut port = *port;

        let mut proto = txt
            .and_then(|t| {
                if let Some(p) = t.get("scheme").or_else(|| t.get("proto")).or_else(|| t.get("protocol")) {
                    let p = p.to_ascii_lowercase();
                    if p == "https" || p == "http" {
                        return Some(p);
                    }
                }
                if t.get("tls").map(|v| v == "1" || v == "true").unwrap_or(false)
                    || t.get("https").map(|v| v == "1" || v == "true").unwrap_or(false)
                {
                    return Some("https".to_string());
                }
                None
            })
            .unwrap_or_else(|| {
                if port == 7443 {
                    "https".to_string()
                } else {
                    "http".to_string()
                }
            });

        let mut aliases = vec![host_addr.clone(), target.clone()];
        if let Some(ips) = parsed.addrs.get(&target_key) {
            aliases.extend(ips.iter().map(|ip| ip.to_string()));
        }
        // `url` is the host's Tailscale address. Without a `scheme` the LAN port is not served
        // at all, so that address is the only one that works.
        let ts_url = txt
            .and_then(|t| t.get("url"))
            .and_then(|u| url::Url::parse(u).ok());
        if let Some(ts_host) = ts_url.as_ref().and_then(|u| u.host_str()) {
            aliases.push(ts_host.to_string());
            if txt.is_some_and(|t| !t.contains_key("scheme")) {
                host_addr = ts_host.to_string();
                if let Some(url) = &ts_url {
                    proto = url.scheme().to_string();
                    port = url.port_or_known_default().unwrap_or(port);
                }
            }
        }

        let path = txt
            .and_then(|t| t.get("path"))
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty() && p != "/");

        let display_name = txt
            .and_then(|t| t.get("name").or_else(|| t.get("hostname")))
            .filter(|s| !s.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| friendly_instance_name(instance, Some(target)));

        out.push(DiscoveredHost {
            name: display_name,
            host: host_addr,
            hostname: Some(target.clone()),
            port,
            protocol: proto,
            path,
            source: "mdns".to_string(),
            latency_ms: None,
            aliases: collect_aliases(aliases.iter().map(String::as_str)),
            device_id: txt
                .and_then(|t| t.get("id"))
                .map(|id| id.trim().to_string())
                .filter(|id| !id.is_empty()),
        });
    }

    out
}

fn reverse_dns_name(ip: Ipv4Addr) -> String {
    let [a, b, c, d] = ip.octets();
    format!("{d}.{c}.{b}.{a}.in-addr.arpa")
}

/// Asks the machines behind `ips` for their mDNS host name. A computer with both cable and Wi-Fi
/// answers the service query with only some of its addresses; the shared name links the rest.
fn lookup_names_sync(ips: &[Ipv4Addr]) -> HashMap<Ipv4Addr, String> {
    let mut names = HashMap::new();
    let Ok(socket) = UdpSocket::bind("0.0.0.0:0") else {
        return names;
    };
    let _ = socket.set_read_timeout(Some(Duration::from_millis(60)));
    for ip in ips {
        let query = build_mdns_ptr_query(&reverse_dns_name(*ip), true);
        // Directly to the machine and to the group: some systems answer only one of the two.
        let _ = socket.send_to(&query, (*ip, 5353));
        let _ = socket.send_to(&query, MDNS_ADDR);
    }

    let mut buf = [0u8; 4096];
    let deadline = Instant::now() + Duration::from_millis(REVERSE_LOOKUP_MS);
    while names.len() < ips.len() && Instant::now() < deadline {
        let Ok((n, _)) = socket.recv_from(&mut buf) else {
            continue;
        };
        let mut parsed = MdnsParsed::default();
        parse_mdns_packet(&buf[..n], &mut parsed);
        for (key, target) in parsed.ptrs {
            if let Some(ip) = ips.iter().find(|ip| reverse_dns_name(**ip) == key) {
                names.insert(*ip, target);
            }
        }
    }
    names
}

/// Minimal TLS 1.2 ClientHello packet so we can distinguish a real TLS listener from random TCP ports.
fn build_minimal_tls_client_hello() -> Vec<u8> {
    // TLS Record Header: Handshake (0x16), TLS 1.0 (0x0301), length 45
    // Handshake: ClientHello (0x01), length 41, TLS 1.2 (0x0303), 32-byte random,
    // session id len 0, cipher suites len 2 (TLS_RSA_WITH_AES_128_GCM_SHA256 0x009C),
    // compression len 1 (null 0x00), extensions len 0.
    let mut pkt = vec![
        0x16, 0x03, 0x01, 0x00, 0x2D, // Record header
        0x01, 0x00, 0x00, 0x29, // ClientHello header
        0x03, 0x03, // Client version TLS 1.2
    ];
    pkt.extend_from_slice(&[0x42u8; 32]); // Random
    pkt.push(0x00); // Session ID length
    pkt.extend_from_slice(&[0x00, 0x02, 0x00, 0x9C]); // Cipher suites
    pkt.extend_from_slice(&[0x01, 0x00]); // Compression methods
    pkt.extend_from_slice(&[0x00, 0x00]); // Extensions length
    pkt
}

fn classify_http_response(resp_lower: &str) -> ProbeResult {
    if resp_lower.contains("tailremote") || resp_lower.contains("tailrtc") {
        return ProbeResult::HttpTailRemote;
    }
    if resp_lower.contains("sent to https port") || resp_lower.contains("plain http request was sent") {
        return ProbeResult::HttpsConfirmed;
    }
    if resp_lower.starts_with("http/") {
        return ProbeResult::HttpOther;
    }
    ProbeResult::UnknownTcp
}

async fn probe_tailremote_endpoint(ip: String, port: u16, connect_timeout_ms: u64) -> Option<(String, u64)> {
    let addr: SocketAddr = match format!("{ip}:{port}").parse() {
        Ok(a) => a,
        Err(_) => return None,
    };
    let started = Instant::now();
    let mut stream = timeout(Duration::from_millis(connect_timeout_ms), TcpStream::connect(addr))
        .await
        .ok()?
        .ok()?;
    let latency = started.elapsed().as_millis() as u64;

    let req = format!(
        "GET / HTTP/1.1\r\nHost: {ip}:{port}\r\nUser-Agent: TailRemoteClient/0.1\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(req.as_bytes()).await.is_err() {
        return None;
    }

    let mut buf = [0u8; 2048];
    let n = match timeout(Duration::from_millis(PROBE_READ_TIMEOUT_MS), stream.read(&mut buf)).await {
        Ok(Ok(n)) => n,
        _ => 0,
    };

    if n > 0 {
        // TLS Alert (0x15) or ServerHello (0x16) on plain HTTP write means TLS endpoint.
        if (buf[0] == 0x15 || buf[0] == 0x16) && buf.get(1) == Some(&0x03) {
            return Some(("https".to_string(), latency));
        }
        let text = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
        match classify_http_response(&text) {
            ProbeResult::HttpTailRemote => return Some(("http".to_string(), latency)),
            ProbeResult::HttpsConfirmed => return Some(("https".to_string(), latency)),
            ProbeResult::HttpOther => return None,
            ProbeResult::UnknownTcp => {}
        }
    }

    // Fallback: verify TLS handshake cleanly (especially for Tailscale Serve / HTTPS ports like 7443).
    if let Ok(Ok(mut tls_stream)) =
        timeout(Duration::from_millis(connect_timeout_ms), TcpStream::connect(addr)).await
    {
        let hello = build_minimal_tls_client_hello();
        if tls_stream.write_all(&hello).await.is_ok() {
            let mut tls_buf = [0u8; 64];
            if let Ok(Ok(tn)) =
                timeout(Duration::from_millis(PROBE_READ_TIMEOUT_MS), tls_stream.read(&mut tls_buf)).await
            {
                if tn >= 3 && (tls_buf[0] == 0x16 || tls_buf[0] == 0x15) && tls_buf[1] == 0x03 {
                    return Some(("https".to_string(), latency));
                }
            }
        }
    }

    None
}

fn is_private_lan_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 10 || (o[0] == 172 && (16..=31).contains(&o[1])) || (o[0] == 192 && o[1] == 168)
}

/// True for any address of this computer. Connecting a UDP socket sends nothing; the system only
/// picks the source address, which equals the target when the target is this machine.
fn is_own_address(ip: Ipv4Addr) -> bool {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|sock| {
            sock.connect((ip, 9))?;
            sock.local_addr()
        })
        .is_ok_and(|local| local.ip() == IpAddr::V4(ip))
}

fn detect_local_lan_ips() -> Vec<Ipv4Addr> {
    let probe_targets = ["8.8.8.8:80", "192.168.1.1:80", "192.168.0.1:80", "10.0.0.1:80"];
    let mut found = Vec::new();
    let mut seen_subnets = HashSet::new();

    for target in probe_targets {
        let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else {
            continue;
        };
        if sock.connect(target).is_err() {
            continue;
        }
        if let Ok(SocketAddr::V4(local)) = sock.local_addr() {
            let ip = *local.ip();
            if is_private_lan_v4(ip) {
                let o = ip.octets();
                let subnet = (o[0], o[1], o[2]);
                if seen_subnets.insert(subnet) {
                    found.push(ip);
                    if found.len() >= MAX_LAN_SUBNETS {
                        break;
                    }
                }
            }
        }
    }

    found
}

async fn discover_lan_hosts() -> Vec<DiscoveredHost> {
    let local_ips = detect_local_lan_ips();
    if local_ips.is_empty() {
        return Vec::new();
    }

    let mut targets: Vec<(String, u16)> = Vec::new();
    for local_ip in local_ips {
        let o = local_ip.octets();
        for host_octet in 1u8..=254 {
            let addr = Ipv4Addr::new(o[0], o[1], o[2], host_octet);
            if is_own_address(addr) {
                continue;
            }
            let ip = addr.to_string();
            targets.push((ip.clone(), 7444));
            targets.push((ip, 7443));
        }
    }

    let mut discovered = Vec::new();
    for chunk in targets.chunks(64) {
        let mut handles = Vec::with_capacity(chunk.len());
        for (ip, port) in chunk {
            let ip_c = ip.clone();
            let port_c = *port;
            handles.push(tauri::async_runtime::spawn(async move {
                probe_tailremote_endpoint(ip_c.clone(), port_c, LAN_CONNECT_TIMEOUT_MS)
                    .await
                    .map(|(proto, latency)| (ip_c, port_c, proto, latency))
            }));
        }

        for handle in handles {
            if let Ok(Some((ip, port, proto, latency))) = handle.await {
                discovered.push(DiscoveredHost {
                    aliases: vec![ip.clone()],
                    device_id: None,
                    name: ip.clone(),
                    host: ip,
                    hostname: None,
                    port,
                    protocol: proto,
                    path: None,
                    source: "lan".to_string(),
                    latency_ms: Some(latency),
                });
            }
        }
    }

    discovered
}

struct TailscalePeer {
    name: String,
    ip: String,
    aliases: Vec<String>,
}

fn parse_tailscale_peer(peer: &serde_json::Value) -> Option<TailscalePeer> {
    let text = |key: &str| {
        peer.get(key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    if !peer.get("Online").and_then(|v| v.as_bool()).unwrap_or(false) {
        return None;
    }
    let ips: Vec<&str> = peer
        .get("TailscaleIPs")?
        .as_array()?
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    let ip = ips.iter().find(|s| !s.contains(':')).or(ips.first())?.to_string();

    let dns_name = text("DNSName");
    let name = text("HostName")
        .or_else(|| dns_name.and_then(|s| s.split('.').next()))
        .unwrap_or("Tailscale Host")
        .to_string();

    // For a direct connection CurAddr is the peer's real address, which on the same network
    // is exactly the LAN address the subnet scan finds.
    let lan_ip = text("CurAddr")
        .and_then(|s| s.parse::<SocketAddr>().ok())
        .and_then(|addr| match addr.ip() {
            IpAddr::V4(v4) if is_private_lan_v4(v4) => Some(v4.to_string()),
            _ => None,
        });

    let aliases = collect_aliases(ips.iter().copied().chain(dns_name).chain(lan_ip.as_deref()));
    Some(TailscalePeer { name, ip, aliases })
}

fn read_tailscale_peers_sync() -> Vec<TailscalePeer> {
    let mut cmd = std::process::Command::new("tailscale");
    cmd.args(["status", "--json"]);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW

    let Ok(output) = cmd.output() else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&output.stdout) else {
        return Vec::new();
    };
    let Some(peers) = val.get("Peer").and_then(|p| p.as_object()) else {
        return Vec::new();
    };

    peers.values().filter_map(parse_tailscale_peer).collect()
}

async fn discover_tailscale_hosts() -> Vec<DiscoveredHost> {
    let peers = tauri::async_runtime::spawn_blocking(read_tailscale_peers_sync)
        .await
        .unwrap_or_default();
    if peers.is_empty() {
        return Vec::new();
    }

    let mut handles = Vec::new();
    for peer in peers {
        for port in [7443u16, 7444u16] {
            let name_c = peer.name.clone();
            let ip_c = peer.ip.clone();
            let aliases = peer.aliases.clone();
            handles.push(tauri::async_runtime::spawn(async move {
                probe_tailremote_endpoint(ip_c.clone(), port, TAILSCALE_CONNECT_TIMEOUT_MS)
                    .await
                    .map(|(proto, latency)| DiscoveredHost {
                        name: name_c,
                        host: ip_c,
                        hostname: None,
                        port,
                        protocol: proto,
                        path: None,
                        source: "tailscale".to_string(),
                        latency_ms: Some(latency),
                        aliases,
                        device_id: None,
                    })
            }));
        }
    }

    let mut out = Vec::new();
    for handle in handles {
        if let Ok(Some(item)) = handle.await {
            out.push(item);
        }
    }
    out
}

/// Discovers active TailRemote hosts on the local network (mDNS `_tailremote._tcp` + LAN scan)
/// and Tailscale peers if Tailscale CLI is active.
#[tauri::command]
pub async fn discover_hosts() -> Result<Vec<DiscoveredHost>, String> {
    let mdns_handle = tauri::async_runtime::spawn_blocking(discover_mdns_sync);
    let lan_handle = tauri::async_runtime::spawn(discover_lan_hosts());
    let ts_handle = tauri::async_runtime::spawn(discover_tailscale_hosts());

    let mut mdns_hosts = mdns_handle.await.unwrap_or_default();
    // This computer announces itself too.
    mdns_hosts.retain(|d| !d.host.parse().is_ok_and(is_own_address));
    let lan_res = lan_handle.await.unwrap_or_default();
    let ts_res = ts_handle.await.unwrap_or_default();

    // Preference: mDNS (has name/path metadata) > Tailscale > LAN subnet scan.
    let mut list =
        merge_same_devices(mdns_hosts.into_iter().chain(ts_res).chain(lan_res).collect());

    // Entries known only by address may still be a second address of a listed machine.
    let unnamed: Vec<Ipv4Addr> = list
        .iter()
        .filter(|d| d.source == "lan")
        .filter_map(|d| d.host.parse().ok())
        .collect();
    if !unnamed.is_empty() {
        let names = tauri::async_runtime::spawn_blocking(move || lookup_names_sync(&unnamed))
            .await
            .unwrap_or_default();
        for item in list.iter_mut().filter(|d| d.source == "lan") {
            let name = item.host.parse().ok().and_then(|ip| names.get(&ip));
            if let Some(name) = name {
                item.aliases.extend(alias_forms(name));
                item.name = friendly_instance_name("", Some(name));
                item.hostname = Some(name.clone());
            }
        }
        list.sort_by_key(|d| d.source == "lan");
        list = merge_same_devices(list);
    }
    list.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.host.cmp(&b.host))
            .then_with(|| a.port.cmp(&b.port))
    });

    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_parses_mdns_response_records() {
        let query = build_mdns_ptr_query(TAILREMOTE_MDNS_SERVICE, true);
        assert!(query.len() > 12);
        // QCLASS QU bit set
        assert_eq!(&query[query.len() - 4..], &[0x00, 0x0C, 0x80, 0x01]);

        // Craft a minimal mDNS response containing PTR + SRV + TXT + A
        let mut pkt = vec![
            0x00, 0x00, 0x84, 0x00, // Response, Authoritative
            0x00, 0x00, // QDCOUNT 0
            0x00, 0x04, // ANCOUNT 4
            0x00, 0x00, // NSCOUNT 0
            0x00, 0x00, // ARCOUNT 0
        ];

        // 1. PTR: _tailremote._tcp.local. -> Office-PC._tailremote._tcp.local.
        let svc_name = encode_dns_name("_tailremote._tcp.local");
        let inst_name = encode_dns_name("Office-PC._tailremote._tcp.local");
        pkt.extend_from_slice(&svc_name);
        pkt.extend_from_slice(&12u16.to_be_bytes());
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        pkt.extend_from_slice(&(inst_name.len() as u16).to_be_bytes());
        pkt.extend_from_slice(&inst_name);

        // 2. SRV: Office-PC._tailremote._tcp.local. -> port 7444, target office-pc.local.
        let target_name = encode_dns_name("office-pc.local");
        pkt.extend_from_slice(&inst_name);
        pkt.extend_from_slice(&33u16.to_be_bytes());
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        pkt.extend_from_slice(&((6 + target_name.len()) as u16).to_be_bytes());
        pkt.extend_from_slice(&[0, 0, 0, 0]);
        pkt.extend_from_slice(&7444u16.to_be_bytes());
        pkt.extend_from_slice(&target_name);

        // 3. TXT: proto=http
        let txt_entry = b"proto=http";
        pkt.extend_from_slice(&inst_name);
        pkt.extend_from_slice(&16u16.to_be_bytes());
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        pkt.extend_from_slice(&((1 + txt_entry.len()) as u16).to_be_bytes());
        pkt.push(txt_entry.len() as u8);
        pkt.extend_from_slice(txt_entry);

        // 4. A: office-pc.local. -> 192.168.1.50
        pkt.extend_from_slice(&target_name);
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        pkt.extend_from_slice(&4u16.to_be_bytes());
        pkt.extend_from_slice(&[192, 168, 1, 50]);

        let mut parsed = MdnsParsed::default();
        parse_mdns_packet(&pkt, &mut parsed);

        assert_eq!(parsed.ptrs.len(), 1);
        assert_eq!(
            parsed.srvs.get("office-pc._tailremote._tcp.local"),
            Some(&(7444, "office-pc.local".to_string()))
        );
        assert_eq!(
            parsed
                .txts
                .get("office-pc._tailremote._tcp.local")
                .and_then(|m| m.get("proto"))
                .map(String::as_str),
            Some("http")
        );
        assert_eq!(
            parsed.addrs.get("office-pc.local"),
            Some(&vec![IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50))])
        );
    }

    #[test]
    fn classifies_http_probes() {
        assert_eq!(
            classify_http_response("http/1.1 200 ok\r\n\r\n<title>tailremote</title>"),
            ProbeResult::HttpTailRemote
        );
        assert_eq!(
            classify_http_response("http/1.1 400 bad request\r\n\r\nthe plain http request was sent to https port"),
            ProbeResult::HttpsConfirmed
        );
        assert_eq!(
            classify_http_response("http/1.1 200 ok\r\n\r\n<title>router admin</title>"),
            ProbeResult::HttpOther
        );
    }

    fn found(source: &str, host: &str, port: u16, aliases: &[&str]) -> DiscoveredHost {
        DiscoveredHost {
            name: host.to_string(),
            host: host.to_string(),
            hostname: None,
            port,
            protocol: "http".to_string(),
            path: None,
            source: source.to_string(),
            latency_ms: (source != "mdns").then_some(3),
            aliases: collect_aliases(aliases.iter().copied()),
            device_id: None,
        }
    }

    #[test]
    fn shows_one_entry_per_machine() {
        let list = merge_same_devices(vec![
            found("mdns", "192.168.1.5", 7444, &["192.168.1.5", "nuc.local"]),
            found("tailscale", "100.64.0.5", 7443, &["100.64.0.5", "nuc.tail1.ts.net."]),
            found("lan", "192.168.1.5", 7444, &["192.168.1.5"]),
            found("lan", "192.168.1.5", 7443, &["192.168.1.5"]),
            found("lan", "192.168.1.9", 7444, &["192.168.1.9"]),
        ]);
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].source.as_str(), list[0].port), ("mdns", 7444));
        assert_eq!(list[0].latency_ms, Some(3));
        for alias in ["192.168.1.5", "100.64.0.5", "nuc", "nuc.tail1.ts.net"] {
            assert!(list[0].aliases.iter().any(|a| a == alias), "{alias}");
        }
    }

    #[test]
    fn keeps_machines_with_different_device_ids_apart() {
        let mut a = found("mdns", "192.168.1.5", 7444, &["192.168.1.5", "desktop.local"]);
        let mut b = found("mdns", "192.168.1.6", 7444, &["192.168.1.6", "desktop.local"]);
        a.device_id = Some("a".into());
        b.device_id = Some("b".into());
        assert_eq!(merge_same_devices(vec![a, b]).len(), 2);
    }

    #[test]
    fn links_tailscale_peer_to_its_lan_address() {
        let peer = serde_json::json!({
            "Online": true, "HostName": "Office", "DNSName": "office.tail1.ts.net.",
            "TailscaleIPs": ["100.64.0.7", "fd7a::7"], "CurAddr": "192.168.1.7:41641"
        });
        let peer = parse_tailscale_peer(&peer).unwrap();
        assert_eq!(peer.ip, "100.64.0.7");
        assert!(peer.aliases.contains(&"192.168.1.7".to_string()));
        assert!(peer.aliases.contains(&"office".to_string()));
        // Localhost-style names must never link two machines.
        assert!(alias_forms("localhost").is_empty());
    }

    #[test]
    fn recognises_own_addresses() {
        assert!(is_own_address(Ipv4Addr::LOCALHOST));
        assert!(!is_own_address(Ipv4Addr::new(192, 0, 2, 1)));
    }

    #[test]
    fn builds_reverse_lookup_names() {
        assert_eq!(
            reverse_dns_name(Ipv4Addr::new(192, 168, 1, 50)),
            "50.1.168.192.in-addr.arpa"
        );
    }
}
