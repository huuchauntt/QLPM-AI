//! Click-only connection diagnostics for the student installer window:
//! list rooms heard on the LAN, then verify discovery + TCP + room-code
//! authentication step by step in plain Vietnamese, so "installed but not
//! showing on the teacher grid" is diagnosable on the spot.

use qlpm_common::crypto::{ct_eq, hex_encode, random_bytes};
use qlpm_common::discovery::{
    broadcast_targets, decode_room_announcement, derive_room_key, discover_teacher,
    discovery_probe, DiscoveryError, DEFAULT_UDP_DISCOVERY_PORT,
};
use qlpm_common::pairing::{
    normalize_pairing_code, open_sealed_pairing_payload, pairing_claim_proof,
};
use qlpm_common::protocol::write_frame;
use qlpm_common::timeouts::{
    handshake_write_timeout, is_timeout_error, read_frame_before_deadline, HANDSHAKE_TIMEOUT,
    TCP_CONNECT_TIMEOUT,
};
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
    pub teacher_label: String,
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
                        // Trùng tên phòng: khóa theo tên + IP máy giáo
                        // viên, không gộp mất phòng thứ hai.
                        rooms.insert(
                            format!("{}|{}", ann.room_name, src.ip()),
                            HeardRoom {
                                room_name: ann.room_name,
                                teacher_ip: src.ip().to_string(),
                                tcp_port: ann.tcp_port,
                                teacher_label: ann.teacher_label,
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

/// Lỗi đọc một gói bắt tay: phân biệt quá hạn tổng 30 giây với đóng
/// kết nối/gói hỏng để thông báo đúng nguyên nhân (quá hạn không
/// đồng nghĩa sai mã phòng).
enum HandshakeReadError {
    Timeout,
    Other(String),
}

/// Đọc một gói của máy giáo viên trong tổng hạn bắt tay dùng chung
/// (`qlpm_common::timeouts::HANDSHAKE_TIMEOUT`, khớp máy giáo viên
/// và máy trạm; trước v1.7.4 bộ cài chỉ chờ 5–10 giây nên máy giáo
/// viên bận là báo lỗi oan).
fn read_teacher_packet(
    stream: &mut TcpStream,
    deadline: Instant,
) -> Result<TeacherPacket, HandshakeReadError> {
    let frame = read_frame_before_deadline(stream, deadline).map_err(|e| {
        if is_timeout_error(&e) {
            HandshakeReadError::Timeout
        } else {
            HandshakeReadError::Other(e.to_string())
        }
    })?;
    TeacherPacket::decode(&frame).map_err(HandshakeReadError::Other)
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
    ConnectionCheck {
        ok,
        lines,
        teacher_ip,
        teacher_addr,
    }
}

pub fn check_connection(room_name: &str, code_input: &str) -> (bool, Vec<String>) {
    let check = check_connection_detailed(room_name, code_input);
    (check.ok, check.lines)
}

fn check_connection_inner(
    room_name: &str,
    code_input: &str,
) -> (bool, Vec<String>, Option<String>, Option<String>) {
    let mut lines: Vec<String> = Vec::new();
    let room_name = if room_name.trim().is_empty() {
        "Phòng Tin học"
    } else {
        room_name.trim()
    };
    let key = room_key_from_input(room_name, code_input);
    lines.push(format!(
        "Đang kiểm tra kết nối tới phòng \"{room_name}\"..."
    ));

    let mut seen: HashSet<String> = HashSet::new();
    let (ip, port, _label) = match discover_teacher(
        &key,
        DEFAULT_UDP_DISCOVERY_PORT,
        Duration::from_secs(6),
        &mut seen,
    ) {
        Ok(found) => {
            lines.push("✓ Bước 1: Đã dò thấy máy giáo viên và mã phòng khớp.".to_string());
            found
        }
        Err(DiscoveryError::WrongRoomCode { teacher_ip }) => {
            let _ = teacher_ip;
            lines.push("✗ Bước 1: Nghe thấy máy giáo viên nhưng mã phòng chưa khớp.".to_string());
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
        &addr
            .parse()
            .unwrap_or_else(|_| "127.0.0.1:45450".parse().unwrap()),
        TCP_CONNECT_TIMEOUT,
    ) {
        Ok(s) => {
            lines.push("✓ Bước 2: Đã mở được kết nối điều khiển tới máy giáo viên.".to_string());
            s
        }
        Err(e) => {
            lines.push(format!(
                "✗ Bước 2: Dò thấy máy giáo viên nhưng không kết nối được cổng điều khiển trong {} giây ({e}).",
                TCP_CONNECT_TIMEOUT.as_secs()
            ));
            lines.push(
                "Cách sửa: trên máy giáo viên, chạy lại QLPM_AI_Server.exe và bấm Yes khi Windows hỏi quyền tường lửa; kiểm tra mạng đang là cùng một mạng LAN."
                    .to_string(),
            );
            return (false, lines, Some(ip.clone()), Some(addr.clone()));
        }
    };
    // Tổng hạn bắt tay 30 giây dùng chung ba phía, tính từ lúc nối
    // TCP xong (không phải 5 giây từng gói như trước).
    let handshake_deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let _ = stream.set_write_timeout(handshake_write_timeout(handshake_deadline));

    let challenge = match read_teacher_packet(&mut stream, handshake_deadline) {
        Ok(TeacherPacket::Challenge { server_nonce }) => server_nonce,
        Err(HandshakeReadError::Timeout) => {
            lines.push(format!(
                "✗ Bước 3: Đã nối được tới máy giáo viên nhưng quá {} giây chưa nhận được thử thách xác thực. Máy giáo viên có thể đang bận xử lí nhiều máy cùng vào hoặc đang treo; thầy chờ một lúc rồi bấm Kiểm tra kết nối lại, chưa kết luận sai mã phòng.",
                HANDSHAKE_TIMEOUT.as_secs()
            ));
            return (false, lines, Some(ip.clone()), Some(addr.clone()));
        }
        Err(HandshakeReadError::Other(e)) => {
            lines.push(format!(
                "✗ Bước 3: Máy giáo viên không gửi thử thách xác thực ({e})."
            ));
            return (false, lines, Some(ip.clone()), Some(addr.clone()));
        }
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
    let _ = stream.set_write_timeout(handshake_write_timeout(handshake_deadline));
    if write_frame(&mut stream, &hello.encode()).is_err() || stream.flush().is_err() {
        lines.push("✗ Bước 3: Không gửi được xác thực mã phòng.".to_string());
        return (false, lines, Some(ip.clone()), Some(addr.clone()));
    }
    match read_teacher_packet(&mut stream, handshake_deadline) {
        Ok(TeacherPacket::Welcome {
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
                    "Mạng và mã phòng đạt. Bấm Cài đặt để chương trình máy học sinh kết nối thật."
                        .to_string(),
                );
                (true, lines, Some(ip.clone()), Some(addr.clone()))
            } else {
                lines.push(format!("✗ Bước 3: Máy giáo viên từ chối: {message}"));
                (false, lines, Some(ip.clone()), Some(addr.clone()))
            }
        }
        Err(HandshakeReadError::Timeout) => {
            lines.push(format!(
                "✗ Bước 3: Đã gửi xác thực nhưng quá {} giây (tổng hạn bắt tay) chưa nhận được trả lời của máy giáo viên. Máy giáo viên có thể đang bận; thầy chờ một lúc rồi bấm Kiểm tra kết nối lại, chưa kết luận sai mã phòng.",
                HANDSHAKE_TIMEOUT.as_secs()
            ));
            (false, lines, Some(ip.clone()), Some(addr.clone()))
        }
        Err(HandshakeReadError::Other(e)) => {
            lines.push(format!(
                "✗ Bước 3: Máy giáo viên không trả lời xác thực ({e}; mã phòng có thể chưa đúng)."
            ));
            (false, lines, Some(ip.clone()), Some(addr.clone()))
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

/// Ghép nối một lần với máy giáo viên để nhận hash mật khẩu giáo viên
/// (không bao giờ nhận mật khẩu gốc) kèm khóa công khai ký cập nhật
/// Ed25519 để ghim: bộ cài chứng minh biết khóa phòng + mã ghép nối 6
/// số (hoặc mã phòng ở luồng ROOMCODE-AUTO), máy giáo viên trả cả hai
/// niêm phong AEAD. Khóa riêng ký cập nhật không bao giờ rời máy giáo
/// viên.
///
/// - `preferred_addr`: địa chỉ máy giáo viên đã kiểm chứng ngay trước đó
///   (GUI vừa kiểm tra kết nối đạt, hoặc `--server` cố định thầy truyền).
///   Khi không có, bộ cài dò máy giáo viên bằng beacon đã ký của đúng
///   phòng trước khi gửi claim, nên sai tên/mã phòng không làm mất lượt
///   thử mã ghép nối.
/// - Chỉ gửi claim đúng một lần, không tự thử lại: thử lại có thể đốt
///   lượt thử hoặc tiêu thụ mã hai lần. Lỗi trả về là câu tiếng Việt rõ
///   ràng để thầy biết tạo mã mới hay kiểm tra mã phòng.
/// - Trả `(password_hash, update_public_key, teacher_ip)`. Máy giáo
///   viên bản cũ không gửi khóa công khai thì lỗi rõ ràng và chưa cài
///   đặt gì: cài xong mà không ghim khóa thì cập nhật tự động bị từ
///   chối, thầy phải cập nhật máy giáo viên trước rồi cài lại.
pub fn claim_pairing_password_hash(
    room_key: &str,
    pairing_code_raw: &str,
    preferred_addr: Option<&str>,
) -> Result<(String, String, String), String> {
    // "ROOMCODE-AUTO": luồng mặc định mới — đúng tên phòng + mã phòng
    // 4 ký tự là tự vào, không nhập mã ghép nối. Chứng minh bằng khóa
    // phòng dẫn xuất, nhận chỉ bản băm mật khẩu giáo viên.
    let pairing_code = if pairing_code_raw.trim() == "ROOMCODE-AUTO" {
        room_key.to_string()
    } else {
        normalize_pairing_code(pairing_code_raw)?
    };
    if room_key.chars().count() < 24 {
        return Err(
            "Khóa phòng chưa hợp lệ nên chưa ghép nối được. Thầy chọn đúng tên phòng và nhập đúng mã phòng trước."
                .to_string(),
        );
    }
    let addr = match preferred_addr.map(str::trim).filter(|a| !a.is_empty()) {
        Some(addr) if addr.contains(':') => addr.to_string(),
        Some(ip) => format!("{ip}:{}", qlpm_common::discovery::DEFAULT_TCP_PORT),
        None => {
            let mut seen: HashSet<String> = HashSet::new();
            match discover_teacher(
                room_key,
                DEFAULT_UDP_DISCOVERY_PORT,
                Duration::from_secs(6),
                &mut seen,
            ) {
                Ok((ip, port, _label)) => format!("{ip}:{port}"),
                Err(DiscoveryError::WrongRoomCode { .. }) => {
                    return Err(
                        "Nghe thấy máy giáo viên nhưng tên phòng/mã phòng chưa khớp nên chưa gửi mã ghép nối (mã vẫn còn nguyên). Thầy kiểm tra lại tên phòng đã chọn và mã phòng do thầy đặt, rồi bấm Cài đặt lại."
                            .to_string(),
                    );
                }
                Err(DiscoveryError::NoTeacher) => {
                    return Err(
                        "Không nghe thấy máy giáo viên trong mạng LAN nên chưa gửi mã ghép nối (mã vẫn còn nguyên). Thầy mở QLPM_AI_Server.exe trên máy giáo viên, kiểm tra hai máy cùng mạng LAN/Wi-Fi, rồi thử lại."
                            .to_string(),
                    );
                }
                Err(DiscoveryError::Other(e)) => {
                    return Err(format!(
                        "Chưa dò được máy giáo viên nên chưa gửi mã ghép nối (mã vẫn còn nguyên): {e}"
                    ));
                }
            }
        }
    };
    let socket_addr: std::net::SocketAddr = addr.parse().map_err(|_| {
        format!("Địa chỉ máy giáo viên '{addr}' không hợp lệ nên chưa gửi mã ghép nối.")
    })?;
    let mut stream =
        TcpStream::connect_timeout(&socket_addr, TCP_CONNECT_TIMEOUT).map_err(|e| {
            format!(
                "Không kết nối được tới máy giáo viên trong {} giây ({e}) nên mã ghép nối chưa bị dùng. Thầy kiểm tra máy giáo viên đã mở QLPM-AI và tường lửa đã cho phép, rồi thử lại.",
                TCP_CONNECT_TIMEOUT.as_secs()
            )
        })?;
    // Tổng hạn bắt tay 30 giây dùng chung ba phía: máy giáo viên
    // kiểm tra mã ghép nối bằng PBKDF2 có thể chậm trên máy yếu,
    // bộ cài không bỏ cuộc ở 10 giây như trước (bỏ cuộc sớm rồi thử
    // lại dễ đốt mã đã bị tiêu thụ).
    let handshake_deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    let _ = stream.set_write_timeout(handshake_write_timeout(handshake_deadline));

    let server_nonce = match read_teacher_packet(&mut stream, handshake_deadline) {
        Ok(TeacherPacket::Challenge { server_nonce }) => server_nonce,
        Err(HandshakeReadError::Timeout) => {
            return Err(format!(
                "Đã nối được tới máy giáo viên nhưng quá {} giây chưa nhận được thử thách xác thực nên mã ghép nối chưa bị dùng. Máy giáo viên có thể đang bận hoặc treo; thầy chờ một lúc rồi thử lại bằng chính mã này.",
                HANDSHAKE_TIMEOUT.as_secs()
            ));
        }
        Err(HandshakeReadError::Other(e)) => {
            return Err(format!(
                "Máy giáo viên không gửi thử thách xác thực ({e}) nên mã ghép nối chưa bị dùng. Thầy kiểm tra máy giáo viên đang chạy bản QLPM-AI mới, rồi thử lại."
            ));
        }
        _ => {
            return Err(
                "Máy giáo viên không gửi thử thách xác thực nên mã ghép nối chưa bị dùng. Thầy kiểm tra máy giáo viên đang chạy bản QLPM-AI mới, rồi thử lại."
                    .to_string(),
            );
        }
    };
    let claim_id = format!("PAIR-{}", &hex_encode(&random_bytes(4))[..8]);
    let client_nonce = hex_encode(&random_bytes(16));
    // PBKDF2 600k vòng: mã 6 số không bị dò ngoại tuyến từ gói claim bị
    // nghe lén trên LAN (xem qlpm_common::pairing).
    let proof = pairing_claim_proof(
        room_key,
        &pairing_code,
        &client_nonce,
        &server_nonce,
        &claim_id,
    );
    let claim = AgentPacket::PairingClaim {
        claim_id,
        client_nonce: client_nonce.clone(),
        proof,
    };
    let _ = stream.set_write_timeout(handshake_write_timeout(handshake_deadline));
    if write_frame(&mut stream, &claim.encode()).is_err() || stream.flush().is_err() {
        return Err(
            "Không gửi được yêu cầu ghép nối tới máy giáo viên. Mã có thể chưa bị dùng; thầy kiểm tra kết nối rồi thử lại, nếu báo mã không còn hiệu lực thì tạo mã mới."
                .to_string(),
        );
    }
    let result = read_teacher_packet(&mut stream, handshake_deadline);
    match result {
        Ok(TeacherPacket::PairingResult {
            accepted,
            message,
            server_nonce: result_nonce,
            sealed_password_hash,
            ..
        }) => {
            if result_nonce != server_nonce {
                return Err(
                    "Kết quả ghép nối không khớp phiên bắt tay này nên bộ cài từ chối dùng. Thầy tạo mã ghép nối mới rồi thử lại."
                        .to_string(),
                );
            }
            if !accepted {
                return Err(if message.trim().is_empty() {
                    "Máy giáo viên từ chối ghép nối. Thầy tạo mã ghép nối mới rồi thử lại."
                        .to_string()
                } else {
                    message
                });
            }
            let payload = open_sealed_pairing_payload(
                room_key,
                &pairing_code,
                &client_nonce,
                &server_nonce,
                &sealed_password_hash,
            )?;
            if !qlpm_common::password::is_current_password_hash(&payload.password_hash) {
                return Err(
                    "Hash mật khẩu nhận từ máy giáo viên không hợp lệ nên bộ cài không cài đặt. Thầy đặt lại mật khẩu trên máy giáo viên, tạo mã ghép nối mới rồi thử lại."
                        .to_string(),
                );
            }
            let Some(update_public_key) = payload.update_public_key else {
                return Err(
                    "Máy giáo viên đang chạy bản cũ chưa gửi khóa công khai cập nhật nên bộ cài chưa cài đặt (cài xong máy cũng không tự cập nhật được vì chưa ghim khóa). Thầy cập nhật chương trình máy giáo viên lên bản mới, mở lại, rồi cài lại máy học sinh này; nếu vừa dùng mã ghép nối 6 số thì tạo mã mới."
                        .to_string(),
                );
            };
            Ok((
                payload.password_hash,
                update_public_key,
                socket_addr.ip().to_string(),
            ))
        }
        Err(HandshakeReadError::Timeout) => Err(format!(
            "Đã gửi yêu cầu ghép nối nhưng quá {} giây (tổng hạn bắt tay) chưa nhận được trả lời của máy giáo viên. Mã có thể đã bị tiêu thụ trong lúc máy giáo viên xử lí; thầy tạo mã ghép nối mới rồi thử lại, không gửi lại mã cũ.",
            HANDSHAKE_TIMEOUT.as_secs()
        )),
        Err(HandshakeReadError::Other(e)) => Err(format!(
            "Máy giáo viên không trả lời ghép nối ({e}). Nếu mã đã đúng, mã có thể đã bị tiêu thụ; thầy tạo mã ghép nối mới rồi thử lại."
        )),
        _ => Err(
            "Máy giáo viên không trả lời ghép nối. Nếu mã đã đúng, mã có thể đã bị tiêu thụ; thầy tạo mã ghép nối mới rồi thử lại."
                .to_string(),
        ),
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
        assert_eq!(
            derived,
            derive_room_key("Phòng Tin học 1", "phongtin1-2026")
        );
        // Different room name or code derives a different key.
        assert_ne!(
            derived,
            derive_room_key("Phòng Tin học 2", "phongtin1-2026")
        );
        assert_ne!(
            derived,
            derive_room_key("Phòng Tin học 1", "phongtin1-2027")
        );
    }
}
