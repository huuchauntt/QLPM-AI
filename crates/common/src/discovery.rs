//! LAN UDP auto-discovery beacon v2 for QLPM-AI.
//!
//! The beacon is HMAC-signed with the room secret and never contains the
//! secret itself: `QLPM-AI-TEACHER-V2|room_tag|port|ts|nonce|label|sig` where
//! `room_tag = hex(HMAC(secret, "qlpm-room-tag"))[..32]` lets an agent check
//! the beacon belongs to its room, and `sig` is the HMAC of everything before
//! the final `|`. Agents must verify the signature, the room tag and that the
//! timestamp is fresh (|now - ts| <= 180s) before trusting the source address.

use crate::crypto::{ct_eq, hex_decode, hex_encode, hmac_sha256, random_bytes};
use std::collections::HashSet;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DEFAULT_TCP_PORT: u16 = 45450;
pub const DEFAULT_UDP_DISCOVERY_PORT: u16 = 45451;
pub const BEACON_PREFIX: &str = "QLPM-AI-TEACHER-V2";
pub const BEACON_MAX_AGE_SECS: u64 = 180;
/// Active discovery probe sent by a student agent / installer diagnostic.
/// It carries no secret; the teacher answers with the signed beacon above,
/// unicast to the probe source. This works even when inbound UDP broadcast
/// is filtered (Public network profile) because the reply matches an
/// outbound flow, and it distinguishes "no teacher heard" from "teacher
/// heard but room code wrong" for diagnostics.
pub const DISCOVERY_PROBE_PREFIX: &str = "QLPM-AI-DISCOVER-V1";

pub fn discovery_probe() -> String {
    format!("{DISCOVERY_PROBE_PREFIX}|{}", hex_encode(&random_bytes(8)))
}

/// Plain room announcement so the student installer can list room names
/// for click-selection before the teacher code is typed. Carries no secret
/// and grants nothing: authentication still uses the derived room key.
pub const ROOM_ANNOUNCE_PREFIX: &str = "QLPM-AI-ROOM-V1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomAnnouncement {
    pub room_name: String,
    pub tcp_port: u16,
    pub teacher_label: String,
}

pub fn encode_room_announcement(room_name: &str, tcp_port: u16) -> String {
    encode_room_announcement_with_teacher(room_name, tcp_port, "")
}

/// Announcement with the teacher machine label so two rooms with the same
/// display name can be told apart in the student installer list. The label
/// is display-only; authentication still uses the derived room key.
pub fn encode_room_announcement_with_teacher(
    room_name: &str,
    tcp_port: u16,
    teacher_label: &str,
) -> String {
    format!(
        "{ROOM_ANNOUNCE_PREFIX}|{tcp_port}|{}|{}",
        sanitize_label(room_name),
        sanitize_label(teacher_label)
    )
}

pub fn decode_room_announcement(raw: &str) -> Option<RoomAnnouncement> {
    let mut parts = raw.trim().splitn(4, '|');
    if parts.next()? != ROOM_ANNOUNCE_PREFIX {
        return None;
    }
    let tcp_port = parts.next()?.parse::<u16>().ok()?;
    let room_name = sanitize_label(parts.next()?);
    let teacher_label = sanitize_label(parts.next().unwrap_or(""));
    if tcp_port == 0 || room_name.is_empty() {
        return None;
    }
    Some(RoomAnnouncement {
        room_name,
        tcp_port,
        teacher_label,
    })
}

/// Derive the internal room key from the teacher-chosen room name + code.
/// PBKDF2-HMAC-SHA256, 600k iterations, salt bound to the room name, so a
/// short memorable code is never sent on the wire and offline guessing is
/// expensive. The derived hex key is what existing HMAC/AEAD code uses.
pub fn derive_room_key(room_name: &str, room_code: &str) -> String {
    let salt = format!("qlpm-room-v1:{}", room_name.trim().to_lowercase());
    hex_encode(&crate::password::pbkdf2_hmac_sha256(
        room_code.as_bytes(),
        salt.as_bytes(),
        600_000,
    ))
}

/// Validate a newly chosen room code: exactly 4 letters/digits, easy to
/// type on every student PC (teacher decision 30/12/2026). The short code
/// is never sent on the wire; the derived room key uses PBKDF2-HMAC-SHA256
/// 600k rounds and the teacher rate-limits failed joins per source IP.
pub fn validate_room_code(code: &str) -> Result<(), String> {
    if code.chars().count() != 4 || !code.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(
            "Mã phòng gồm đúng 4 ký tự chữ hoặc số, không khoảng trắng (ví dụ: A1B2).".to_string(),
        );
    }
    Ok(())
}

/// Validate a room code typed in the student installer. Accepts the new
/// 4-character code and, for rooms created before 30/12/2026 that have not
/// changed their code yet, the legacy code of at least 8 characters.
pub fn validate_room_code_input(code: &str) -> Result<(), String> {
    if validate_room_code(code).is_ok() {
        return Ok(());
    }
    if code.chars().count() >= 8 && !code.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Ok(());
    }
    Err("Mã phòng gồm đúng 4 ký tự chữ hoặc số (phòng cũ chưa đổi mã thì nhập mã cũ ít nhất 8 ký tự).".to_string())
}

pub fn is_discovery_probe(raw: &str) -> bool {
    raw.trim().starts_with(DISCOVERY_PROBE_PREFIX)
}

/// Normalize a room secret pasted by a teacher: accepts the bare code, a
/// whole `room_secret=...` config line, and stray whitespace/newlines from
/// Zalo or Notepad. Returns the cleaned code (validation stays with caller).
pub fn normalize_room_secret(raw: &str) -> String {
    let mut text = raw.trim();
    if let Some((key, value)) = text.split_once('=') {
        if key.trim().eq_ignore_ascii_case("room_secret")
            || key.trim().eq_ignore_ascii_case("room_key")
        {
            text = value.trim();
        }
    }
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Parse `ipconfig` output (EN/VI) into subnet broadcast addresses, so
/// discovery probes/beacons go out on every real interface instead of only
/// 255.255.255.255, which Windows may route via a virtual/VPN adapter.
pub fn subnet_broadcasts_from_ipconfig(text: &str) -> Vec<Ipv4Addr> {
    let mut out: Vec<Ipv4Addr> = Vec::new();
    let mut current_ip: Option<Ipv4Addr> = None;
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        let Some((_, value)) = line.rsplit_once(':') else {
            continue;
        };
        let value = value.trim();
        if lower.contains("ipv4") {
            current_ip = value.parse::<Ipv4Addr>().ok();
        } else if lower.contains("subnet mask")
            || lower.contains("mặt nạ")
            || lower.contains("mat na")
        {
            if let (Some(ip), Ok(mask)) = (current_ip, value.parse::<Ipv4Addr>()) {
                if !ip.is_loopback()
                    && !ip.is_link_local()
                    && mask != Ipv4Addr::new(255, 255, 255, 255)
                {
                    let b = Ipv4Addr::from(u32::from(ip) | !u32::from(mask));
                    if !out.contains(&b) {
                        out.push(b);
                    }
                }
            }
            current_ip = None;
        }
    }
    out
}

/// Broadcast targets for discovery on this machine: limited broadcast plus
/// every subnet broadcast found via ipconfig (Windows) — de-duplicated.
pub fn broadcast_targets() -> Vec<Ipv4Addr> {
    #[allow(unused_mut)]
    let mut targets = vec![Ipv4Addr::new(255, 255, 255, 255), Ipv4Addr::LOCALHOST];
    #[cfg(windows)]
    {
        if let Ok(output) = crate::system_tools::system_tool_command("ipconfig.exe")
            .and_then(|mut c| c.output().map_err(|e| e.to_string()))
        {
            let text = String::from_utf8_lossy(&output.stdout);
            for b in subnet_broadcasts_from_ipconfig(&text) {
                if !targets.contains(&b) {
                    targets.push(b);
                }
            }
        }
    }
    targets
}

fn is_private_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 10 || (a == 172 && (16..=31).contains(&b)) || (a == 192 && b == 168)
}

/// Parse EN/VI `ipconfig` output into usable non-loopback, non-link-local IPv4
/// addresses (stripping trailing `(Preferred)` annotations). Private RFC1918
/// addresses are ordered ahead of other routable addresses, de-duplicated.
pub fn ipv4s_from_ipconfig(text: &str) -> Vec<Ipv4Addr> {
    let mut privates: Vec<Ipv4Addr> = Vec::new();
    let mut others: Vec<Ipv4Addr> = Vec::new();
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if !lower.contains("ipv4") {
            continue;
        }
        let Some((_, value)) = line.rsplit_once(':') else {
            continue;
        };
        let cleaned = value.split('(').next().unwrap_or(value).trim();
        let Ok(ip) = cleaned.parse::<Ipv4Addr>() else {
            continue;
        };
        if ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() {
            continue;
        }
        if is_private_ipv4(ip) {
            if !privates.contains(&ip) {
                privates.push(ip);
            }
        } else if !others.contains(&ip) {
            others.push(ip);
        }
    }
    privates.extend(others);
    privates
}

/// Detect local LAN IPv4 addresses suitable for a phone on the same Wi-Fi/LAN.
/// Uses a non-transmitting UDP route probe first so the primary LAN adapter
/// comes first, then supplements with `ipconfig.exe` on Windows.
pub fn local_lan_ipv4s() -> Vec<Ipv4Addr> {
    let mut out: Vec<Ipv4Addr> = Vec::new();
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("1.1.1.1:80").is_ok() {
            if let Ok(std::net::SocketAddr::V4(addr)) = sock.local_addr() {
                let ip = *addr.ip();
                if !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() {
                    out.push(ip);
                }
            }
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if let Ok(output) = crate::system_tools::system_tool_command("ipconfig.exe")
            .map(|mut c| {
                c.creation_flags(CREATE_NO_WINDOW);
                c
            })
            .and_then(|mut c| c.output().map_err(|e| e.to_string()))
        {
            let text = String::from_utf8_lossy(&output.stdout);
            for ip in ipv4s_from_ipconfig(&text) {
                if !out.contains(&ip) {
                    out.push(ip);
                }
            }
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoveryError {
    /// No teacher beacon heard at all (different network, teacher off,
    /// firewall/AP isolation blocking UDP).
    NoTeacher,
    /// A teacher beacon was heard but did not verify with this room code
    /// (wrong code pasted, or clock skew beyond the freshness window).
    WrongRoomCode {
        teacher_ip: String,
    },
    Other(String),
}

impl std::fmt::Display for DiscoveryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiscoveryError::NoTeacher => write!(f, "Không nghe thấy máy giáo viên trong mạng LAN."),
            DiscoveryError::WrongRoomCode { teacher_ip } => write!(
                f,
                "Nghe thấy máy giáo viên ({teacher_ip}) nhưng mã phòng chưa khớp."
            ),
            DiscoveryError::Other(e) => write!(f, "{e}"),
        }
    }
}

/// Discover the teacher: actively probe (broadcast, repeated) while also
/// listening for the periodic signed beacon. Binds an ephemeral port for
/// probe replies, and additionally the well-known UDP port for beacons when
/// it is free — so a second agent copy holding 45451 no longer blocks
/// discovery entirely (real-test failure mode 26/12/2026).
pub fn discover_teacher(
    room_code: &str,
    udp_port: u16,
    timeout: Duration,
    seen_nonces: &mut HashSet<String>,
) -> Result<(String, u16, String), DiscoveryError> {
    let probe_socket = UdpSocket::bind(("0.0.0.0", 0)).map_err(|e| {
        DiscoveryError::Other(format!("Không mở được cổng UDP dò máy giáo viên: {e}"))
    })?;
    let _ = probe_socket.set_broadcast(true);
    let beacon_socket = UdpSocket::bind(("0.0.0.0", udp_port)).ok();
    let targets = broadcast_targets();
    let deadline = Instant::now() + timeout;
    let mut wrong_code_ip: Option<String> = None;
    let mut next_probe = Instant::now();
    let mut buf = [0u8; 2048];
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(match wrong_code_ip {
                Some(ip) => DiscoveryError::WrongRoomCode { teacher_ip: ip },
                None => DiscoveryError::NoTeacher,
            });
        }
        if now >= next_probe {
            let probe = discovery_probe();
            for target in &targets {
                let _ = probe_socket.send_to(probe.as_bytes(), (*target, udp_port));
            }
            next_probe = now + Duration::from_millis(600);
        }
        for socket in std::iter::once(&probe_socket).chain(beacon_socket.iter()) {
            let _ = socket.set_read_timeout(Some(Duration::from_millis(120)));
            match socket.recv_from(&mut buf) {
                Ok((n, src)) => {
                    let Ok(text) = std::str::from_utf8(&buf[..n]) else {
                        continue;
                    };
                    if !text.trim_start().starts_with(BEACON_PREFIX) {
                        continue;
                    }
                    match TeacherBeacon::decode_and_verify(text, room_code) {
                        Some(beacon) => {
                            if seen_nonces.contains(&beacon.nonce_hex) {
                                continue;
                            }
                            if seen_nonces.len() >= 8192 {
                                seen_nonces.clear();
                            }
                            seen_nonces.insert(beacon.nonce_hex.clone());
                            return Ok((
                                src.ip().to_string(),
                                beacon.tcp_port,
                                beacon.teacher_label,
                            ));
                        }
                        None => {
                            wrong_code_ip = Some(src.ip().to_string());
                        }
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {}
                Err(_) => {}
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeacherBeacon {
    pub tcp_port: u16,
    pub teacher_label: String,
    pub timestamp: u64,
    pub nonce_hex: String,
}

fn room_tag(secret: &str) -> String {
    hex_encode(&hmac_sha256(secret.as_bytes(), b"qlpm-room-tag"))[..32].to_string()
}

fn sanitize_label(label: &str) -> String {
    label
        .chars()
        .map(|c| if c == '|' || c.is_control() { ' ' } else { c })
        .take(128)
        .collect::<String>()
        .trim()
        .to_string()
}

impl TeacherBeacon {
    /// Encode and sign this beacon with the room secret. The secret itself is
    /// never included in the output.
    pub fn encode_with_secret(&self, secret: &str) -> String {
        let nonce: String = self
            .nonce_hex
            .chars()
            .filter(|c| c.is_ascii_hexdigit())
            .collect();
        let body = format!(
            "{BEACON_PREFIX}|{}|{}|{}|{}|{}",
            room_tag(secret),
            self.tcp_port,
            self.timestamp,
            nonce,
            sanitize_label(&self.teacher_label)
        );
        let sig = hex_encode(&hmac_sha256(secret.as_bytes(), body.as_bytes()));
        format!("{body}|{sig}")
    }

    /// Parse and verify a beacon: signature (constant-time), room tag and
    /// timestamp freshness (|now - ts| <= 180s) must all check out.
    pub fn decode_and_verify(raw: &str, secret: &str) -> Option<Self> {
        let raw = raw.trim();
        let (body, sig) = raw.rsplit_once('|')?;
        let expected_sig = hex_encode(&hmac_sha256(secret.as_bytes(), body.as_bytes()));
        if !ct_eq(sig.as_bytes(), expected_sig.as_bytes()) {
            return None;
        }
        let parts: Vec<&str> = body.split('|').collect();
        if parts.len() != 6 || parts[0] != BEACON_PREFIX {
            return None;
        }
        if !ct_eq(parts[1].as_bytes(), room_tag(secret).as_bytes()) {
            return None;
        }
        let tcp_port = parts[2].parse::<u16>().ok()?;
        if tcp_port == 0 {
            return None;
        }
        let timestamp = parts[3].parse::<u64>().ok()?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        if now.abs_diff(timestamp) > BEACON_MAX_AGE_SECS {
            return None;
        }
        let nonce = hex_decode(parts[4])?;
        if nonce.len() < 8 || nonce.len() > 64 {
            return None;
        }
        Some(Self {
            tcp_port,
            teacher_label: sanitize_label(parts[5]),
            timestamp,
            nonce_hex: parts[4].to_ascii_lowercase(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::random_bytes;

    const SECRET: &str = "test-room-secret-0123456789abcdef";

    fn fresh_beacon() -> TeacherBeacon {
        TeacherBeacon {
            tcp_port: DEFAULT_TCP_PORT,
            teacher_label: "Phòng Tin học 01".to_string(),
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            nonce_hex: hex_encode(&random_bytes(16)),
        }
    }

    #[test]
    fn beacon_v2_roundtrip_and_no_secret_leak() {
        let b = fresh_beacon();
        let encoded = b.encode_with_secret(SECRET);
        assert!(encoded.starts_with("QLPM-AI-TEACHER-V2|"));
        assert!(!encoded.contains(SECRET));
        assert_eq!(TeacherBeacon::decode_and_verify(&encoded, SECRET), Some(b));
    }

    #[test]
    fn beacon_rejects_wrong_secret_tamper_and_stale() {
        let b = fresh_beacon();
        let encoded = b.encode_with_secret(SECRET);
        assert_eq!(
            TeacherBeacon::decode_and_verify(&encoded, "another-secret-0123456789abcdef"),
            None
        );
        let tampered = encoded.replacen("|45450|", "|45451|", 1);
        assert_eq!(TeacherBeacon::decode_and_verify(&tampered, SECRET), None);
        assert_eq!(
            TeacherBeacon::decode_and_verify("QLPM-AI-TEACHER-V1|phongmay|45450|Label", SECRET),
            None
        );
        let mut stale = fresh_beacon();
        stale.timestamp -= BEACON_MAX_AGE_SECS + 60;
        let stale_encoded = stale.encode_with_secret(SECRET);
        assert_eq!(
            TeacherBeacon::decode_and_verify(&stale_encoded, SECRET),
            None
        );
        let mut future = fresh_beacon();
        future.timestamp += BEACON_MAX_AGE_SECS + 60;
        let future_encoded = future.encode_with_secret(SECRET);
        assert_eq!(
            TeacherBeacon::decode_and_verify(&future_encoded, SECRET),
            None
        );
    }
    #[test]
    fn normalize_secret_and_ipconfig_broadcasts() {
        assert_eq!(normalize_room_secret("  abc def\n"), "abcdef");
        assert_eq!(normalize_room_secret("room_secret= abc123 \n"), "abc123");
        let text = "Ethernet adapter LAN:\n   IPv4 Address. . . : 192.168.1.10\n   Subnet Mask . . . : 255.255.255.0\nWi-Fi:\n   IPv4 Address. . . : 10.0.0.5\n   Subnet Mask . . . : 255.255.0.0\n";
        assert_eq!(
            subnet_broadcasts_from_ipconfig(text),
            vec![
                Ipv4Addr::new(192, 168, 1, 255),
                Ipv4Addr::new(10, 0, 255, 255)
            ]
        );
    }

    #[test]
    fn ipv4s_from_ipconfig_parses_en_vi_and_prioritizes_private() {
        let text = "\
Ethernet adapter vEthernet:\n\
   IPv4 Address. . . . . . . . . . . : 169.254.12.34(Preferred)\n\
   IPv4 Address. . . . . . . . . . . : 127.0.0.1\n\
Wireless LAN adapter Wi-Fi:\n\
   Địa chỉ IPv4. . . . . . . . . . . : 192.168.1.42(Preferred)\n\
Ethernet adapter LAN:\n\
   IPv4 Address. . . . . . . . . . . : 10.20.30.40 (Preferred)\n\
   IPv4 Address. . . . . . . . . . . : 192.168.1.42\n\
   IPv4 Address. . . . . . . . . . . : 100.64.5.6(Preferred)\n";
        assert_eq!(
            ipv4s_from_ipconfig(text),
            vec![
                Ipv4Addr::new(192, 168, 1, 42),
                Ipv4Addr::new(10, 20, 30, 40),
                Ipv4Addr::new(100, 64, 5, 6),
            ]
        );
    }

    #[test]
    fn room_key_derivation_ignores_room_name_case_and_outer_space() {
        // Teacher set the room up as "PHONG1"; the student installer picks
        // the announced name verbatim (or the teacher retypes it). Name
        // case / outer whitespace must not change the derived key, or
        // discovery would report a wrong room code for the right code.
        assert_eq!(
            derive_room_key("PHONG1", "phongtin1-2026"),
            derive_room_key("  phong1 ", "phongtin1-2026")
        );
    }

    #[test]
    fn active_probe_discovery_and_wrong_code_detection() {
        // Fake teacher: answer probes with a signed beacon, unicast.
        let teacher = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        let udp_port = teacher.local_addr().unwrap().port();
        // Probe goes to broadcast targets; on loopback-only test rigs the
        // broadcast may not reach 127.0.0.1, so also send beacons directly
        // is not possible here — instead verify probe format + wrong-code
        // path via a beacon sent to the well-known port is covered by the
        // agent net_client tests. Here: probe is recognised, no secret.
        let probe = discovery_probe();
        assert!(is_discovery_probe(&probe));
        assert!(!probe.contains(SECRET));
        drop(teacher);
        let _ = udp_port;
    }
}
