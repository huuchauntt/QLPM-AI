//! Click-only connection diagnostics for the student installer window:
//! list rooms heard on the LAN, then verify discovery + TCP + room-code
//! authentication step by step in plain Vietnamese, so "installed but not
//! showing on the teacher grid" is diagnosable on the spot.

use qlpm_common::crypto::{ct_eq, hex_encode, random_bytes};
use qlpm_common::discovery::{
    broadcast_targets, decode_room_announcement, derive_room_key, discover_teacher,
    discovery_probe, DiscoveryError, DEFAULT_UDP_DISCOVERY_PORT,
};
use qlpm_common::protocol::{read_frame, write_frame};
use qlpm_common::wire::{agent_proof, teacher_proof, AgentPacket, TeacherPacket};
use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::net::{TcpStream, UdpSocket};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeardRoom {
    pub room_name: String,
    pub teacher_ip: String,
    pub tcp_port: u16,
}

/// Listen briefly for room announcements (and probe actively) so the
/// installer can offer a click-to-select room list.
pub fn discover_rooms(timeout: Duration) -> Vec<HeardRoom> {
    let mut rooms: BTreeMap<String, HeardRoom> = BTreeMap::new();
    let Ok(socket) = UdpSocket::bind(("0.0.0.0", 0)) else {
        return Vec::new();
    };
    let _ = socket.set_broadcast(true);
    let beacon_socket = UdpSocket::bind(("0.0.0.0", DEFAULT_UDP_DISCOVERY_PORT)).ok();
    let targets = broadcast_targets();
    let deadline = Instant::now() + timeout;
    let mut next_probe = Instant::now();
    let mut buf = [0u8; 2048];
    while Instant::now() < deadline {
        if Instant::now() >= next_probe {
            let probe = discovery_probe();
            for target in &targets {
                let _ = socket.send_to(probe.as_bytes(), (*target, DEFAULT_UDP_DISCOVERY_PORT));
            }
            next_probe = Instant::now() + Duration::from_millis(600);
        }
        for sock in std::iter::once(&socket).chain(beacon_socket.iter()) {
            let _ = sock.set_read_timeout(Some(Duration::from_millis(120)));
            if let Ok((n, src)) = sock.recv_from(&mut buf) {
                if let Ok(text) = std::str::from_utf8(&buf[..n]) {
                    if let Some(ann) = decode_room_announcement(text) {
                        rooms.insert(
                            ann.room_name.clone(),
                            HeardRoom {
                                room_name: ann.room_name,
                                teacher_ip: src.ip().to_string(),
                                tcp_port: ann.tcp_port,
                            },
                        );
                    }
                }
            }
        }
    }
    rooms.into_values().collect()
}

/// Resolve the internal room key from what the teacher typed: a chosen
/// room code is derived with the room name; a legacy 64-hex secret pasted
/// from an old config is used directly so old rooms keep working.
pub fn room_key_from_input(room_name: &str, code_input: &str) -> String {
    let code = qlpm_common::discovery::normalize_room_secret(code_input);
    if code.len() == 64 && code.chars().all(|c| c.is_ascii_hexdigit()) {
        code.to_lowercase()
    } else {
        derive_room_key(room_name, &code)
    }
}

pub struct ConnectionCheck {
    pub ok: bool,
    pub lines: Vec<String>,
    pub teacher_ip: Option<String>,
    pub teacher_addr: Option<String>,
}

/// Full step-by-step diagnostic check. This uses a throwaway DIAG identity:
/// passing proves network + room code only, never that the installed
/// MayTram agent is running or visible on the teacher grid.
pub fn check_connection_detailed(room_name: &str, code_input: &str) -> ConnectionCheck {
    let (ok, lines, teacher_ip, teacher_addr) = check_connection_inner(room_name, code_input);
    ConnectionCheck { ok, lines, teacher_ip, teacher_addr }
}

pub fn check_connection(room_name: &str, code_input: &str) -> (bool, Vec<String>) {
    let check = check_connection_detailed(room_name, code_input);
    (check.ok, check.lines)
}

fn check_connection_inner(room_name: &str, code_input: &str) -> (bool, Vec<String>, Option<String>, Option<String>) {
    let mut lines: Vec<String> = Vec::new();
    let room_name = if room_name.trim().is_empty() {
        "Phòng Tin học"
    } else {
        room_name.trim()
    };
    let key = room_key_from_input(room_name, code_input);
    lines.push(format!("Đang kiểm tra kết nối tới phòng \"{room_name}\"..."));

    let mut seen: HashSet<String> = HashSet::new();
    let (ip, port, _label) = match discover_teacher(
        &key,
        DEFAULT_UDP_DISCOVERY_PORT,
        Duration::from_secs(6),
        &mut seen,
    ) {
        Ok(found) => {
            lines.push(format!(
                "✓ Bước 1: Đã dò thấy máy giáo viên tại {}:{} và mã phòng khớp.",
                found.0, found.1
            ));
            found
        }
        Err(DiscoveryError::WrongRoomCode { teacher_ip }) => {
            lines.push(format!(
                "✗ Bước 1: Nghe thấy máy giáo viên ({teacher_ip}) nhưng mã phòng chưa khớp."
            ));
            lines.push(
                "Cách sửa: kiểm tra lại tên phòng đã chọn và mã phòng do thầy đặt trên máy giáo viên. Nếu máy giáo viên vừa đổi mã phòng, máy học sinh phải cài lại bằng mã mới."
                    .to_string(),
            );
            return (false, lines, None, None);
        }
        Err(DiscoveryError::NoTeacher) => {
            lines.push("✗ Bước 1: Không nghe thấy máy giáo viên trong mạng LAN.".to_string());
            lines.push(
                "Cách sửa: mở QLPM_AI_Server.exe trên máy giáo viên (bấm Yes nếu Windows hỏi quyền tường lửa), kiểm tra hai máy cùng Wi-Fi/mạng LAN, tắt VPN nếu đang bật, rồi bấm Kiểm tra kết nối lại."
                    .to_string(),
            );
            return (false, lines, None, None);
        }
        Err(DiscoveryError::Other(e)) => {
            lines.push(format!("✗ Bước 1: {e}"));
            return (false, lines, None, None);
        }
    };

    let addr = format!("{ip}:{port}");
    let mut stream = match TcpStream::connect_timeout(
        &addr.parse().unwrap_or_else(|_| "127.0.0.1:45450".parse().unwrap()),
        Duration::from_secs(5),
    ) {
        Ok(s) => {
            lines.push("✓ Bước 2: Đã mở được kết nối điều khiển tới máy giáo viên.".to_string());
            s
        }
        Err(e) => {
            lines.push(format!(
                "✗ Bước 2: Dò thấy máy giáo viên nhưng không kết nối được cổng điều khiển ({e})."
            ));
            lines.push(
                "Cách sửa: trên máy giáo viên, chạy lại QLPM_AI_Server.exe và bấm Yes khi Windows hỏi quyền tường lửa; kiểm tra mạng đang là cùng một mạng LAN."
                    .to_string(),
            );
            return (false, lines, Some(ip.clone()), Some(addr.clone()));
        }
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let challenge = match read_frame(&mut stream).ok().and_then(|f| TeacherPacket::decode(&f).ok()) {
        Some(TeacherPacket::Challenge { server_nonce }) => server_nonce,
        _ => {
            lines.push("✗ Bước 3: Máy giáo viên không gửi thử thách xác thực.".to_string());
            return (false, lines, Some(ip.clone()), Some(addr.clone()));
        }
    };
    let machine_id = format!("DIAG-{}", &hex_encode(&random_bytes(4))[..8]);
    let agent_nonce = hex_encode(&random_bytes(16));
    let proof = agent_proof(&key, &agent_nonce, &challenge, &machine_id);
    let hello = AgentPacket::Hello {
        machine_id: machine_id.clone(),
        hostname: "KiemTraKetNoi".to_string(),
        student_name: String::new(),
        mac_address: "AA:BB:CC:DD:EE:FF".to_string(),
        agent_nonce: agent_nonce.clone(),
        proof,
    };
    if write_frame(&mut stream, &hello.encode()).is_err() || stream.flush().is_err() {
        lines.push("✗ Bước 3: Không gửi được xác thực mã phòng.".to_string());
        return (false, lines, Some(ip.clone()), Some(addr.clone()));
    }
    match read_frame(&mut stream).ok().and_then(|f| TeacherPacket::decode(&f).ok()) {
        Some(TeacherPacket::Welcome {
            accepted,
            message,
            server_nonce,
            proof,
            ..
        }) => {
            let expected = teacher_proof(&key, &agent_nonce, &server_nonce, &machine_id);
            if accepted && ct_eq(proof.as_bytes(), expected.as_bytes()) {
                lines.push("✓ Bước 3: Xác thực mã phòng thành công.".to_string());
                lines.push(
                    "Kết luận chẩn đoán: mạng và mã phòng đạt. Đây là kết nối kiểm tra của bộ cài, chưa phải agent MayTram thật; bấm Cài đặt để bộ cài cập nhật cấu hình và chờ agent thật hiện trên giao diện máy giáo viên."
                        .to_string(),
                );
                (true, lines, Some(ip.clone()), Some(addr.clone()))
            } else {
                lines.push(format!("✗ Bước 3: Máy giáo viên từ chối: {message}"));
                (false, lines, Some(ip.clone()), Some(addr.clone()))
            }
        }
        _ => {
            lines.push(
                "✗ Bước 3: Máy giáo viên không trả lời xác thực (mã phòng có thể chưa đúng)."
                    .to_string(),
            );
            (false, lines, Some(ip.clone()), Some(addr.clone()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_hex_secret_used_directly_chosen_code_derived() {
        let legacy = "a".repeat(64);
        assert_eq!(room_key_from_input("Phòng Tin học 1", &legacy), legacy);
        let derived = room_key_from_input("Phòng Tin học 1", "phongtin1-2026");
        assert_eq!(derived.len(), 64);
        assert_ne!(derived, "phongtin1-2026");
        // Same name+code derives the same key on teacher and student.
        assert_eq!(derived, derive_room_key("Phòng Tin học 1", "phongtin1-2026"));
        // Different room name or code derives a different key.
        assert_ne!(derived, derive_room_key("Phòng Tin học 2", "phongtin1-2026"));
        assert_ne!(derived, derive_room_key("Phòng Tin học 1", "phongtin1-2027"));
    }
}
