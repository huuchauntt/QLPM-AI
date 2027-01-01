use super::*;
use qlpm_common::protocol::{read_frame, write_frame};
use qlpm_common::wire::{encode_hello_with_capabilities, AGENT_CAPABILITIES_CURRENT};

const TEST_SECRET: &str = "test-room-secret-0123456789abcdef";

fn temp_data_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("qlpm_lan_server_{tag}_{nanos}"))
}

fn wait_until<F: Fn() -> bool>(timeout_ms: u64, cond: F) -> bool {
    // Floor of 5 s: on a loaded Windows CI runner (parallel tests,
    // Defender scanning fresh binaries/temp files) a 1 s deadline for
    // a localhost packet to be processed can expire spuriously. The
    // condition itself is unchanged; only the deadline grows.
    let steps = (timeout_ms.max(5_000) / 10).max(1);
    for _ in 0..steps {
        if cond() {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    cond()
}

/// Perform the full challenge-response handshake as a current agent
/// (advertises AGENT_CAPABILITIES_CURRENT in Hello).
fn connect_agent(
    port: u16,
    secret: &str,
    machine_id: &str,
    student_name: &str,
) -> (TcpStream, SecureSession) {
    connect_agent_with_capabilities(
        port,
        secret,
        machine_id,
        student_name,
        AGENT_CAPABILITIES_CURRENT,
    )
}

/// Handshake with explicit Hello capabilities; 0 simulates an old
/// agent that predates capability negotiation.
fn connect_agent_with_capabilities(
    port: u16,
    secret: &str,
    machine_id: &str,
    student_name: &str,
    capabilities: u32,
) -> (TcpStream, SecureSession) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let server_nonce = match TeacherPacket::read_from(&mut stream).unwrap() {
        TeacherPacket::Challenge { server_nonce } => server_nonce,
        other => panic!("Expected Challenge, got {other:?}"),
    };
    let agent_nonce = hex_encode(&random_bytes(16));
    let hello = AgentPacket::Hello {
        machine_id: machine_id.into(),
        hostname: format!("PC-{machine_id}"),
        student_name: student_name.into(),
        mac_address: "AA:BB:CC:DD:EE:01".into(),
        agent_nonce: agent_nonce.clone(),
        proof: agent_proof(secret, &agent_nonce, &server_nonce, machine_id),
    };
    if capabilities == 0 {
        hello.write_to(&mut stream).unwrap();
    } else {
        let frame = encode_hello_with_capabilities(&hello, capabilities).unwrap();
        write_frame(&mut stream, &frame).unwrap();
    }
    stream.flush().unwrap();
    match TeacherPacket::read_from(&mut stream).unwrap() {
        TeacherPacket::Welcome {
            accepted,
            server_nonce: welcome_nonce,
            proof,
            ..
        } => {
            assert!(accepted, "handshake must be accepted");
            assert_eq!(welcome_nonce, server_nonce);
            assert_eq!(
                proof,
                teacher_proof(secret, &agent_nonce, &server_nonce, machine_id)
            );
        }
        other => panic!("Expected Welcome, got {other:?}"),
    }
    let session = SecureSession::new(secret, &agent_nonce, &server_nonce, false);
    (stream, session)
}

fn send_agent(stream: &mut TcpStream, session: &mut SecureSession, packet: &AgentPacket) {
    let sealed = session.seal(&packet.encode());
    write_frame(stream, &sealed).unwrap();
    stream.flush().unwrap();
}

fn recv_teacher(stream: &mut TcpStream, session: &mut SecureSession) -> TeacherPacket {
    // Skip the automatic SetBubble pushed on (re)connect.
    loop {
        let frame = read_frame(stream).unwrap();
        let pt = session.open(&frame).unwrap();
        let packet = TeacherPacket::decode(&pt).unwrap();
        if !matches!(packet, TeacherPacket::SetBubble { .. }) {
            return packet;
        }
    }
}

#[test]
fn handshake_failure_reasons_distinguish_timeout_closed_and_garbage() {
    let timeout = handshake_failure_reason("Quá hạn chờ khung dữ liệu/heartbeat");
    assert!(timeout.contains("handshake timeout"), "{timeout}");
    assert!(timeout.contains("30 giây"), "{timeout}");
    let closed = handshake_failure_reason("Kết nối đã đóng");
    assert!(closed.contains("trước khi gửi Hello"), "{closed}");
    assert_ne!(timeout, closed);
    assert!(handshake_failure_reason("Từ chối khung quá lớn: 99999999 bytes").contains("quá lớn"));
    assert!(handshake_failure_reason("Lỗi đọc TCP: reset").contains("reset"));
}

#[test]
fn start_rejects_weak_or_default_secret() {
    let dir = temp_data_dir("weaksecret");
    assert!(TeacherServer::start("127.0.0.1", 0, 0, "phongmay".into(), dir.clone()).is_err());
    assert!(TeacherServer::start("127.0.0.1", 0, 0, "short".into(), dir.clone()).is_err());
    assert!(TeacherServer::start(
        "127.0.0.1",
        0,
        0,
        "12345678901234567890123".into(),
        dir.clone()
    )
    .is_err());
}

#[test]
fn handshake_wrong_proof_invalid_id_duplicate_and_encrypted_command() {
    let dir = temp_data_dir("handshake");
    let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
    let port = server.bound_tcp_port();
    assert!(port > 0);

    // 1. Wrong proof -> disconnected, no Welcome, not registered.
    let mut bad = TcpStream::connect(("127.0.0.1", port)).unwrap();
    bad.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let server_nonce = match TeacherPacket::read_from(&mut bad).unwrap() {
        TeacherPacket::Challenge { server_nonce } => server_nonce,
        other => panic!("Expected Challenge, got {other:?}"),
    };
    let agent_nonce = hex_encode(&random_bytes(16));
    AgentPacket::Hello {
        machine_id: "MAY01".into(),
        hostname: "PC-01".into(),
        student_name: "Nguyễn Văn A".into(),
        mac_address: "AA:BB:CC:DD:EE:01".into(),
        agent_nonce: agent_nonce.clone(),
        proof: agent_proof(
            "wrong-secret-0123456789abcdef00",
            &agent_nonce,
            &server_nonce,
            "MAY01",
        ),
    }
    .write_to(&mut bad)
    .unwrap();
    bad.flush().unwrap();
    assert!(
        TeacherPacket::read_from(&mut bad).is_err(),
        "wrong proof must be disconnected without Welcome"
    );
    assert!(server.connected_stations().is_empty());

    // 2. Invalid machine_id (XSS payload) with a correct proof -> rejected.
    let mut xss = TcpStream::connect(("127.0.0.1", port)).unwrap();
    xss.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let server_nonce = match TeacherPacket::read_from(&mut xss).unwrap() {
        TeacherPacket::Challenge { server_nonce } => server_nonce,
        other => panic!("Expected Challenge, got {other:?}"),
    };
    let agent_nonce = hex_encode(&random_bytes(16));
    let evil_id = "x');alert(1);//";
    AgentPacket::Hello {
        machine_id: evil_id.into(),
        hostname: "PC-X".into(),
        student_name: "Evil".into(),
        mac_address: "AA:BB:CC:DD:EE:99".into(),
        agent_nonce: agent_nonce.clone(),
        proof: agent_proof(TEST_SECRET, &agent_nonce, &server_nonce, evil_id),
    }
    .write_to(&mut xss)
    .unwrap();
    xss.flush().unwrap();
    assert!(TeacherPacket::read_from(&mut xss).is_err());
    assert!(server.connected_stations().is_empty());

    // 3. Correct handshake registers the station.
    let (mut good, mut good_session) = connect_agent(port, TEST_SECRET, "MAY02", "Trần Thị B");
    assert!(wait_until(1000, || server.connected_stations().len() == 1));
    assert_eq!(server.connected_stations()[0].machine_id, "MAY02");
    assert_eq!(server.connected_stations()[0].student_name, "Trần Thị B");

    // 4. Duplicate machine_id is rejected; the original stays online.
    let mut dup = TcpStream::connect(("127.0.0.1", port)).unwrap();
    dup.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let server_nonce = match TeacherPacket::read_from(&mut dup).unwrap() {
        TeacherPacket::Challenge { server_nonce } => server_nonce,
        other => panic!("Expected Challenge, got {other:?}"),
    };
    let agent_nonce = hex_encode(&random_bytes(16));
    AgentPacket::Hello {
        machine_id: "MAY02".into(),
        hostname: "PC-FAKE".into(),
        student_name: "Giả mạo".into(),
        mac_address: "AA:BB:CC:DD:EE:02".into(),
        agent_nonce: agent_nonce.clone(),
        proof: agent_proof(TEST_SECRET, &agent_nonce, &server_nonce, "MAY02"),
    }
    .write_to(&mut dup)
    .unwrap();
    dup.flush().unwrap();
    match TeacherPacket::read_from(&mut dup).unwrap() {
        TeacherPacket::Welcome {
            accepted, proof, ..
        } => {
            assert!(!accepted, "duplicate must be rejected");
            assert_eq!(
                proof,
                teacher_proof(TEST_SECRET, &agent_nonce, &server_nonce, "MAY02")
            );
        }
        other => panic!("Expected Welcome(false), got {other:?}"),
    }
    assert_eq!(server.connected_stations().len(), 1);
    assert_eq!(server.connected_stations()[0].student_name, "Trần Thị B");

    // 4b. Every attempt above is in connection_events with a distinct,
    // teacher-readable reason (wrong room code vs invalid machine_id
    // vs duplicate vs accepted) instead of a silently empty grid.
    let events = server.connection_events();
    let reasons: Vec<(&str, bool, &str)> = events
        .iter()
        .map(|e| (e.machine_id.as_str(), e.accepted, e.reason.as_str()))
        .collect();
    assert!(
        reasons
            .iter()
            .any(|(id, ok, r)| *id == "MAY01" && !ok && r.contains("Sai mã phòng")),
        "wrong-proof event missing: {reasons:?}"
    );
    assert!(
        reasons
            .iter()
            .any(|(_, ok, r)| !ok && r.contains("không hợp lệ")),
        "invalid machine_id event missing: {reasons:?}"
    );
    assert!(
        reasons
            .iter()
            .any(|(id, ok, r)| *id == "MAY02" && *ok && r.contains("thành công")),
        "accepted event missing: {reasons:?}"
    );
    assert!(
        reasons
            .iter()
            .any(|(id, ok, r)| *id == "MAY02" && !ok && r.contains("Trùng mã máy")),
        "duplicate event missing: {reasons:?}"
    );

    // 4c. A peer that connects TCP then vanishes before Hello is also
    // recorded (previously a silent return).
    {
        let mut ghost = TcpStream::connect(("127.0.0.1", port)).unwrap();
        ghost
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        // Read the Challenge so the server is parked waiting for Hello,
        // then vanish: deterministic closed-before-Hello path.
        let _ = TeacherPacket::read_from(&mut ghost).unwrap();
        drop(ghost);
    }
    assert!(
        wait_until(2000, || server
            .connection_events()
            .iter()
            .any(|e| !e.accepted && e.reason.contains("trước khi gửi Hello"))),
        "closed-before-Hello event missing: {:?}",
        server.connection_events()
    );

    // 5. Commands arrive encrypted and decrypt with the agent session.
    let cmd = TeacherPacket::SetScreenLock {
        request_id: 77,
        locked: true,
        message: "Chú ý nghe giảng".into(),
    };
    server.send_to_station("MAY02", &cmd).unwrap();
    assert_eq!(recv_teacher(&mut good, &mut good_session), cmd);

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn encrypted_heartbeat_thumb_file_violation_and_replay_rejection() {
    let dir = temp_data_dir("fullflow");
    let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
    let port = server.bound_tcp_port();
    let (mut client, mut session) = connect_agent(port, TEST_SECRET, "MAY04", "Phạm Gia Huy");

    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::Heartbeat {
            active_app: "WINWORD.EXE".into(),
            window_title: "BaiTapTin7.docx - Word".into(),
            cpu_pct: 37,
            ram_pct: 64,
            locked: false,
            running_apps: vec!["WINWORD.EXE".into(), "chrome.exe".into()],
        },
    );
    let bmp_bytes = vec![0x42, 0x4D, 0x36, 0x00, 0x00, 0x00, 0xAB, 0xCD];
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::ScreenThumb {
            width: 160,
            height: 90,
            format: "bmp".into(),
            image_bytes: bmp_bytes.clone(),
        },
    );
    // Giáo viên yêu cầu thu trước; tệp không thuộc yêu cầu đang chờ
    // sẽ bị từ chối (xem test riêng).
    assert!(wait_until(1000, || server.connected_stations().len() == 1));
    server
        .send_collect(
            Some(&["MAY04".to_string()]),
            &TeacherPacket::CollectFiles {
                request_id: 10,
                source_dir: "NopBai".into(),
                max_bytes: 1_000_000,
            },
            false,
        )
        .unwrap();
    let file_payload = b"PK\x03\x04REAL_STUDENT_DOCX_DATA".to_vec();
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::FileCollected {
            request_id: 10,
            relative_path: "../../etc/../../BaiLam_Huy.docx".into(),
            data: file_payload.clone(),
        },
    );
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::ActionAck {
            request_id: 10,
            ok: true,
            summary: "Đã gửi 1 tệp bài làm".into(),
        },
    );
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::SafetyViolation {
            category_code: 3,
            matched_rule: "robloxplayerbeta.exe".into(),
            detail: "Phát hiện Roblox -> Tự đóng và khóa máy".into(),
            auto_locked: true,
        },
    );

    assert!(wait_until(1500, || {
        server.connected_stations().first().is_some_and(|s| {
            s.violations_count == 1 && !s.collected_files.is_empty() && s.has_thumb
        })
    }));
    let snap = &server.connected_stations()[0];
    assert_eq!(snap.active_app, "WINWORD.EXE");
    assert_eq!(snap.cpu_pct, 37);
    assert!(snap.locked);
    assert_eq!(server.latest_thumb("MAY04"), Some(bmp_bytes));
    assert_eq!(
        snap.last_ack,
        Some((10, true, "Đã gửi 1 tệp bài làm".to_string()))
    );

    // Collected into BaiDaThu/<room>/<YYYY-MM-DD>/<HHmmss>_MAY04/ with
    // the traversal in relative_path stripped to the basename.
    assert!(
        snap.collected_dir.contains("BaiDaThu"),
        "collected_dir: {}",
        snap.collected_dir
    );
    assert!(
        snap.collected_dir.ends_with("_MAY04"),
        "{}",
        snap.collected_dir
    );
    assert!(
        snap.last_collect_summary.contains("Đã thu 1 tệp"),
        "{}",
        snap.last_collect_summary
    );
    let expected_file = PathBuf::from(&snap.collected_dir)
        .join("etc")
        .join("BaiLam_Huy.docx");
    assert!(expected_file.exists(), "{}", expected_file.display());
    assert_eq!(fs::read(&expected_file).unwrap(), file_payload);
    assert_eq!(
        server.collected_open_target(),
        PathBuf::from(&snap.collected_dir)
    );
    // Nhật ký vi phạm tách theo ngày, không còn tệp gộp "live".
    let log_names: Vec<String> = fs::read_dir(dir.join("logs"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        log_names
            .iter()
            .any(|n| n.starts_with("violations_2") && n.ends_with(".csv")),
        "{log_names:?}"
    );
    assert!(!log_names.iter().any(|n| n == "violations_live.csv"));

    // Replay: re-sending an already-used sealed frame disconnects the station.
    let heartbeat = AgentPacket::Heartbeat {
        active_app: "WINWORD.EXE".into(),
        window_title: "x".into(),
        cpu_pct: 1,
        ram_pct: 1,
        locked: false,
        running_apps: vec![],
    };
    let sealed = session.seal(&heartbeat.encode());
    write_frame(&mut client, &sealed).unwrap();
    client.flush().unwrap();
    thread::sleep(Duration::from_millis(100));
    write_frame(&mut client, &sealed).unwrap();
    client.flush().unwrap();
    assert!(
        wait_until(2000, || server.connected_stations().is_empty()),
        "replayed frame must disconnect the station"
    );

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn traversal_sanitization_and_multi_client_broadcast() {
    assert_eq!(sanitize_basename("../../etc/passwd"), "passwd");
    assert_eq!(
        sanitize_basename(r"..\..\Windows\System32\cmd.exe"),
        "cmd.exe"
    );
    assert_eq!(sanitize_basename("../../.."), "collected_file.bin");
    assert_eq!(sanitize_basename(""), "collected_file.bin");
    assert_eq!(sanitize_machine_dir("../MAY:01/..\\bad"), "__MAY_01___bad");
    assert_eq!(sanitize_machine_dir(".."), "unknown_station");
    // Tên thiết bị Windows không bao giờ thành thư mục/tệp nguyên văn.
    assert_eq!(sanitize_basename("CON.docx"), "_CON.docx");
    assert_eq!(sanitize_machine_dir("NUL"), "_NUL");
    assert_eq!(room_dir_name("COM1"), "_COM1");
    assert_eq!(room_dir_name("Phòng Tin 1"), "Phòng Tin 1");

    let dir = temp_data_dir("broadcast");
    let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
    let port = server.bound_tcp_port();

    let (mut c1, mut s1) = connect_agent(port, TEST_SECRET, "MAY01", "HS MAY01");
    let (mut c2, mut s2) = connect_agent(port, TEST_SECRET, "MAY02", "HS MAY02");
    assert!(wait_until(1000, || server.connected_stations().len() == 2));

    let pkt = TeacherPacket::CloseAllStudentApps {
        request_id: 55,
        extra_preserve: vec![],
        force: true,
    };
    assert_eq!(server.send_to_all(&pkt).unwrap(), 2);
    assert_eq!(recv_teacher(&mut c1, &mut s1), pkt);
    assert_eq!(recv_teacher(&mut c2, &mut s2), pkt);

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn switch_room_disconnects_old_stations_and_authenticates_new_room_only() {
    const KEY2: &str = "derived-key-phong-2-0123456789abcdef";
    let dir = temp_data_dir("switchroom");
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin học 1".into(),
        dir.clone(),
    )
    .unwrap();
    let port = server.bound_tcp_port();
    let (mut old_client, _old_session) = connect_agent(port, TEST_SECRET, "MAY01", "HS Phòng 1");
    assert!(wait_until(1000, || server.connected_stations().len() == 1));

    // Student scan payloads (probe reply + periodic announcement)
    // name the active room, and the signed beacon verifies only
    // with the active room's key.
    let scan_payloads = |server: &TeacherServerHandle| {
        (
            announcement_payload(&server.shared),
            signed_beacon_payload(&server.shared),
        )
    };
    let (announce, beacon) = scan_payloads(&server);
    assert_eq!(
        qlpm_common::discovery::decode_room_announcement(&announce)
            .unwrap()
            .room_name,
        "Phòng Tin học 1"
    );
    assert!(TeacherBeacon::decode_and_verify(&beacon, TEST_SECRET).is_some());
    assert!(TeacherBeacon::decode_and_verify(&beacon, KEY2).is_none());

    // Switch without restart: old station disconnected + grid cleared.
    let disconnected = server.switch_room("Phòng Tin học 2", KEY2).unwrap();
    assert_eq!(disconnected, 1);
    assert_eq!(server.room_name(), "Phòng Tin học 2");
    assert!(server.connected_stations().is_empty());
    old_client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    // Drain any queued frame (auto SetBubble), then the socket must
    // reach EOF/error: the switch closed it.
    let mut closed = false;
    let mut buf = [0u8; 4096];
    for _ in 0..10 {
        match old_client.read(&mut buf) {
            Ok(0) | Err(_) => {
                closed = true;
                break;
            }
            Ok(_) => continue,
        }
    }
    assert!(
        closed,
        "old-room station socket must be closed by the switch"
    );
    assert!(server
        .connection_events()
        .iter()
        .any(|e| e.kind == "room-switch"));

    // Scan now sees only the new room; beacon verifies with new key.
    let (announce, beacon) = scan_payloads(&server);
    assert_eq!(
        qlpm_common::discovery::decode_room_announcement(&announce)
            .unwrap()
            .room_name,
        "Phòng Tin học 2"
    );
    assert!(TeacherBeacon::decode_and_verify(&beacon, KEY2).is_some());
    assert!(TeacherBeacon::decode_and_verify(&beacon, TEST_SECRET).is_none());

    // Old-room student (old name+code => old key) is rejected...
    let mut stale = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stale
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let server_nonce = match TeacherPacket::read_from(&mut stale).unwrap() {
        TeacherPacket::Challenge { server_nonce } => server_nonce,
        other => panic!("Expected Challenge, got {other:?}"),
    };
    let agent_nonce = hex_encode(&random_bytes(16));
    AgentPacket::Hello {
        machine_id: "MAY01".into(),
        hostname: "PC-MAY01".into(),
        student_name: "HS Phòng 1".into(),
        mac_address: "AA:BB:CC:DD:EE:01".into(),
        agent_nonce: agent_nonce.clone(),
        proof: agent_proof(TEST_SECRET, &agent_nonce, &server_nonce, "MAY01"),
    }
    .write_to(&mut stale)
    .unwrap();
    stale.flush().unwrap();
    assert!(TeacherPacket::read_from(&mut stale).is_err());
    assert!(server.connected_stations().is_empty());

    // ...while the same machine with the new room's key connects.
    let (_new_client, _new_session) = connect_agent(port, KEY2, "MAY01", "HS Phòng 2");
    assert!(wait_until(1000, || server.connected_stations().len() == 1));
    assert_eq!(server.connected_stations()[0].student_name, "HS Phòng 2");

    // Switching to the room already served is a no-op (no disconnect).
    assert_eq!(server.switch_room("Phòng Tin học 2", KEY2).unwrap(), 0);
    assert_eq!(server.connected_stations().len(), 1);
    assert!(server.switch_room("Phòng X", "short").is_err());
    assert_eq!(server.room_name(), "Phòng Tin học 2");

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn routine_ack_noise_filter_keeps_errors_and_important_events() {
    // Screenshot/stream/remote-input successes are log noise...
    assert!(ack_is_routine_noise(
        true,
        "Đã chụp và gửi ảnh màn hình 320x180 JPEG (1234 bytes)"
    ));
    assert!(ack_is_routine_noise(
        true,
        "Đã chuyển chế độ ảnh sang HD 1280x720 (q=72, 700ms, 999 bytes)"
    ));
    assert!(ack_is_routine_noise(true, "RequestThumb ok"));
    assert!(ack_is_routine_noise(true, "SetStreamMode ok"));
    assert!(ack_is_routine_noise(true, "RemoteInput: di chuyển chuột"));
    // ...but failures and important commands always reach the log.
    assert!(!ack_is_routine_noise(
        false,
        "Đã chụp và gửi ảnh màn hình thất bại"
    ));
    assert!(!ack_is_routine_noise(false, "SetStreamMode lỗi"));
    assert!(!ack_is_routine_noise(true, "Đã khóa màn hình"));
    assert!(!ack_is_routine_noise(
        true,
        "Đã thu 3 tệp (100 bytes) từ 'NopBai'"
    ));
    assert!(!ack_is_routine_noise(
        true,
        "Đã mở khóa khẩn cấp tại chỗ bằng mật khẩu giáo viên"
    ));
    assert!(!ack_is_routine_noise(true, "Điểm danh: Nguyễn Văn A (7A9)"));
    // Mouse/key acks and unknown routine acks never enter the log.
    assert!(ack_is_routine_noise(true, "Đã nhấn nút chuột trái từ xa"));
    assert!(ack_is_routine_noise(true, "Đã nhả nút chuột trái từ xa"));
    assert!(ack_is_routine_noise(true, "Đã gõ phím từ xa"));
    assert!(ack_activity(true, "Đã nhấn nút chuột trái từ xa").is_none());
    assert!(ack_activity(true, "Thao tác thường xong").is_none());
    assert!(ack_activity(true, "Đã khóa Internet").is_some());
    assert!(ack_activity(false, "Lỗi lạ").is_some());
    // App/tab diff events.
    let ev = app_activity_events(
        &["WINWORD.EXE".into()],
        "Trang cũ - Google Chrome",
        "chrome.exe",
        &["WINWORD.EXE".into(), "Scratch 3.exe".into()],
        "Trang mới - Google Chrome",
        "chrome.exe",
    );
    assert!(ev.iter().any(|(k, _)| *k == "app-open"));
    assert!(ev.iter().any(|(k, _)| *k == "tab-open"));
    assert!(
        app_activity_events(&[], "", "", &["WINWORD.EXE".into()], "x", "WINWORD.EXE").is_empty()
    );
}

#[test]
fn attendance_and_activity_log_persist_filter_noise_and_allow_name_fix() {
    let dir = temp_data_dir("records");
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin 1".into(),
        dir.clone(),
    )
    .unwrap();
    let port = server.bound_tcp_port();
    let today = LocalDateTime::now_local().date;
    let (mut client, mut session) = connect_agent(port, TEST_SECRET, "MAY01", "HS07");
    assert!(wait_until(1000, || server.connected_stations().len() == 1));
    server.assign_machine_number("MAY01", "07").unwrap();

    // Student checks in with a mistyped name.
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::StudentCheckIn {
            student_name: "Nguyen Van A".into(),
            class_name: "7A9".into(),
        },
    );
    assert!(wait_until(1000, || {
        server
            .attendance_entries(&today, None)
            .map(|v| v.len() == 1)
            .unwrap_or(false)
    }));
    let entry = server.attendance_entries(&today, None).unwrap()[0].clone();
    assert_eq!(entry.room, "Phòng Tin 1");
    assert_eq!(entry.machine_number, "07");
    assert_eq!(entry.user_name, "HS07");
    assert_eq!(entry.student_name, "Nguyen Van A");
    assert!(dir
        .join("DiemDanh")
        .join("Phòng Tin 1")
        .join(format!("{today}.tsv"))
        .exists());

    // Hand raise/lower, a routine screenshot ack (noise), a violation,
    // teacher lock + chat open: only meaningful events are logged.
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::StudentEvent {
            kind: STUDENT_EVENT_RAISE_HAND,
            text: String::new(),
        },
    );
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::StudentEvent {
            kind: STUDENT_EVENT_CLEAR,
            text: String::new(),
        },
    );
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::ActionAck {
            request_id: 41,
            ok: true,
            summary: "Đã chụp và gửi ảnh màn hình 320x180 JPEG (1234 bytes)".into(),
        },
    );
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::SafetyViolation {
            category_code: 5,
            matched_rule: "tiktok.com".into(),
            detail: "Mở trang bị cấm".into(),
            auto_locked: false,
        },
    );
    server
        .send_to_station(
            "MAY01",
            &TeacherPacket::SetScreenLock {
                request_id: 42,
                locked: true,
                message: "Khóa màn hình".into(),
            },
        )
        .unwrap();
    server
        .send_bubble(Some(&["MAY01".to_string()]), 43, true, false, None, true)
        .unwrap();
    server
        .send_to_station("MAY01", &TeacherPacket::RequestThumb { request_id: 44 })
        .unwrap();
    server
        .send_to_station(
            "MAY01",
            &TeacherPacket::SetStreamMode {
                request_id: 45,
                hd: true,
                width: 1280,
                height: 720,
                interval_ms: 700,
                quality: 72,
            },
        )
        .unwrap();

    let kinds = |server: &TeacherServerHandle| -> Vec<String> {
        server
            .activity_entries(&today, None)
            .unwrap()
            .iter()
            .map(|e| e.kind.clone())
            .collect()
    };
    assert!(wait_until(1000, || {
        let logged = kinds(&server);
        [
            "connected",
            "checkin",
            "hand-raise",
            "hand-lower",
            "violation",
            "lock",
            "chat-open",
        ]
        .iter()
        .all(|expected| logged.iter().any(|k| k == expected))
    }));
    let logged = kinds(&server);
    for expected in [
        "connected",
        "checkin",
        "hand-raise",
        "hand-lower",
        "violation",
        "lock",
        "chat-open",
    ] {
        assert!(
            logged.iter().any(|k| k == expected),
            "missing {expected} in {logged:?}"
        );
    }
    let details: Vec<String> = server
        .activity_entries(&today, None)
        .unwrap()
        .iter()
        .map(|e| e.detail.clone())
        .collect();
    assert!(
        !details
            .iter()
            .any(|d| d.contains("chụp và gửi ảnh") || d.contains("RequestThumb")),
        "routine screenshot/stream noise must not be logged: {details:?}"
    );
    assert!(
        !details.iter().any(|d| d.contains(TEST_SECRET)),
        "room secret must never be logged"
    );

    // Teacher fixes the name: saved row + online station display update.
    let fixed = server
        .update_attendance(&entry.id, Some("Nguyễn Văn An"), Some("7A10"))
        .unwrap();
    assert_eq!(fixed.id, entry.id);
    assert_eq!(
        server.connected_stations()[0].student_name,
        "Nguyễn Văn An (7A10)"
    );
    assert_eq!(
        server.attendance_entries(&today, None).unwrap()[0].student_name,
        "Nguyễn Văn An"
    );
    assert!(kinds(&server).iter().any(|k| k == "attendance-updated"));

    // Disconnect is logged too, and everything survives on disk.
    drop(client);
    assert!(wait_until(1000, || kinds(&server)
        .contains(&"disconnected".to_string())));
    assert!(dir
        .join("NhatKyHoatDong")
        .join("Phòng Tin 1")
        .join(format!("{today}.tsv"))
        .exists());
    let csv = server.attendance_csv(&today, None).unwrap();
    assert_eq!(&csv[..3], &[0xEF, 0xBB, 0xBF]);
    assert!(String::from_utf8_lossy(&csv).contains("Nguyễn Văn An"));

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn collected_paths_sanitize_and_group_by_session() {
    assert_eq!(
        sanitize_relative_segments("Nhom1/BaiLam.docx"),
        vec!["Nhom1".to_string(), "BaiLam.docx".to_string()]
    );
    assert_eq!(
        sanitize_relative_segments("../../etc/passwd"),
        vec!["etc".to_string(), "passwd".to_string()]
    );
    assert_eq!(
        sanitize_relative_segments(r"C:\Windows\..\Bai.docx"),
        vec![
            "C_".to_string(),
            "Windows".to_string(),
            "Bai.docx".to_string()
        ]
    );
    assert_eq!(
        sanitize_relative_segments(""),
        vec!["collected_file.bin".to_string()]
    );
    assert_eq!(
        sanitize_relative_segments("CON.docx"),
        vec!["_CON.docx".to_string()]
    );

    // collect_root đã gồm BaiDaThu (mặc định) hoặc là thư mục giáo
    // viên chọn: phiên thu nằm thẳng dưới gốc, không lồng BaiDaThu.
    let base = temp_data_dir("collectpath").join("BaiDaThu");
    let session = collected_session_dir(&base, "Phòng Tin/1", "MAY01", "2026-12-26", "093015");
    assert_eq!(
        session,
        base.join("Phòng Tin_1")
            .join("2026-12-26")
            .join("093015_MAY01")
    );
    let saved = save_collected_file_to(&session, "../Nhom2/Bai.docx", b"data").unwrap();
    assert_eq!(saved, session.join("Nhom2").join("Bai.docx"));
    assert_eq!(fs::read(&saved).unwrap(), b"data");
    let _ = fs::remove_dir_all(&base);

    // 0-file and failure summaries.
    let empty = CollectSession::new(true, "NopBai".to_string());
    let (ok, summary) = collect_ack_summary(true, "Đã thu 0 tệp (0 bytes) từ 'NopBai'", &empty);
    assert!(
        !ok && summary.contains("⚠") && summary.contains("0 tệp"),
        "{summary}"
    );
    let (ok, summary) = collect_ack_summary(false, "Không tìm thấy thư mục", &empty);
    assert!(!ok && summary.contains("thất bại"), "{summary}");
    assert_eq!(
        parse_collect_ack_count("Đã thu 12 tệp (3 bytes) từ 'NopBai'"),
        Some(12)
    );
    assert_eq!(parse_collect_ack_count("Đã khóa màn hình"), None);
}

#[test]
fn student_event_checkin_pending_log_filter_and_collect_grouping() {
    let dir = temp_data_dir("classroom");
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin 1".into(),
        dir.clone(),
    )
    .unwrap();
    let port = server.bound_tcp_port();
    let (mut client, mut session) = connect_agent(port, TEST_SECRET, "MAY01", "HS MAY01");
    assert!(wait_until(1000, || server.connected_stations().len() == 1));
    let snap = |server: &TeacherServerHandle| server.connected_stations()[0].clone();

    // Check-in: pending on send, cleared by StudentCheckIn.
    server
        .send_to_station(
            "MAY01",
            &TeacherPacket::RequestCheckIn {
                request_id: 1,
                prompt: "Tên?".into(),
            },
        )
        .unwrap();
    assert!(snap(&server).checkin_pending);
    assert!(matches!(
        recv_teacher(&mut client, &mut session),
        TeacherPacket::RequestCheckIn { .. }
    ));
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::StudentCheckIn {
            student_name: "Nguyễn Văn A".into(),
            class_name: "7A9".into(),
        },
    );
    assert!(wait_until(1000, || !snap(&server).checkin_pending
        && snap(&server).student_name.contains("Nguyễn Văn A")));
    // Check-in must not lose the Windows user name from Hello.
    assert_eq!(snap(&server).user_name, "HS MAY01");
    assert!(wait_until(1000, || server
        .recent_acks()
        .iter()
        .any(|(_, _, ok, s)| *ok && s.contains("Điểm danh"))));

    // Check-in again, then cancel: pending cleared on cancel send.
    server
        .send_to_station(
            "MAY01",
            &TeacherPacket::RequestCheckIn {
                request_id: 2,
                prompt: "Tên?".into(),
            },
        )
        .unwrap();
    assert!(snap(&server).checkin_pending);
    server
        .send_to_station("MAY01", &TeacherPacket::CancelCheckIn { request_id: 3 })
        .unwrap();
    assert!(!snap(&server).checkin_pending);
    let _ = recv_teacher(&mut client, &mut session);
    assert!(matches!(
        recv_teacher(&mut client, &mut session),
        TeacherPacket::CancelCheckIn { .. }
    ));

    // Chat defaults off: message dropped with a light warning, but
    // hand-raise is always accepted (attached text ignored).
    assert!(!snap(&server).chat_enabled && snap(&server).bubble_enabled);
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::StudentEvent {
            kind: STUDENT_EVENT_MESSAGE,
            text: "Tin nhan khi chat tat".into(),
        },
    );
    assert!(wait_until(1000, || server.recent_acks().iter().any(
        |(_, _, ok, text)| !ok && text.contains("giao tiếp đang tắt")
    )));
    assert!(snap(&server).student_message.is_empty());
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::StudentEvent {
            kind: STUDENT_EVENT_RAISE_HAND,
            text: "text khi chat tat".into(),
        },
    );
    assert!(wait_until(1000, || snap(&server).hand));
    assert!(snap(&server).student_message.is_empty());
    // Teacher enables chat, then clears the hand via hand-clear.
    server
        .send_bubble(Some(&["MAY01".to_string()]), 50, true, false, None, true)
        .unwrap();
    assert!(snap(&server).chat_enabled);
    server
        .clear_hand_and_notify(Some(&["MAY01".to_string()]), 51)
        .unwrap();
    assert!(!snap(&server).hand);
    // Drain bubble + confirmation packets (recv_teacher skips bubble).
    assert!(matches!(
        recv_teacher(&mut client, &mut session),
        TeacherPacket::ShowMessage { .. }
    ));

    // StudentEvent: hand/help/done/message state + log, then clear.
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::StudentEvent {
            kind: STUDENT_EVENT_RAISE_HAND,
            text: "Em chưa hiểu bài 3".into(),
        },
    );
    assert!(wait_until(1000, || {
        let s = snap(&server);
        s.hand && s.student_message == "Em chưa hiểu bài 3" && !s.student_event_at.is_empty()
    }));
    assert!(server
        .recent_acks()
        .iter()
        .any(|(_, _, _, s)| s.contains("Giơ tay")));
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::StudentEvent {
            kind: STUDENT_EVENT_NEED_HELP,
            text: String::new(),
        },
    );
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::StudentEvent {
            kind: STUDENT_EVENT_DONE,
            text: String::new(),
        },
    );
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::StudentEvent {
            kind: STUDENT_EVENT_MESSAGE,
            text: "Em nộp bài rồi ạ".into(),
        },
    );
    assert!(wait_until(1000, || {
        let s = snap(&server);
        s.help && s.done && s.student_message == "Em nộp bài rồi ạ"
    }));
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::StudentEvent {
            kind: STUDENT_EVENT_CLEAR,
            text: String::new(),
        },
    );
    assert!(wait_until(1000, || {
        let s = snap(&server);
        !s.hand && !s.help && !s.done && s.student_message.is_empty()
    }));

    // Routine thumb ack: last_ack updates, classroom log does not.
    let log_len = server.recent_acks().len();
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::ActionAck {
            request_id: 0,
            ok: true,
            summary: "Đã chụp và gửi ảnh màn hình 320x180 JPEG (100 bytes)".into(),
        },
    );
    assert!(wait_until(1000, || snap(&server)
        .last_ack
        .as_ref()
        .map(|a| a.0)
        == Some(0)));
    assert_eq!(
        server.recent_acks().len(),
        log_len,
        "thumb ack must not enter the log"
    );
    // The same summary as a failure does enter the log.
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::ActionAck {
            request_id: 9,
            ok: false,
            summary: "Chụp ảnh màn hình thất bại".into(),
        },
    );
    assert!(wait_until(1000, || server.recent_acks().len() == log_len + 1));

    // Collect: two files of one request share one session directory.
    server
        .send_to_station(
            "MAY01",
            &TeacherPacket::CollectFiles {
                request_id: 42,
                source_dir: "NopBai".into(),
                max_bytes: 1_000_000,
            },
        )
        .unwrap();
    let _ = recv_teacher(&mut client, &mut session);
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::FileCollected {
            request_id: 42,
            relative_path: "Nhom1/Bai1.docx".into(),
            data: b"abc".to_vec(),
        },
    );
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::FileCollected {
            request_id: 42,
            relative_path: "../../Bai2.docx".into(),
            data: b"de".to_vec(),
        },
    );
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::ActionAck {
            request_id: 42,
            ok: true,
            summary: "Đã thu 2 tệp (5 bytes) từ 'NopBai'".into(),
        },
    );
    assert!(wait_until(1500, || snap(&server)
        .last_collect_summary
        .contains("Đã thu 2 tệp")));
    let s = snap(&server);
    assert!(s.collected_dir.contains("BaiDaThu"), "{}", s.collected_dir);
    assert!(
        s.collected_dir.contains("Phòng Tin 1"),
        "{}",
        s.collected_dir
    );
    assert!(s.collected_dir.ends_with("_MAY01"), "{}", s.collected_dir);
    assert!(
        s.last_collect_summary.contains("5 bytes"),
        "{}",
        s.last_collect_summary
    );
    assert!(
        s.last_collect_summary.contains(&s.collected_dir),
        "{}",
        s.last_collect_summary
    );
    assert!(PathBuf::from(&s.collected_dir)
        .join("Nhom1")
        .join("Bai1.docx")
        .exists());
    assert!(PathBuf::from(&s.collected_dir).join("Bai2.docx").exists());
    assert_eq!(
        server.collected_open_target(),
        PathBuf::from(&s.collected_dir)
    );

    // Collect with 0 files: clear warning, previous dir kept.
    server
        .send_to_station(
            "MAY01",
            &TeacherPacket::CollectFiles {
                request_id: 43,
                source_dir: "NopBai".into(),
                max_bytes: 1_000_000,
            },
        )
        .unwrap();
    let _ = recv_teacher(&mut client, &mut session);
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::ActionAck {
            request_id: 43,
            ok: true,
            summary: "Đã thu 0 tệp (0 bytes) từ 'NopBai'".into(),
        },
    );
    assert!(wait_until(1000, || snap(&server)
        .last_collect_summary
        .contains("0 tệp")));
    let s2 = snap(&server);
    assert!(
        s2.last_collect_summary.contains("⚠"),
        "{}",
        s2.last_collect_summary
    );
    assert_eq!(s2.collected_dir, s.collected_dir);
    assert!(server
        .recent_acks()
        .iter()
        .any(|(_, id, ok, text)| *id == 43 && !ok && text.contains("0 tệp")));

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn exam_collect_two_phase_deletes_only_after_verified_receipt() {
    let dir = temp_data_dir("examcollect");
    // Giáo viên chọn thư mục thu riêng: bài nằm thẳng dưới đó.
    let collect_dir = dir.join("BaiKiemTra");
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin 1".into(),
        dir.clone(),
    )
    .unwrap();
    server
        .update_paths_settings(None, Some(collect_dir.to_string_lossy().into_owned()))
        .unwrap();
    let port = server.bound_tcp_port();
    let (mut client, mut session) = connect_agent(port, TEST_SECRET, "MAY01", "HS MAY01");
    assert!(wait_until(1000, || server.connected_stations().len() == 1));
    let snap = |server: &TeacherServerHandle| server.connected_stations()[0].clone();
    let recv_until =
        |client: &mut TcpStream, session: &mut SecureSession, want: &str| -> TeacherPacket {
            for _ in 0..20 {
                let packet = recv_teacher(client, session);
                let name = format!("{packet:?}");
                if name.starts_with(want) {
                    return packet;
                }
            }
            panic!("không nhận được gói {want}");
        };

    // Không có gói xóa nào tới: chỉ chấp nhận RequestThumb keepalive
    // chen ngang, mọi gói khác đều là lỗi.
    fn assert_no_delete_packet(client: &mut TcpStream, session: &mut SecureSession) {
        client
            .set_read_timeout(Some(Duration::from_millis(400)))
            .unwrap();
        for _ in 0..3 {
            match read_frame(client) {
                Err(_) => break,
                Ok(frame) => {
                    let packet = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
                    assert!(
                        matches!(packet, TeacherPacket::RequestThumb { .. }),
                        "không được gửi gói xóa, nhận: {packet:?}"
                    );
                }
            }
        }
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
    }

    // USB status từ agent cập nhật snapshot.
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::UsbLockStatus {
            locked: true,
            error: "chưa ghi được USBSTOR".into(),
        },
    );
    assert!(wait_until(1000, || snap(&server).usb_locked
        && snap(&server).usb_lock_error.contains("USBSTOR")));

    // Pha 1: thu kiểm tra 2 tệp, ack khớp số tệp/dung lượng.
    server
        .send_collect(
            Some(&["MAY01".to_string()]),
            &TeacherPacket::CollectFiles {
                request_id: 50,
                source_dir: "NopBai".into(),
                max_bytes: 1_000_000,
            },
            true,
        )
        .unwrap();
    let _ = recv_until(&mut client, &mut session, "CollectFiles");
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::FileCollected {
            request_id: 50,
            relative_path: "BaiLam.docx".into(),
            data: b"12345".to_vec(),
        },
    );
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::FileCollected {
            request_id: 50,
            relative_path: "Nhom1/Bai2.py".into(),
            data: b"abc".to_vec(),
        },
    );
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::ActionAck {
            request_id: 50,
            ok: true,
            summary: "Đã thu 2 tệp (8 bytes) từ 'NopBai'".into(),
        },
    );
    // Pha 2: chỉ lúc này gói xóa mới được gửi, đúng danh sách đã thu.
    match recv_until(&mut client, &mut session, "DeleteCollectedFiles") {
        TeacherPacket::DeleteCollectedFiles {
            request_id,
            source_dir,
            relative_paths,
            checks,
        } => {
            assert_eq!(request_id, 50 | (1u64 << 63));
            assert_eq!(source_dir, "NopBai");
            assert_eq!(relative_paths, vec!["BaiLam.docx", "Nhom1/Bai2.py"]);
            // checks song song: size + SHA-256 dữ liệu đã nhận.
            assert_eq!(
                checks,
                vec![
                    (5, hex_encode(&sha256(b"12345"))),
                    (3, hex_encode(&sha256(b"abc"))),
                ]
            );
        }
        other => panic!("Expected DeleteCollectedFiles, got {other:?}"),
    }
    let s = snap(&server);
    assert!(
        s.collected_dir
            .starts_with(&collect_dir.to_string_lossy().into_owned()),
        "{}",
        s.collected_dir
    );
    assert!(!s.collected_dir.contains("BaiDaThu"), "{}", s.collected_dir);
    assert!(
        s.last_collect_summary.contains("kiểm chứng đủ 2 tệp"),
        "{}",
        s.last_collect_summary
    );
    assert_eq!(
        server.collected_open_target(),
        PathBuf::from(&s.collected_dir)
    );
    // Agent ack đã xóa: nhật ký ghi rõ.
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::ActionAck {
            request_id: 50 | (1u64 << 63),
            ok: true,
            summary: "Chế độ kiểm tra: đã xóa 2/2 tệp đã thu trong Desktop\\NopBai".into(),
        },
    );
    assert!(wait_until(1000, || server
        .recent_acks()
        .iter()
        .any(|(_, _, ok, text)| *ok && text.contains("đã xóa 2/2 tệp"))));

    // Thu rỗng ở chế độ kiểm tra: tuyệt đối không gửi gói xóa.
    server
        .send_collect(
            Some(&["MAY01".to_string()]),
            &TeacherPacket::CollectFiles {
                request_id: 51,
                source_dir: "NopBai".into(),
                max_bytes: 1_000_000,
            },
            true,
        )
        .unwrap();
    let _ = recv_until(&mut client, &mut session, "CollectFiles");
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::ActionAck {
            request_id: 51,
            ok: false,
            summary: "Học sinh chưa đặt file vào Desktop\\NopBai — chưa thu được tệp nào".into(),
        },
    );
    assert!(wait_until(1000, || snap(&server)
        .last_collect_summary
        .contains("KHÔNG xóa bài")));
    assert_no_delete_packet(&mut client, &mut session);

    // Số liệu ack lệch với tệp đã lưu: không xóa.
    server
        .send_collect(
            Some(&["MAY01".to_string()]),
            &TeacherPacket::CollectFiles {
                request_id: 52,
                source_dir: "NopBai".into(),
                max_bytes: 1_000_000,
            },
            true,
        )
        .unwrap();
    let _ = recv_until(&mut client, &mut session, "CollectFiles");
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::FileCollected {
            request_id: 52,
            relative_path: "Bai3.docx".into(),
            data: b"xyz".to_vec(),
        },
    );
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::ActionAck {
            request_id: 52,
            ok: true,
            summary: "Đã thu 2 tệp (99 bytes) từ 'NopBai'".into(),
        },
    );
    assert!(wait_until(1000, || snap(&server)
        .last_collect_summary
        .contains("KHÔNG xóa bài")));
    assert_no_delete_packet(&mut client, &mut session);

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn exam_delete_decision_rejects_every_unverified_case() {
    let dir = temp_data_dir("examdecision");
    fs::create_dir_all(&dir).unwrap();
    let saved = dir.join("Bai.docx");
    fs::write(&saved, b"1234").unwrap();
    let mut session = CollectSession::new(true, "NopBai".to_string());
    session.file_count = 1;
    session.total_bytes = 4;
    session.files.push(CollectedFileRecord {
        relative_path: "Bai.docx".into(),
        saved_path: saved.clone(),
        bytes: 4,
        sha256_hex: hex_encode(&sha256(b"1234")),
    });
    assert_eq!(
        exam_delete_decision(true, "Đã thu 1 tệp (4 bytes) từ 'NopBai'", &session).unwrap(),
        (
            vec!["Bai.docx".to_string()],
            vec![(4, hex_encode(&sha256(b"1234")))]
        )
    );
    // Ack lỗi, thu rỗng, lệch dung lượng, lưu lỗi, sai thư mục nguồn.
    assert!(exam_delete_decision(false, "Đã thu 1 tệp (4 bytes)", &session).is_err());
    assert!(exam_delete_decision(true, "Đã thu 1 tệp (9 bytes)", &session).is_err());
    assert!(exam_delete_decision(true, "không rõ", &session).is_err());
    let mut empty = CollectSession::new(true, "NopBai".to_string());
    assert!(exam_delete_decision(true, "Đã thu 0 tệp (0 bytes)", &empty).is_err());
    empty.save_error = true;
    assert!(exam_delete_decision(true, "Đã thu 0 tệp (0 bytes)", &empty).is_err());
    let mut wrong_dir = session.clone();
    wrong_dir.source_dir = "BaiTap".to_string();
    assert!(exam_delete_decision(true, "Đã thu 1 tệp (4 bytes)", &wrong_dir).is_err());
    // Tệp đã lưu bị mất/sai dung lượng trên máy giáo viên.
    fs::write(&saved, b"12").unwrap();
    assert!(exam_delete_decision(true, "Đã thu 1 tệp (4 bytes)", &session).is_err());
    // Cùng dung lượng nhưng khác nội dung cũng bị từ chối (SHA-256).
    fs::write(&saved, b"9999").unwrap();
    assert!(exam_delete_decision(true, "Đã thu 1 tệp (4 bytes)", &session).is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn file_collected_only_for_pending_request_of_that_station_and_capped() {
    let dir = temp_data_dir("collectguard");
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin 1".into(),
        dir.clone(),
    )
    .unwrap();
    let port = server.bound_tcp_port();
    let (mut c1, mut s1) = connect_agent(port, TEST_SECRET, "MAY01", "HS 1");
    let (mut c2, mut s2) = connect_agent(port, TEST_SECRET, "MAY02", "HS 2");
    assert!(wait_until(1000, || server.connected_stations().len() == 2));

    // Chưa có lệnh thu nào: tệp tự gửi bị từ chối, không ghi đĩa.
    send_agent(
        &mut c1,
        &mut s1,
        &AgentPacket::FileCollected {
            request_id: 999,
            relative_path: "TuGui.docx".into(),
            data: b"evil".to_vec(),
        },
    );
    assert!(wait_until(1000, || server.recent_acks().iter().any(
        |(_, id, ok, text)| *id == 999 && !ok && text.contains("không thuộc yêu cầu")
    )));
    assert!(server
        .connected_stations()
        .iter()
        .all(|st| st.collected_files.is_empty()));

    // Giáo viên chỉ thu của MAY01 (request 60): MAY02 gửi cùng
    // request_id vẫn bị từ chối vì không phải phiên của máy đó.
    server
        .send_collect(
            Some(&["MAY01".to_string()]),
            &TeacherPacket::CollectFiles {
                request_id: 60,
                source_dir: "NopBai".into(),
                max_bytes: MAX_COLLECT_BYTES,
            },
            false,
        )
        .unwrap();
    send_agent(
        &mut c2,
        &mut s2,
        &AgentPacket::FileCollected {
            request_id: 60,
            relative_path: "SaiMay.docx".into(),
            data: b"evil".to_vec(),
        },
    );
    assert!(wait_until(1000, || server
        .recent_acks()
        .iter()
        .filter(|(_, id, ok, _)| *id == 60 && !ok)
        .count()
        >= 1));
    assert!(server
        .connected_stations()
        .iter()
        .all(|st| st.collected_files.is_empty()));

    // Trần 500 MB mỗi phiên: giả lập đã nhận gần trần, tệp vượt bị
    // từ chối + báo, tệp vừa đúng trần thì nhận.
    {
        let mut guard = server.shared.stations.lock().unwrap();
        let session = guard
            .get_mut("MAY01")
            .unwrap()
            .collect_sessions
            .get_mut(&60)
            .unwrap();
        session.total_bytes = MAX_COLLECT_BYTES - 2;
    }
    send_agent(
        &mut c1,
        &mut s1,
        &AgentPacket::FileCollected {
            request_id: 60,
            relative_path: "VuotTran.docx".into(),
            data: b"123".to_vec(),
        },
    );
    assert!(wait_until(1000, || server.recent_acks().iter().any(
        |(_, id, ok, text)| *id == 60 && !ok && text.contains("vượt trần")
    )));
    send_agent(
        &mut c1,
        &mut s1,
        &AgentPacket::FileCollected {
            request_id: 60,
            relative_path: "VuaTran.docx".into(),
            data: b"12".to_vec(),
        },
    );
    assert!(wait_until(1000, || server
        .connected_stations()
        .iter()
        .find(|st| st.machine_id == "MAY01")
        .map(|st| st.collected_files.len() == 1)
        .unwrap_or(false)));
    {
        let guard = server.shared.stations.lock().unwrap();
        let session = guard
            .get("MAY01")
            .unwrap()
            .collect_sessions
            .get(&60)
            .unwrap();
        assert_eq!(session.total_bytes, MAX_COLLECT_BYTES);
        assert_eq!(session.files.len(), 1);
        assert_eq!(session.files[0].sha256_hex, hex_encode(&sha256(b"12")));
    }

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn attendance_edit_only_updates_display_for_current_period_and_room() {
    let now = LocalDateTime::new("2026-12-29", "09:00:00").unwrap();
    let mut entry = AttendanceEntry {
        id: "x".into(),
        room: "Phòng Tin 1".into(),
        class_name: "7A9".into(),
        date: "2026-12-29".into(),
        period: period_for_time(9, 0),
        machine_id: "MAY01".into(),
        machine_number: "1".into(),
        user_name: "hs".into(),
        student_name: "Nguyễn Văn A".into(),
        checked_at: "2026-12-29T09:00:00".into(),
        updated_at: String::new(),
    };
    assert!(attendance_edit_updates_display(&entry, &now, "Phòng Tin 1"));
    // Tiết cũ cùng ngày/phòng: không ghi đè tên tiết hiện tại.
    entry.period = period_for_time(7, 0);
    assert!(!attendance_edit_updates_display(
        &entry,
        &now,
        "Phòng Tin 1"
    ));
    // Đúng tiết nhưng phòng khác / ngày khác: cũng không.
    entry.period = period_for_time(9, 0);
    assert!(!attendance_edit_updates_display(
        &entry,
        &now,
        "Phòng Tin 2"
    ));
    entry.date = "2026-12-28".into();
    assert!(!attendance_edit_updates_display(
        &entry,
        &now,
        "Phòng Tin 1"
    ));
}

#[test]
fn exam_collect_with_old_agent_sends_legacy_delete_without_checks() {
    // Agent cũ (Hello không cờ khả năng): teacher mới vẫn thu kiểm
    // tra được, gói xóa gửi dạng cũ không checks (agent cũ decode
    // được, xóa theo đường dẫn) thay vì byte thừa ngắt phiên.
    let dir = temp_data_dir("examoldagent");
    fs::create_dir_all(&dir).unwrap();
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin 1".into(),
        dir.clone(),
    )
    .unwrap();
    let port = server.bound_tcp_port();
    let (mut client, mut session) =
        connect_agent_with_capabilities(port, TEST_SECRET, "MAY01", "HS MAY01", 0);
    assert!(wait_until(1000, || server.connected_stations().len() == 1));
    server
        .send_collect(
            Some(&["MAY01".to_string()]),
            &TeacherPacket::CollectFiles {
                request_id: 70,
                source_dir: "NopBai".into(),
                max_bytes: 1_000_000,
            },
            true,
        )
        .unwrap();
    // Bỏ qua CollectFiles (+ SetBubble/keepalive chen ngang).
    loop {
        if matches!(
            recv_teacher(&mut client, &mut session),
            TeacherPacket::CollectFiles { .. }
        ) {
            break;
        }
    }
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::FileCollected {
            request_id: 70,
            relative_path: "BaiLam.txt".into(),
            data: b"bai lam".to_vec(),
        },
    );
    send_agent(
        &mut client,
        &mut session,
        &AgentPacket::ActionAck {
            request_id: 70,
            ok: true,
            summary: "Đã thu 1 tệp (7 bytes) từ 'NopBai'".into(),
        },
    );
    loop {
        match recv_teacher(&mut client, &mut session) {
            TeacherPacket::DeleteCollectedFiles {
                relative_paths,
                checks,
                ..
            } => {
                assert_eq!(relative_paths, vec!["BaiLam.txt"]);
                assert!(
                    checks.is_empty(),
                    "agent cũ không được nhận checks: {checks:?}"
                );
                break;
            }
            TeacherPacket::RequestThumb { .. } => continue,
            other => panic!("Expected DeleteCollectedFiles, got {other:?}"),
        }
    }
    // Phiên còn nguyên sau gói xóa dạng cũ.
    assert!(wait_until(1000, || server
        .connected_stations()
        .iter()
        .any(|st| st.last_collect_summary.contains("agent cũ"))));
    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn oversized_teacher_packet_is_rejected_before_seal_counter_advances() {
    // Gói vượt MAX_FRAME_BYTES phải bị từ chối trước seal(): counter
    // AEAD không tăng nên gói hợp lệ gửi ngay sau vẫn xác thực được
    // phía agent (không lệch counter, không ngắt phiên).
    let dir = temp_data_dir("oversizepacket");
    fs::create_dir_all(&dir).unwrap();
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin 1".into(),
        dir.clone(),
    )
    .unwrap();
    let port = server.bound_tcp_port();
    let (mut client, mut session) = connect_agent(port, TEST_SECRET, "MAY01", "HS MAY01");
    assert!(wait_until(1000, || server.connected_stations().len() == 1));
    let huge = TeacherPacket::PushFile {
        request_id: 1,
        dest_subdir: String::new(),
        filename: "big.bin".into(),
        data: vec![0u8; MAX_FRAME_BYTES],
        open_mode: 0,
        open_subdir: String::new(),
    };
    let err = server.send_to_station("MAY01", &huge).unwrap_err();
    assert!(err.contains("vượt quá giới hạn"), "{err}");
    // Gói nhỏ gửi tiếp phải tới nơi và giải mã được (counter khớp).
    server
        .send_to_station("MAY01", &TeacherPacket::RequestThumb { request_id: 42 })
        .unwrap();
    loop {
        match recv_teacher(&mut client, &mut session) {
            TeacherPacket::RequestThumb { request_id: 42 } => break,
            TeacherPacket::RequestThumb { .. } => continue,
            other => panic!("Expected RequestThumb 42, got {other:?}"),
        }
    }
    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn layout_is_per_room_legacy_migrates_and_switch_clears_room_state() {
    const KEY2: &str = "derived-key-phong-2-0123456789abcdef";
    let dir = temp_data_dir("layoutrooms");
    fs::create_dir_all(&dir).unwrap();
    // Sơ đồ chung của bản cũ.
    fs::write(dir.join("room_layout.json"), "{\"rows\":[\"cu\"]}").unwrap();
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin 1".into(),
        dir.clone(),
    )
    .unwrap();
    // Phòng đầu tiên nhận sơ đồ cũ về tệp riêng của mình.
    assert_eq!(
        server.load_layout_json().as_deref(),
        Some("{\"rows\":[\"cu\"]}")
    );
    assert!(
        !dir.join("room_layout.json").exists(),
        "tệp chung cũ đã migrate"
    );
    assert!(layout_path(&dir, "Phòng Tin 1").exists());
    server.save_layout_json("{\"rows\":[\"phong1\"]}").unwrap();

    // Trạng thái tạm của phòng 1.
    let room1_generation = active_room_snapshot(&server.shared).generation;
    push_classroom_log(
        &server.shared,
        room1_generation,
        "MAY01",
        1,
        true,
        "ack phòng 1".into(),
    );
    assert_eq!(server.recent_acks().len(), 1);
    *server.shared.latest_collected_dir.lock().unwrap() =
        Some((room1_generation, dir.join("BaiDaThu").join("Phòng Tin 1")));
    server.shared.recent_violations.lock().unwrap().push((
        room1_generation,
        SafetyViolationEvent {
            timestamp_iso: "2026-12-29T07:00:00Z".into(),
            machine_id: "MAY01".into(),
            student_name: "A".into(),
            category: ViolationCategory::BlockedGame,
            matched_rule: "game".into(),
            detail: "x".into(),
            auto_locked: false,
            process_terminated: false,
        },
    ));

    // Chuyển phòng: trạng thái tạm bị xóa, sơ đồ phòng 2 trống
    // (không mang sơ đồ phòng 1 sang).
    server.switch_room("Phòng Tin 2", KEY2).unwrap();
    assert!(server.recent_acks().is_empty());
    assert!(server.recent_violations().is_empty());
    assert!(server.shared.latest_collected_dir.lock().unwrap().is_none());
    assert_eq!(server.load_layout_json(), None);
    // Gói FileCollected/SafetyViolation của phòng 1 ghi xong SAU khi
    // đã chuyển phòng (gắn generation cũ) không được hiện trong
    // phòng 2: recent_violations lọc theo generation, thư mục thu
    // gần nhất của phòng cũ không thành của phòng mới.
    server.shared.recent_violations.lock().unwrap().push((
        room1_generation,
        SafetyViolationEvent {
            timestamp_iso: "2026-12-29T07:01:00Z".into(),
            machine_id: "MAY01".into(),
            student_name: "A".into(),
            category: ViolationCategory::BlockedGame,
            matched_rule: "game".into(),
            detail: "gói ghi dở của phòng cũ".into(),
            auto_locked: false,
            process_terminated: false,
        },
    ));
    assert!(server.recent_violations().is_empty());
    // Ack của phòng 1 ghi xong SAU khi đã chuyển phòng (gói xử lý
    // dở, gắn generation cũ) không lọt vào /api/acks phòng 2;
    // ack đúng generation phòng 2 thì hiện bình thường.
    push_classroom_log(
        &server.shared,
        room1_generation,
        "MAY01",
        2,
        true,
        "ack ghi dở của phòng cũ".into(),
    );
    assert!(
        server.recent_acks().is_empty(),
        "ack phòng cũ không hiện trong phòng mới"
    );
    let room2_generation = active_room_snapshot(&server.shared).generation;
    push_classroom_log(
        &server.shared,
        room2_generation,
        "MAY02",
        3,
        true,
        "ack phòng 2".into(),
    );
    let acks = server.recent_acks();
    assert_eq!(acks.len(), 1);
    assert_eq!(acks[0].3, "ack phòng 2");
    let stale_dir = dir.join("BaiDaThu").join("Phòng Tin 1").join("cu");
    fs::create_dir_all(&stale_dir).unwrap();
    *server.shared.latest_collected_dir.lock().unwrap() =
        Some((room1_generation, stale_dir.clone()));
    assert_ne!(server.collected_open_target(), stale_dir);
    server.save_layout_json("{\"rows\":[\"phong2\"]}").unwrap();
    assert_ne!(
        layout_path(&dir, "Phòng Tin 1"),
        layout_path(&dir, "Phòng Tin 2")
    );

    // Quay lại phòng 1: sơ đồ phòng 1 còn nguyên.
    server.switch_room("Phòng Tin 1", TEST_SECRET).unwrap();
    assert_eq!(
        server.load_layout_json().as_deref(),
        Some("{\"rows\":[\"phong1\"]}")
    );

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn machine_number_persists_per_room_and_bubble_pushed_on_reconnect() {
    let dir = temp_data_dir("machinenum");
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin 1".into(),
        dir.clone(),
    )
    .unwrap();
    let port = server.bound_tcp_port();

    // Assign while offline: saved, nothing sent.
    assert_eq!(server.assign_machine_number("MAY07", "07").unwrap(), 0);
    assert!(server.assign_machine_number("MAY07", "").is_err());
    assert!(server.assign_machine_number("MAY07", "07<script>").is_err());
    assert!(dir.join("machine_numbers.tsv").exists());

    // Connect: bubble auto-pushed with saved number, chat off.
    let (mut client, mut session) = connect_agent(port, TEST_SECRET, "MAY07", "HS MAY07");
    assert!(wait_until(1000, || server.connected_stations().len() == 1));
    let frame = read_frame(&mut client).unwrap();
    let packet = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
    assert_eq!(
        packet,
        TeacherPacket::SetBubble {
            request_id: 0,
            enabled: true,
            locked: false,
            machine_number: "07".into(),
            chat_enabled: false,
        }
    );
    // Máy học sinh đã nhận gói bong bóng; trạng thái phía giáo viên
    // được áp ngay sau khi ghi socket nên chờ nó cập nhật thay vì đọc
    // tức thì (đua với luồng kết nối khi máy tải nặng).
    assert!(wait_until(1000, || {
        server
            .connected_stations()
            .first()
            .map(|snap| snap.bubble_enabled && !snap.chat_enabled)
            .unwrap_or(false)
    }));
    let snap = server.connected_stations()[0].clone();
    assert_eq!(snap.machine_number, "07");
    assert!(snap.bubble_enabled && !snap.chat_enabled);
    // Rule defaults mirror always-on SafeGuard.
    assert!(!snap.internet_lock && snap.app_lock && snap.sensitive_keywords && snap.coccoc_lock);

    // Edit while online: pushed immediately, snapshot updated.
    assert_eq!(server.assign_machine_number("MAY07", "07B").unwrap(), 1);
    let frame = read_frame(&mut client).unwrap();
    let packet = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
    assert!(
        matches!(packet, TeacherPacket::SetBubble { ref machine_number, .. } if machine_number == "07B")
    );
    assert_eq!(server.connected_stations()[0].machine_number, "07B");

    // Rules: partial update merges into one full SetRules (tag 118)
    // per station; stored state follows what was sent.
    server
        .send_rules(
            Some(&["MAY07".to_string()]),
            60,
            Some(true),
            None,
            Some(false),
            None,
        )
        .unwrap();
    let frame = read_frame(&mut client).unwrap();
    let packet = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
    assert_eq!(
        packet,
        TeacherPacket::SetRules {
            request_id: 60,
            internet_lock: true,
            app_lock: true,
            sensitive_keywords: false,
            coccoc_lock: true,
        }
    );
    let snap = server.connected_stations()[0].clone();
    assert!(snap.internet_lock && !snap.sensitive_keywords && snap.app_lock && snap.coccoc_lock);
    // Toggling the remaining rules works the same way.
    server
        .send_rules(
            Some(&["MAY07".to_string()]),
            61,
            None,
            Some(false),
            None,
            Some(false),
        )
        .unwrap();
    let frame = read_frame(&mut client).unwrap();
    let packet = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
    assert_eq!(
        packet,
        TeacherPacket::SetRules {
            request_id: 61,
            internet_lock: true,
            app_lock: false,
            sensitive_keywords: false,
            coccoc_lock: false,
        }
    );
    let snap = server.connected_stations()[0].clone();
    assert!(snap.internet_lock && !snap.app_lock && !snap.sensitive_keywords && !snap.coccoc_lock);

    // Persistence survives a fresh load from disk, scoped by room.
    let loaded = load_machine_numbers(&dir);
    assert_eq!(
        loaded
            .get(&("Phòng Tin 1".to_string(), "MAY07".to_string()))
            .map(|v| v.as_str()),
        Some("07B")
    );
    assert!(!loaded.contains_key(&("Phòng Khác".to_string(), "MAY07".to_string())));

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn machine_number_stale_snapshot_does_not_overwrite_newer() {
    // Ghi đĩa ngoài khóa: bản chụp cũ (seq 1) ghi chậm, commit sau
    // bản mới (seq 2) thì bị bỏ, không ghi ngược mất số máy mới.
    let dir = temp_data_dir("machinenumseq");
    fs::create_dir_all(&dir).unwrap();
    let persisted = Mutex::new(0u64);
    let map = |number: &str| {
        BTreeMap::from([(
            ("Phòng Tin 1".to_string(), "MAY01".to_string()),
            number.to_string(),
        )])
    };
    let tmp_old = write_machine_numbers_tmp(&dir, &map("01"), 1).unwrap();
    let tmp_new = write_machine_numbers_tmp(&dir, &map("02"), 2).unwrap();
    assert!(commit_machine_numbers_tmp(&dir, &tmp_new, 2, &persisted).unwrap());
    assert!(!commit_machine_numbers_tmp(&dir, &tmp_old, 1, &persisted).unwrap());
    assert!(!tmp_old.exists(), "tệp tạm bản cũ được dọn");
    let loaded = load_machine_numbers(&dir);
    assert_eq!(
        loaded
            .get(&("Phòng Tin 1".to_string(), "MAY01".to_string()))
            .map(|v| v.as_str()),
        Some("02")
    );
    // Rename lỗi (đích nằm dưới một tệp thường, không phải thư
    // mục): tệp tạm `.tmp.{seq}` phải được dọn và seq đã lưu
    // không tăng, để lần lưu sau thử lại được.
    let not_a_dir = dir.join("khong-phai-thu-muc");
    fs::write(&not_a_dir, b"x").unwrap();
    let tmp_fail = write_machine_numbers_tmp(&dir, &map("03"), 3).unwrap();
    assert!(commit_machine_numbers_tmp(&not_a_dir, &tmp_fail, 3, &persisted).is_err());
    assert!(!tmp_fail.exists(), "tệp tạm được dọn khi rename lỗi");
    assert_eq!(
        *persisted.lock().unwrap(),
        2,
        "seq đã lưu không tăng khi rename lỗi"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn collected_open_target_and_snapshot_follow_room_generation() {
    const KEY2: &str = "derived-key-phong-2-0123456789abcdef";
    let dir = temp_data_dir("collectgen");
    // Thư mục thu phòng 2 tạo trước, phòng 1 tạo sau (mtime mới
    // hơn): sau khi chuyển sang phòng 2, quét đĩa vẫn chỉ được
    // trả thư mục của phòng 2.
    let room2_session = dir
        .join("BaiDaThu")
        .join("Phòng Tin 2")
        .join("2026-12-29")
        .join("090000_MAY01");
    fs::create_dir_all(&room2_session).unwrap();
    let room1_session = dir
        .join("BaiDaThu")
        .join("Phòng Tin 1")
        .join("2026-12-29")
        .join("100000_MAY01");
    fs::create_dir_all(&room1_session).unwrap();

    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin 1".into(),
        dir.clone(),
    )
    .unwrap();
    assert_eq!(server.collected_open_target(), room1_session);
    server.switch_room("Phòng Tin 2", KEY2).unwrap();
    assert_eq!(server.collected_open_target(), room2_session);

    // Máy thuộc generation cũ còn sót trong map (khoảng đua lúc
    // chuyển phòng) không hiện trong snapshot/thumb phòng mới.
    let port = server.bound_tcp_port();
    let (_client, _session) = connect_agent(port, KEY2, "MAY01", "HS MAY01");
    assert!(wait_until(1000, || server.connected_stations().len() == 1));
    {
        let mut guard = server.shared.stations.lock().unwrap();
        let st = guard.get_mut("MAY01").unwrap();
        st.collected_dir = room1_session.to_string_lossy().into_owned();
        st.room_generation -= 1;
    }
    assert!(server.connected_stations().is_empty());
    assert!(server.latest_thumb("MAY01").is_none());

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn parallel_fanout_does_not_block_fast_stations_and_preserves_counts() {
    let dir = temp_data_dir("parallel_fanout");
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Song Song".into(),
        dir.clone(),
    )
    .unwrap();
    let port = server.bound_tcp_port();

    let (mut c1, mut s1) = connect_agent(port, TEST_SECRET, "MAY01", "HS 1");
    let (mut c2, mut s2) = connect_agent(port, TEST_SECRET, "MAY02", "HS 2");
    let (mut c3, mut s3) = connect_agent(port, TEST_SECRET, "MAY03", "HS 3");
    let (c4, mut s4) = connect_agent(port, TEST_SECRET, "MAY04", "HS 4");
    assert!(wait_until(2000, || server.connected_stations().len() == 4));

    // single-station snapshot
    let snap2 = server.station_snapshot("MAY02").expect("MAY02 snapshot");
    assert_eq!(snap2.machine_id, "MAY02");
    assert_eq!(snap2.student_name, "HS 2");
    assert!(server.station_snapshot("MAY99").is_none());

    // zero-copy Arc sharing for latest_thumb_shared
    let img = vec![0xFFu8, 0xD8, 0xFF, 0xD9];
    send_agent(
        &mut c1,
        &mut s1,
        &AgentPacket::ScreenThumb {
            width: 16,
            height: 16,
            format: "jpeg".to_string(),
            image_bytes: img.clone(),
        },
    );
    assert!(wait_until(1000, || server
        .latest_thumb_shared("MAY01")
        .is_some()));
    let t_a = server.latest_thumb_shared("MAY01").unwrap();
    let t_b = server.latest_thumb_shared("MAY01").unwrap();
    assert!(Arc::ptr_eq(&t_a, &t_b));
    assert_eq!(t_a.0, "jpeg");
    assert_eq!(t_a.1, img);

    // Close c4 to simulate a broken socket; other 3 stations still receive cleanly
    let _ = c4.shutdown(Shutdown::Both);
    drop(c4);

    let pkt = TeacherPacket::RequestThumb { request_id: 777 };
    let ids = vec![
        "MAY01".to_string(),
        "MAY02".to_string(),
        "MAY01".to_string(), // duplicate ignored
        "MAY99".to_string(), // offline ignored
        "MAY03".to_string(),
    ];
    let sent_targets = server.send_to_targets(&ids, &pkt).expect("send_to_targets");
    assert_eq!(sent_targets, 3);
    for (c, s) in [(&mut c1, &mut s1), (&mut c2, &mut s2), (&mut c3, &mut s3)] {
        c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let got = recv_teacher(c, s);
        assert!(matches!(
            got,
            TeacherPacket::RequestThumb { request_id: 777 }
        ));
    }
    let _ = &mut s4;

    let sent_all = server
        .send_to_all(&TeacherPacket::RequestThumb { request_id: 778 })
        .expect("send_to_all");
    assert!(sent_all >= 3);
    for (c, s) in [(&mut c1, &mut s1), (&mut c2, &mut s2), (&mut c3, &mut s3)] {
        let got = recv_teacher(c, s);
        assert!(matches!(
            got,
            TeacherPacket::RequestThumb { request_id: 778 }
        ));
    }

    // Verify parallel_map_bounded preserves order and executes concurrently
    let active = AtomicUsize::new(0);
    let peak = AtomicUsize::new(0);
    let out = parallel_map_bounded(vec![0, 1, 2, 3], 4, |v| {
        let cur = active.fetch_add(1, Ordering::SeqCst) + 1;
        let mut prev = peak.load(Ordering::SeqCst);
        while cur > prev {
            match peak.compare_exchange_weak(prev, cur, Ordering::SeqCst, Ordering::SeqCst) {
                Ok(_) => break,
                Err(p) => prev = p,
            }
        }
        thread::sleep(Duration::from_millis(60));
        active.fetch_sub(1, Ordering::SeqCst);
        *v * 10
    });
    assert_eq!(out, vec![0, 10, 20, 30]);
    assert!(
        peak.load(Ordering::SeqCst) >= 2,
        "expected concurrent execution"
    );

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn teacher_broadcast_sends_start_frames_stop_and_skips_legacy_agent() {
    use qlpm_common::wire::BROADCAST_MODE_LOCKED;

    let dir = temp_data_dir("bc_teacher");
    fs::create_dir_all(&dir).unwrap();
    let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
    let port = server.bound_tcp_port();

    let (mut c_new, mut s_new) = connect_agent(port, TEST_SECRET, "MAY01", "An");
    let (mut c_old, mut s_old) = connect_agent_with_capabilities(
        port,
        TEST_SECRET,
        "MAY02",
        "Binh",
        AGENT_CAP_DELETE_COLLECTED_CHECKS,
    );
    assert!(wait_until(2000, || server.connected_stations().len() == 2));

    let status = server
        .start_broadcast(
            10,
            BroadcastSource::Teacher { monitor_index: 0 },
            BROADCAST_MODE_LOCKED,
            10,
            BroadcastProfile::Slide,
            None,
            false,
            Some("Bài giảng Tin"),
        )
        .expect("start teacher broadcast");
    assert!(status.active);
    assert_eq!(status.compatible_count, 1);
    assert_eq!(status.unsupported_count, 1);

    c_new
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let first = recv_teacher(&mut c_new, &mut s_new);
    match first {
        TeacherPacket::BroadcastStart {
            mode, label, fps, ..
        } => {
            assert_eq!(mode, BROADCAST_MODE_LOCKED);
            assert_eq!(label, "Bài giảng Tin");
            assert_eq!(fps, 10);
        }
        other => panic!("Expected BroadcastStart, got {other:?}"),
    }

    let frame = recv_teacher(&mut c_new, &mut s_new);
    match frame {
        TeacherPacket::BroadcastFrame {
            seq,
            width,
            height,
            jpeg_bytes,
        } => {
            assert!(seq >= 1);
            assert!(width > 0 && height > 0);
            assert!(jpeg_bytes.starts_with(&[0xFF, 0xD8]));
        }
        other => panic!("Expected BroadcastFrame, got {other:?}"),
    }

    // Legacy agent without AGENT_CAP_BROADCAST_VIEWER must not receive broadcast packets
    // (ignore the automatic SetBubble pushed on initial connect).
    c_old
        .set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    while let Ok(raw) = read_frame(&mut c_old) {
        let pt = s_old.open(&raw).unwrap();
        let pkt = TeacherPacket::decode(&pt).unwrap();
        assert!(
            !matches!(
                pkt,
                TeacherPacket::BroadcastStart { .. }
                    | TeacherPacket::BroadcastFrame { .. }
                    | TeacherPacket::BroadcastStop { .. }
            ),
            "legacy agent must not receive broadcast packet: {pkt:?}"
        );
    }

    // Vừa dừng vừa đọc liên tục: khung JPEG lớn có thể lấp đầy bộ đệm TCP, nếu
    // không đọc thì ghi BroadcastStop sẽ bị chặn (không phải lỗi sản phẩm).
    let mut got_stop = false;
    std::thread::scope(|scope| {
        let stopper = scope.spawn(|| server.stop_broadcast(11));
        let mut seen: Vec<String> = Vec::new();
        // Đọc tuần tự mọi khung (bỏ qua BroadcastFrame) để không lệch bộ đếm AEAD.
        for _ in 0..400 {
            let Ok(raw) = read_frame(&mut c_new) else {
                break;
            };
            let pt = match s_new.open(&raw) {
                Ok(pt) => pt,
                Err(e) => panic!(
                    "open lỗi sau {} gói ({}); len={}; đã thấy: {:?}",
                    seen.len(),
                    e,
                    raw.len(),
                    seen
                ),
            };
            seen.push(
                TeacherPacket::decode(&pt)
                    .map(|p| format!("{p:?}").chars().take(24).collect::<String>())
                    .unwrap_or_else(|e| format!("decode-err:{e}")),
            );
            if let Ok(TeacherPacket::BroadcastStop { request_id: 11 }) = TeacherPacket::decode(&pt)
            {
                got_stop = true;
                break;
            }
        }
        assert!(!stopper.join().unwrap().active);
    });
    assert!(got_stop, "expected BroadcastStop on compatible agent");

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn exhibit_student_relays_raw_jpeg_without_reencoding_and_excludes_source() {
    use qlpm_common::wire::BROADCAST_MODE_WINDOW;

    let dir = temp_data_dir("bc_exhibit");
    fs::create_dir_all(&dir).unwrap();
    let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
    let port = server.bound_tcp_port();

    let (mut c_src, mut s_src) = connect_agent(port, TEST_SECRET, "MAY01", "Nguồn");
    let (mut c_dst, mut s_dst) = connect_agent(port, TEST_SECRET, "MAY02", "Đích");
    assert!(wait_until(2000, || server.connected_stations().len() == 2));

    let status = server
        .start_broadcast(
            20,
            BroadcastSource::Student {
                machine_id: "MAY01".to_string(),
            },
            BROADCAST_MODE_WINDOW,
            10,
            BroadcastProfile::Slide,
            None,
            // Yêu cầu tiếng khi chiếu bài mẫu: bỏ qua tiếng, báo rõ
            // trong trạng thái, hình vẫn chiếu như thường.
            true,
            None,
        )
        .expect("start exhibit broadcast");
    assert!(status.active);
    assert_eq!(status.kind, "student");
    assert_eq!(status.compatible_count, 1);
    assert!(!status.audio_enabled);
    assert!(!status.audio_active);
    assert!(
        status.audio_error.contains("bài mẫu"),
        "{}",
        status.audio_error
    );

    // Source receives HD SetStreamMode, NOT BroadcastStart.
    c_src
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    match recv_teacher(&mut c_src, &mut s_src) {
        TeacherPacket::SetStreamMode { hd: true, .. } => {}
        other => panic!("expected SetStreamMode(hd=true) on source, got {other:?}"),
    }

    c_dst
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    match recv_teacher(&mut c_dst, &mut s_dst) {
        TeacherPacket::BroadcastStart { mode, .. } => {
            assert_eq!(mode, BROADCAST_MODE_WINDOW);
        }
        other => panic!("expected BroadcastStart on peer, got {other:?}"),
    }

    // Send unique raw JPEG bytes (marker + sentinel payload) to prove zero re-encoding.
    let raw_jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4, 5, 6, 0xFF, 0xD9];
    send_agent(
        &mut c_src,
        &mut s_src,
        &AgentPacket::ScreenThumb {
            width: 640,
            height: 360,
            format: "jpeg".to_string(),
            image_bytes: raw_jpeg.clone(),
        },
    );

    match recv_teacher(&mut c_dst, &mut s_dst) {
        TeacherPacket::BroadcastFrame {
            width,
            height,
            jpeg_bytes,
            ..
        } => {
            assert_eq!(width, 640);
            assert_eq!(height, 360);
            assert_eq!(jpeg_bytes, raw_jpeg);
        }
        other => panic!("expected relayed BroadcastFrame, got {other:?}"),
    }

    // Disconnecting source auto-stops exhibit broadcast.
    let _ = c_src.shutdown(Shutdown::Both);
    drop(c_src);
    assert!(wait_until(2000, || !server.broadcast_status().active));

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

/// Raw pairing claim exactly as the student installer sends it:
/// connect, read Challenge, send PairingClaim (no Hello), read the
/// PairingResult, connection closes. Returns the result packet.
fn pairing_claim(port: u16, secret: &str, code: &str) -> TeacherPacket {
    pairing_claim_inner(port, secret, code, true)
}

/// `real_proof=false` sends a garbage proof: used for claims the
/// server must reject as "no active code" before any PBKDF2 work, so
/// the debug test suite does not pay 600k iterations per rejection.
fn pairing_claim_inner(port: u16, secret: &str, code: &str, real_proof: bool) -> TeacherPacket {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    let server_nonce = match TeacherPacket::read_from(&mut stream).unwrap() {
        TeacherPacket::Challenge { server_nonce } => server_nonce,
        other => panic!("Expected Challenge, got {other:?}"),
    };
    let room_key = secret;
    let claim_id = format!("PAIR-{}", hex_encode(&random_bytes(8)));
    let client_nonce = hex_encode(&random_bytes(16));
    let proof = if real_proof {
        qlpm_common::pairing::pairing_claim_proof(
            room_key,
            code,
            &client_nonce,
            &server_nonce,
            &claim_id,
        )
    } else {
        "00".repeat(32)
    };
    AgentPacket::PairingClaim {
        claim_id: claim_id.clone(),
        client_nonce: client_nonce.clone(),
        proof,
    }
    .write_to(&mut stream)
    .unwrap();
    stream.flush().unwrap();
    let result = TeacherPacket::read_from(&mut stream).unwrap();
    if let TeacherPacket::PairingResult {
        accepted: true,
        server_nonce: result_nonce,
        sealed_password_hash,
        ..
    } = &result
    {
        assert_eq!(result_nonce, &server_nonce);
        let payload = qlpm_common::pairing::open_sealed_pairing_payload(
            room_key,
            code,
            &client_nonce,
            &server_nonce,
            sealed_password_hash,
        )
        .expect("sealed payload must open with the pairing code");
        assert!(qlpm_common::password::is_current_password_hash(
            &payload.password_hash
        ));
        // Khóa công khai ký cập nhật phải đi kèm để bộ cài ghim; khóa
        // riêng không bao giờ nằm trong dữ liệu niêm phong.
        let public_key = payload
            .update_public_key
            .expect("pairing payload must carry the update public key to pin");
        assert!(qlpm_common::update::is_valid_update_public_key_hex(
            &public_key
        ));
        // Hash nhận được phải đúng là hash đã lưu trên máy giáo viên
        // (kiểm tra ở thân test qua file teacher_password.conf).
    }
    result
}

#[test]
fn pairing_code_claims_password_hash_once_and_reset_cancels_code() {
    let dir = temp_data_dir("pairing");
    let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
    let port = server.bound_tcp_port();

    // No teacher password yet: no code can be generated, and a correct
    // room-code claim says exactly that (not a wrong-code rejection).
    assert!(server.generate_pairing_code().is_err());
    match pairing_claim(port, TEST_SECRET, TEST_SECRET) {
        TeacherPacket::PairingResult {
            accepted,
            reason_code,
            message,
            ..
        } => {
            assert!(!accepted);
            assert_eq!(reason_code, qlpm_common::pairing::PAIRING_PASSWORD_NOT_SET);
            assert!(message.contains("chưa đặt mật khẩu"), "{message}");
        }
        other => panic!("expected password-not-set PairingResult, got {other:?}"),
    }
    assert!(!server.teacher_password_status().password_set);
    // Confirmation mismatch and weak passwords are rejected.
    assert!(server
        .set_teacher_password("mat-khau-giao-vien-2026", "khac-nhau-2026")
        .is_err());
    assert!(server.set_teacher_password("ngan", "ngan").is_err());
    let outcome = server
        .set_teacher_password("mat-khau-giao-vien-2026", "mat-khau-giao-vien-2026")
        .unwrap();
    assert_eq!(outcome.online, 0);
    assert!(server.teacher_password_status().password_set);
    // Only the hash is persisted, never the plaintext password.
    let saved = fs::read_to_string(dir.join("teacher_password.conf")).unwrap();
    assert!(saved.contains("teacher_password_hash=qlpm3$"), "{saved}");
    assert!(!saved.contains("mat-khau-giao-vien-2026"));

    let info = server.generate_pairing_code().unwrap();
    let code = info.code.clone();
    assert_eq!(code.len(), 6);
    assert!(
        info.expires_in_secs > 0
            && info.expires_in_secs <= qlpm_common::pairing::PAIRING_CODE_TTL_SECS
    );
    let wrong = if code == "000000" { "000001" } else { "000000" };
    match pairing_claim(port, TEST_SECRET, wrong) {
        TeacherPacket::PairingResult {
            accepted,
            reason_code,
            attempts_left,
            sealed_password_hash,
            ..
        } => {
            assert!(!accepted);
            assert_eq!(reason_code, qlpm_common::pairing::PAIRING_WRONG_CODE);
            assert_eq!(attempts_left, 4);
            assert!(sealed_password_hash.is_empty());
        }
        other => panic!("expected rejected PairingResult, got {other:?}"),
    }
    // Correct code: accepted once, sealed hash verifies (helper asserts).
    match pairing_claim(port, TEST_SECRET, &code) {
        TeacherPacket::PairingResult {
            accepted,
            reason_code,
            ..
        } => {
            assert!(accepted);
            assert_eq!(reason_code, qlpm_common::pairing::PAIRING_OK);
        }
        other => panic!("expected accepted PairingResult, got {other:?}"),
    }
    // Single use: the same code can never claim again.
    match pairing_claim_inner(port, TEST_SECRET, &code, false) {
        TeacherPacket::PairingResult {
            accepted,
            reason_code,
            ..
        } => {
            assert!(!accepted);
            assert_eq!(reason_code, qlpm_common::pairing::PAIRING_NO_ACTIVE_CODE);
        }
        other => panic!("expected no-active-code PairingResult, got {other:?}"),
    }
    assert!(!server.teacher_password_status().pairing_active);

    // Resetting the password cancels a pending code.
    let code2 = server.generate_pairing_code().unwrap().code;
    server
        .set_teacher_password("mat-khau-moi-2027", "mat-khau-moi-2027")
        .unwrap();
    assert!(!server.teacher_password_status().pairing_active);
    match pairing_claim_inner(port, TEST_SECRET, &code2, false) {
        TeacherPacket::PairingResult {
            accepted,
            reason_code,
            ..
        } => {
            assert!(!accepted);
            assert_eq!(reason_code, qlpm_common::pairing::PAIRING_NO_ACTIVE_CODE);
        }
        other => panic!("expected cancelled-code PairingResult, got {other:?}"),
    }

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn h264_profile_falls_back_to_jpeg_for_unsupported_and_reports_codec() {
    use qlpm_common::wire::{
        AGENT_CAP_BROADCAST_H264, AGENT_CAP_BROADCAST_VIEWER, BROADCAST_MODE_LOCKED,
    };

    let dir = temp_data_dir("bc_h264");
    fs::create_dir_all(&dir).unwrap();
    let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
    let port = server.bound_tcp_port();

    // Máy chỉ có viewer (agent cũ hơn/không có bộ giải mã): không bao
    // giờ nhận gói H.264, luôn nhận JPEG dự phòng.
    let (mut c_jpeg, mut s_jpeg) = connect_agent_with_capabilities(
        port,
        TEST_SECRET,
        "MAY01",
        "Jpeg",
        AGENT_CAP_BROADCAST_VIEWER,
    );
    let (mut c_h264, mut s_h264) = connect_agent_with_capabilities(
        port,
        TEST_SECRET,
        "MAY02",
        "H264",
        AGENT_CAP_BROADCAST_VIEWER | AGENT_CAP_BROADCAST_H264,
    );
    assert!(wait_until(2000, || server.connected_stations().len() == 2));

    let status = server
        .start_broadcast(
            30,
            BroadcastSource::Teacher { monitor_index: 0 },
            BROADCAST_MODE_LOCKED,
            24,
            BroadcastProfile::H264,
            None,
            false,
            None,
        )
        .expect("start h264 broadcast");
    assert!(status.active);
    assert_eq!(status.profile, "h264");
    assert_eq!(status.fps, 24);
    let json = status.to_json();
    for field in [
        "\"codec\"",
        "\"codec_error\"",
        "\"bitrate_kbps\"",
        "\"h264_count\"",
        "\"jpeg_fallback_count\"",
        "\"bytes_sent\"",
        "\"keyframes_sent\"",
    ] {
        assert!(json.contains(field), "status JSON thiếu {field}: {json}");
    }

    // Máy JPEG-only: Start rồi khung JPEG, không gói H.264 nào.
    c_jpeg
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut saw_start = false;
    let mut saw_jpeg = false;
    for _ in 0..200 {
        match recv_teacher(&mut c_jpeg, &mut s_jpeg) {
            TeacherPacket::BroadcastStart { fps, .. } => {
                assert_eq!(fps, 24);
                saw_start = true;
            }
            TeacherPacket::BroadcastFrame { jpeg_bytes, .. } => {
                assert!(jpeg_bytes.starts_with(&[0xFF, 0xD8]));
                saw_jpeg = true;
                break;
            }
            other => panic!("máy không hỗ trợ H.264 nhận gói lạ: {other:?}"),
        }
    }
    assert!(saw_start && saw_jpeg);

    // Máy quảng bá H.264: trên Windows có Media Foundation nhận
    // H264Start+khung khóa; nơi không có bộ mã hóa (Linux CI) cả
    // phiên rơi về JPEG và trạng thái báo rõ jpeg-fallback.
    c_h264
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut saw_h264_frame = false;
    let mut saw_jpeg_fallback = false;
    for _ in 0..400 {
        match recv_teacher(&mut c_h264, &mut s_h264) {
            TeacherPacket::BroadcastStart { .. } | TeacherPacket::BroadcastH264Start { .. } => {}
            TeacherPacket::BroadcastH264Frame { keyframe, data, .. } => {
                assert!(!data.is_empty());
                if keyframe {
                    saw_h264_frame = true;
                    break;
                }
            }
            TeacherPacket::BroadcastFrame { jpeg_bytes, .. } => {
                assert!(jpeg_bytes.starts_with(&[0xFF, 0xD8]));
                saw_jpeg_fallback = true;
                break;
            }
            other => panic!("gói lạ trong phiên H.264: {other:?}"),
        }
    }
    assert!(saw_h264_frame || saw_jpeg_fallback);
    if saw_jpeg_fallback && !qlpm_common::h264::h264_encoder_available() {
        assert!(
            wait_until(3000, || {
                let st = server.broadcast_status();
                st.codec == "jpeg-fallback"
                    && !st.codec_error.is_empty()
                    && st.h264_count == 0
                    && st.jpeg_fallback_count == 2
            }),
            "trạng thái phải báo JPEG dự phòng rõ ràng: {:?}",
            server.broadcast_status()
        );
    }

    // Ack lỗi H.264 (id riêng) không làm ngắt phiên.
    send_agent(
        &mut c_h264,
        &mut s_h264,
        &AgentPacket::ActionAck {
            request_id: 30 | (1u64 << 62),
            ok: false,
            summary: "Không tạo được bộ giải mã H.264; máy này nhận JPEG dự phòng.".to_string(),
        },
    );
    assert!(wait_until(3000, || server.broadcast_status().active));

    let mut got_stop = false;
    std::thread::scope(|scope| {
        let stopper = scope.spawn(|| server.stop_broadcast(31));
        for _ in 0..600 {
            let Ok(raw) = read_frame(&mut c_jpeg) else {
                break;
            };
            let pt = s_jpeg.open(&raw).unwrap();
            if matches!(
                TeacherPacket::decode(&pt),
                Ok(TeacherPacket::BroadcastStop { request_id: 31 })
            ) {
                got_stop = true;
                break;
            }
        }
        assert!(!stopper.join().unwrap().active);
    });
    assert!(got_stop, "expected BroadcastStop after H.264 session");

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn h264_profile_student_source_reports_jpeg_fallback_and_relays() {
    use qlpm_common::wire::BROADCAST_MODE_WINDOW;

    let dir = temp_data_dir("bc_h264_student");
    fs::create_dir_all(&dir).unwrap();
    let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
    let port = server.bound_tcp_port();
    let (mut c_src, mut s_src) = connect_agent(port, TEST_SECRET, "MAY01", "Nguồn");
    let (mut c_dst, mut s_dst) = connect_agent(port, TEST_SECRET, "MAY02", "Đích");
    assert!(wait_until(2000, || server.connected_stations().len() == 2));

    let status = server
        .start_broadcast(
            40,
            BroadcastSource::Student {
                machine_id: "MAY01".to_string(),
            },
            BROADCAST_MODE_WINDOW,
            24,
            BroadcastProfile::H264,
            None,
            false,
            None,
        )
        .expect("start student h264-profile broadcast");
    assert!(status.active);
    assert_eq!(status.profile, "h264");
    assert_eq!(status.codec, "jpeg-fallback");
    assert!(
        status.codec_error.contains("bài mẫu"),
        "{}",
        status.codec_error
    );

    c_src
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    match recv_teacher(&mut c_src, &mut s_src) {
        TeacherPacket::SetStreamMode { hd: true, .. } => {}
        other => panic!("expected SetStreamMode(hd=true) on source, got {other:?}"),
    }
    c_dst
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    match recv_teacher(&mut c_dst, &mut s_dst) {
        TeacherPacket::BroadcastStart { .. } => {}
        other => panic!("expected BroadcastStart on peer, got {other:?}"),
    }
    let raw_jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 9, 8, 7, 0xFF, 0xD9];
    send_agent(
        &mut c_src,
        &mut s_src,
        &AgentPacket::ScreenThumb {
            width: 640,
            height: 360,
            format: "jpeg".to_string(),
            image_bytes: raw_jpeg.clone(),
        },
    );
    match recv_teacher(&mut c_dst, &mut s_dst) {
        TeacherPacket::BroadcastFrame { jpeg_bytes, .. } => assert_eq!(jpeg_bytes, raw_jpeg),
        other => panic!("expected relayed JPEG frame, got {other:?}"),
    }
    server.stop_broadcast(41);
    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn student_update_sends_package_and_skips_old_agent() {
    let dir = temp_data_dir("update");
    std::fs::create_dir_all(&dir).unwrap();
    let pkg = dir.join("MayTram.exe");
    let package = qlpm_common::update::minimal_pe_fixture(b"fake student agent package");
    std::fs::write(&pkg, &package).unwrap();
    std::env::set_var("QLPM_STUDENT_EXE", &pkg);
    let handle =
        TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.to_string(), dir.clone()).unwrap();
    let port = handle.bound_tcp_port();
    let (mut stream, mut session) = connect_agent(port, TEST_SECRET, "MAY01", "hs");
    let (old_stream, _old_session) =
        connect_agent_with_capabilities(port, TEST_SECRET, "MAY02", "hs2", 0);
    // MAY03: agent v1.3.0 cũ chỉ có SELF_UPDATE (HMAC khóa phòng), chưa
    // ghim khóa Ed25519: phải báo cài thủ công, không phát gói.
    let (hmac_stream, _hmac_session) = connect_agent_with_capabilities(
        port,
        TEST_SECRET,
        "MAY03",
        "hs3",
        qlpm_common::wire::AGENT_CAP_SELF_UPDATE,
    );
    assert!(wait_until(2000, || handle.connected_stations().len() == 3));
    let sent = handle
        .start_update(
            42,
            Some(&["MAY01".into(), "MAY02".into(), "MAY03".into()]),
            qlpm_common::update::UPDATE_MODE_NOW,
            45,
        )
        .unwrap();
    assert_eq!(sent, 1);
    // Khóa công khai trong file phía giáo viên kiểm chứng được chữ ký
    // phát xuống; seed riêng không nằm trong gói tin.
    let key_file = std::fs::read_to_string(dir.join("update_signing_key.conf")).unwrap();
    let pinned = key_file
        .lines()
        .find_map(|l| l.strip_prefix("update_public_key="))
        .expect("teacher key file carries the public key")
        .trim()
        .to_string();
    match recv_teacher(&mut stream, &mut session) {
        TeacherPacket::UpdateBegin {
            version,
            total_size,
            sha256_hex,
            signature,
            ..
        } => {
            assert_eq!(version, env!("CARGO_PKG_VERSION"));
            assert_eq!(total_size, package.len() as u64);
            assert_eq!(
                signature.len(),
                qlpm_common::update::UPDATE_SIGNATURE_HEX_LEN
            );
            qlpm_common::update::verify_package(
                Some(&pinned),
                &version,
                &package,
                &sha256_hex,
                &signature,
            )
            .expect("teacher signature must verify with the pinned public key");
        }
        other => panic!("Expected UpdateBegin, got {other:?}"),
    }
    match recv_teacher(&mut stream, &mut session) {
        TeacherPacket::UpdateChunk { offset, data, .. } => {
            assert_eq!(offset, 0);
            assert_eq!(data, package);
        }
        other => panic!("Expected UpdateChunk, got {other:?}"),
    }
    match recv_teacher(&mut stream, &mut session) {
        TeacherPacket::UpdateCommit { request_id } => assert_eq!(request_id, 42),
        other => panic!("Expected UpdateCommit, got {other:?}"),
    }
    let status = handle.update_status();
    assert!(status
        .machines
        .iter()
        .any(|(id, state, _, msg)| id == "MAY02" && state == "failed" && msg.contains("bản cũ")));
    assert!(
        status
            .machines
            .iter()
            .any(|(id, state, _, msg)| id == "MAY03"
                && state == "failed"
                && msg.contains("ghim khóa")),
        "{:?}",
        status.machines
    );
    // Agent báo đã tải xong -> trạng thái staged.
    send_agent(
        &mut stream,
        &mut session,
        &AgentPacket::UpdateStatus {
            request_id: 42,
            state: qlpm_common::update::UPDATE_STATE_STAGED,
            percent: 100,
            version: env!("CARGO_PKG_VERSION").into(),
            message: "Đã tải".into(),
        },
    );
    assert!(wait_until(2000, || handle
        .update_status()
        .machines
        .iter()
        .any(|(id, state, _, _)| id == "MAY01" && state == "staged")));
    drop(old_stream);
    drop(hmac_stream);
    drop(stream);
    handle.shutdown();
    std::env::remove_var("QLPM_STUDENT_EXE");
}

#[test]
fn selected_update_package_zip_remembered_and_old_package_rejected() {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
            }
        }
        !crc
    }
    fn zip_stored(name: &str, data: &[u8]) -> Vec<u8> {
        let crc = crc32(data);
        let mut out = Vec::new();
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        let central = out.len();
        out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        let central_size = out.len() - central;
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&(central_size as u32).to_le_bytes());
        out.extend_from_slice(&(central as u32).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    let dir = temp_data_dir("update-selected");
    let other = temp_data_dir("update-selected-other");
    fs::create_dir_all(&dir).unwrap();
    fs::create_dir_all(&other).unwrap();
    fs::write(dir.join("teacher_config_marker.txt"), "giu-nguyen").unwrap();
    let marker = qlpm_common::update::maytram_version_marker(env!("CARGO_PKG_VERSION"));
    let package = qlpm_common::update::minimal_pe_fixture(marker.as_bytes());
    let zip_path = other.join(format!(
        "QLPM-AI-v{}-windows-x64.zip",
        env!("CARGO_PKG_VERSION")
    ));
    fs::write(&zip_path, zip_stored("QLPM-AI/MayTram.exe", &package)).unwrap();

    let handle =
        TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.to_string(), dir.clone()).unwrap();
    let status = handle.select_update_package(&zip_path).unwrap();
    assert!(status.package_ready, "{}", status.package_message);
    assert_eq!(status.package_version, env!("CARGO_PKG_VERSION"));
    assert_eq!(status.package_path, zip_path.display().to_string());
    assert_eq!(status.package_size, package.len() as u64);
    assert_eq!(
        fs::read_to_string(dir.join("teacher_config_marker.txt")).unwrap(),
        "giu-nguyen"
    );
    assert!(fs::read_to_string(dir.join("update_package.conf"))
        .unwrap()
        .contains(&zip_path.display().to_string()));

    // Gói cũ/sai phiên bản bị chặn và không ghi đè lựa chọn đang đúng.
    let old_marker = qlpm_common::update::maytram_version_marker("1.11.0");
    let old_package = qlpm_common::update::minimal_pe_fixture(old_marker.as_bytes());
    let old_path = other.join("MayTram.exe");
    fs::write(&old_path, old_package).unwrap();
    let err = handle.select_update_package(&old_path).unwrap_err();
    assert!(err.contains("không khớp máy giáo viên"), "{err}");
    assert_eq!(
        handle.update_status().package_path,
        zip_path.display().to_string()
    );

    // File không phải MayTram/ZIP và ZIP thiếu MayTram đều bị chặn rõ.
    let wrong = other.join("QLPM_AI_Server.exe");
    fs::write(&wrong, &package).unwrap();
    assert!(handle.select_update_package(&wrong).is_err());
    let empty_zip = other.join(format!("QLPM-AI-v{}-empty.zip", env!("CARGO_PKG_VERSION")));
    fs::write(&empty_zip, zip_stored("README.txt", b"hello")).unwrap();
    assert!(handle
        .select_update_package(&empty_zip)
        .unwrap_err()
        .contains("không chứa MayTram.exe"));

    handle.shutdown();
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&other);
}

#[test]
fn manual_locks_survive_reconnect_and_exam_lease_restore() {
    // Khóa giáo viên đặt tay trước ca không bị mở oan khi máy ngắt
    // kết nối, ca bắt đầu lúc máy ngoại tuyến, máy kết nối lại giữa
    // ca rồi ca kết thúc: lease phải chụp trạng thái khóa tay (từ bộ
    // nhớ trạng thái khóa), không chụp mặc định của station tạo lại.
    let dir = temp_data_dir("manual_locks_lease");
    fs::create_dir_all(&dir).unwrap();
    let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
    let port = server.bound_tcp_port();
    let next_req_id = AtomicU64::new(100);

    let (mut stream, mut session) = connect_agent(port, TEST_SECRET, "MAY01", "hs");
    assert!(wait_until(2000, || server.connected_stations().len() == 1));
    // Giáo viên khóa tay Internet, mở khóa ứng dụng/từ khóa/Cốc Cốc,
    // khóa USB (agent báo trạng thái thật về).
    server
        .send_to_station(
            "MAY01",
            &TeacherPacket::SetRules {
                request_id: 1,
                internet_lock: true,
                app_lock: false,
                sensitive_keywords: false,
                coccoc_lock: false,
            },
        )
        .unwrap();
    match recv_teacher(&mut stream, &mut session) {
        TeacherPacket::SetRules {
            internet_lock: true,
            app_lock: false,
            ..
        } => {}
        other => panic!("expected manual SetRules, got {other:?}"),
    }
    send_agent(
        &mut stream,
        &mut session,
        &AgentPacket::UsbLockStatus {
            locked: true,
            error: String::new(),
        },
    );
    assert!(wait_until(2000, || {
        server
            .station_snapshot("MAY01")
            .map(|st| st.internet_lock && st.usb_locked && !st.app_lock)
            .unwrap_or(false)
    }));

    // Máy ngắt kết nối; ca thi bắt đầu lúc máy ngoại tuyến (chụp lease
    // từ trạng thái khóa đã nhớ), rồi máy kết nối lại giữa ca.
    drop(stream);
    assert!(wait_until(2000, || server.connected_stations().is_empty()));
    server.capture_exam_lock_leases(&["MAY01".to_string()], "s1", (true, true, true));
    let (mut stream, mut session) = connect_agent(port, TEST_SECRET, "MAY01", "hs");
    assert!(wait_until(2000, || server.connected_stations().len() == 1));
    // Station tạo lại được gieo đúng khóa tay, không phải mặc định.
    let seeded = server.station_snapshot("MAY01").unwrap();
    assert!(
        seeded.internet_lock,
        "khóa Internet tay phải còn sau kết nối lại"
    );
    assert!(seeded.usb_locked, "khóa USB tay phải còn sau kết nối lại");
    assert!(
        !seeded.app_lock,
        "mở khóa ứng dụng tay phải còn sau kết nối lại"
    );

    // Đồng bộ khóa ca thi khi kết nối lại: chụp lại cùng ca không ghi
    // đè trạng thái trước ca, rồi áp khóa cả ba phần.
    server.capture_exam_lock_leases(&["MAY01".to_string()], "s1", (true, true, true));
    server.apply_exam_locks(&["MAY01".to_string()], (true, true, true), &next_req_id);
    match recv_teacher(&mut stream, &mut session) {
        TeacherPacket::SetRules {
            internet_lock: true,
            app_lock: true,
            ..
        } => {}
        other => panic!("expected exam SetRules, got {other:?}"),
    }
    match recv_teacher(&mut stream, &mut session) {
        TeacherPacket::SetUsbLock { locked: true, .. } => {}
        other => panic!("expected exam SetUsbLock, got {other:?}"),
    }

    // Kết thúc ca: hoàn nguyên về đúng trạng thái trước ca — Internet
    // và USB vẫn khóa (khóa tay), ứng dụng mở lại như trước ca.
    server.restore_exam_lock_leases(&["MAY01".to_string()], &next_req_id);
    match recv_teacher(&mut stream, &mut session) {
        TeacherPacket::SetRules {
            internet_lock,
            app_lock,
            sensitive_keywords,
            coccoc_lock,
            ..
        } => {
            assert!(internet_lock, "không được mở oan khóa Internet đặt tay");
            assert!(!app_lock, "ứng dụng phải về trạng thái mở tay trước ca");
            assert!(!sensitive_keywords && !coccoc_lock);
        }
        other => panic!("expected restore SetRules, got {other:?}"),
    }
    match recv_teacher(&mut stream, &mut session) {
        TeacherPacket::SetUsbLock { locked, .. } => {
            assert!(locked, "không được mở oan khóa USB đặt tay");
        }
        other => panic!("expected restore SetUsbLock, got {other:?}"),
    }
    drop(stream);

    // Ca kề bên: máy chưa khóa tay gì thì kết thúc ca vẫn mở khóa ca
    // thi như thường (Internet mở lại, ứng dụng giữ mặc định khóa).
    let (mut stream2, mut session2) = connect_agent(port, TEST_SECRET, "MAY02", "hs2");
    assert!(wait_until(2000, || {
        server.station_snapshot("MAY02").is_some()
    }));
    server.capture_exam_lock_leases(&["MAY02".to_string()], "s1", (true, false, true));
    server.apply_exam_locks(&["MAY02".to_string()], (true, false, true), &next_req_id);
    match recv_teacher(&mut stream2, &mut session2) {
        TeacherPacket::SetRules {
            internet_lock: true,
            app_lock: true,
            ..
        } => {}
        other => panic!("expected exam SetRules for MAY02, got {other:?}"),
    }
    server.restore_exam_lock_leases(&["MAY02".to_string()], &next_req_id);
    match recv_teacher(&mut stream2, &mut session2) {
        TeacherPacket::SetRules {
            internet_lock,
            app_lock,
            ..
        } => {
            assert!(
                !internet_lock,
                "khóa Internet của ca phải mở khi kết thúc ca"
            );
            assert!(app_lock, "khóa ứng dụng mặc định phải giữ nguyên");
        }
        other => panic!("expected restore SetRules for MAY02, got {other:?}"),
    }
    drop(stream2);
    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

/// Phát một ca kiểm tra lý thuyết gắn phòng `room` cho các máy cho
/// trước, trực tiếp qua ExamManager (không qua HTTP).
fn start_exam_in_room(server: &TeacherServerHandle, room: &str, machines: &[&str]) -> String {
    let manager = server.exam_manager();
    let exam_id = manager
        .save_exam(
            "Đề kiểm tra cách ly phòng",
            "Tin học",
            "7",
            "[MCQ|diem=1] Câu 1: Thủ đô?\nA. Huế  *B. Hà Nội\n",
            Vec::new(),
        )
        .unwrap();
    let roster = machines
        .iter()
        .enumerate()
        .map(|(i, machine)| {
            (
                format!("HS{:02}", i + 1),
                format!("Học sinh {}", i + 1),
                machine.to_string(),
            )
        })
        .collect();
    manager
        .create_session_with_practical_in_room(
            room,
            &exam_id,
            "7A9",
            15,
            true,
            true,
            roster,
            qlpm_common::practical::PracticalConfig::default(),
            Vec::new(),
        )
        .unwrap()
}

#[test]
fn switch_room_blocked_during_unfinished_exam_and_allowed_after_finish() {
    const KEY2: &str = "derived-key-phong-2-0123456789abcdef";
    let dir = temp_data_dir("switch-exam-block");
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin 1".into(),
        dir.clone(),
    )
    .unwrap();
    let port = server.bound_tcp_port();
    let (_client, _session) = connect_agent(port, TEST_SECRET, "MAY01", "HS Phòng 1");
    assert!(wait_until(1000, || server.connected_stations().len() == 1));
    start_exam_in_room(&server, "Phòng Tin 1", &["MAY01", "MAY02"]);

    // Giữa ca chưa kết thúc: chuyển phòng bị chặn, phòng đang phục vụ
    // và máy đang kết nối giữ nguyên.
    let err = server.switch_room("Phòng Tin 2", KEY2).unwrap_err();
    assert!(err.contains("ca kiểm tra chưa kết thúc"), "{err}");
    assert!(err.contains("Phòng Tin 1"), "{err}");
    assert_eq!(server.room_name(), "Phòng Tin 1");
    assert_eq!(server.connected_stations().len(), 1);
    // Chọn lại đúng phòng + khóa hiện tại không phải chuyển phòng.
    assert_eq!(server.switch_room("Phòng Tin 1", TEST_SECRET).unwrap(), 0);

    // Kết thúc ca xong mới chuyển được.
    server.exam_manager().finish(true).unwrap();
    assert_eq!(server.switch_room("Phòng Tin 2", KEY2).unwrap(), 1);
    assert_eq!(server.room_name(), "Phòng Tin 2");

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn broadcast_and_screen_lock_blocked_during_theory_exam() {
    use qlpm_common::wire::BROADCAST_MODE_LOCKED;
    let dir = temp_data_dir("exam-broadcast-lock-block");
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin 1".into(),
        dir.clone(),
    )
    .unwrap();
    let port = server.bound_tcp_port();
    let (_client, _session) = connect_agent(port, TEST_SECRET, "MAY01", "HS Phòng 1");
    assert!(wait_until(1000, || server.connected_stations().len() == 1));
    start_exam_in_room(&server, "Phòng Tin 1", &["MAY01"]);

    // Chiếu tới máy đang thi lý thuyết: chặn, lỗi rõ, không phát chiếu.
    let err = server
        .start_broadcast(
            10,
            BroadcastSource::Teacher { monitor_index: 0 },
            BROADCAST_MODE_LOCKED,
            10,
            BroadcastProfile::Slide,
            Some(&["MAY01".to_string()]),
            false,
            None,
        )
        .unwrap_err();
    assert!(err.contains("ca kiểm tra lớp 7A9"), "{err}");
    assert!(err.contains("đang làm bài"), "{err}");
    assert!(err.contains("còn 1 học sinh chưa thu đủ bài"), "{err}");
    assert!(!server.broadcast_status().active);

    // Khóa màn hình máy đang thi: đích chỉ định chặn hẳn ở mọi đường;
    // cả lớp bỏ qua máy thuộc ca và báo máy bỏ qua.
    let lock = TeacherPacket::SetScreenLock {
        request_id: 11,
        locked: true,
        message: "Khóa".into(),
    };
    let err = server
        .send_to_targets(&["MAY01".to_string()], &lock)
        .unwrap_err();
    assert!(err.contains("ca kiểm tra lớp 7A9"), "{err}");
    let report = server.send_to_all_report(&lock).unwrap();
    assert_eq!(report.sent, 0);
    assert_eq!(report.skipped_exam_machine_ids, vec!["MAY01".to_string()]);
    let blocker = report.exam_blocker.expect("blocker ca kiểm tra");
    assert_eq!(blocker.class_name, "7A9");
    assert_eq!(blocker.state, "running");
    assert_eq!(blocker.uncollected_count, 1);
    assert_eq!(blocker.open_action, "open_active_session");
    assert!(server.send_to_station("MAY01", &lock).is_err());

    // Mở khóa không bị chặn; khóa máy ngoài ca không bị chặn bởi ca
    // (lỗi chỉ vì máy không kết nối).
    let unlock = TeacherPacket::SetScreenLock {
        request_id: 12,
        locked: false,
        message: "Mở".into(),
    };
    assert_eq!(
        server
            .send_to_targets(&["MAY01".to_string()], &unlock)
            .unwrap(),
        1
    );
    let err = server
        .send_to_targets(&["MAY99".to_string()], &lock)
        .unwrap_err();
    assert!(err.contains("không đang kết nối"), "{err}");

    // Kết thúc ca xong khóa màn hình lại được.
    server.exam_manager().finish(true).unwrap();
    assert_eq!(
        server
            .send_to_targets(&["MAY01".to_string()], &lock)
            .unwrap(),
        1
    );

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn stream_mode_skips_exhibit_source_for_hd_and_thumb() {
    use qlpm_common::wire::BROADCAST_MODE_WINDOW;
    let dir = temp_data_dir("stream-exhibit-skip");
    fs::create_dir_all(&dir).unwrap();
    let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
    let port = server.bound_tcp_port();
    let (mut c_src, mut s_src) = connect_agent(port, TEST_SECRET, "MAY01", "Nguồn");
    let (mut c_dst, mut s_dst) = connect_agent(port, TEST_SECRET, "MAY02", "Đích");
    assert!(wait_until(2000, || server.connected_stations().len() == 2));

    server
        .start_broadcast(
            30,
            BroadcastSource::Student {
                machine_id: "MAY01".to_string(),
            },
            BROADCAST_MODE_WINDOW,
            10,
            BroadcastProfile::Slide,
            None,
            false,
            None,
        )
        .expect("start exhibit broadcast");
    // Máy nguồn nhận thông số chiếu; máy đích nhận BroadcastStart.
    match recv_teacher(&mut c_src, &mut s_src) {
        TeacherPacket::SetStreamMode { hd: true, .. } => {}
        other => panic!("expected exhibit SetStreamMode on source, got {other:?}"),
    }
    match recv_teacher(&mut c_dst, &mut s_dst) {
        TeacherPacket::BroadcastStart { .. } => {}
        other => panic!("expected BroadcastStart on peer, got {other:?}"),
    }

    let thumb = TeacherPacket::SetStreamMode {
        request_id: 31,
        hd: false,
        width: 480,
        height: 270,
        interval_ms: 2500,
        quality: 70,
    };
    let hd = TeacherPacket::SetStreamMode {
        request_id: 32,
        hd: true,
        width: 1280,
        height: 720,
        interval_ms: 700,
        quality: 72,
    };
    // Danh sách gồm cả nguồn: chỉ máy đích nhận thumb, nguồn giữ
    // nguyên thông số chiếu (không gói nào tới nguồn).
    assert_eq!(
        server
            .send_to_targets(&["MAY01".to_string(), "MAY02".to_string()], &thumb)
            .unwrap(),
        1
    );
    match recv_teacher(&mut c_dst, &mut s_dst) {
        TeacherPacket::SetStreamMode { hd: false, .. } => {}
        other => panic!("expected thumb SetStreamMode on peer, got {other:?}"),
    }
    c_src
        .set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    assert!(
        read_frame(&mut c_src).is_err(),
        "máy nguồn không được nhận thumb làm tụt thông số chiếu"
    );
    // Cả lớp xin HD: cũng chỉ máy đích, nguồn không bị đổi thông số.
    assert_eq!(server.send_to_all(&hd).unwrap(), 1);
    match recv_teacher(&mut c_dst, &mut s_dst) {
        TeacherPacket::SetStreamMode { hd: true, .. } => {}
        other => panic!("expected HD SetStreamMode on peer, got {other:?}"),
    }
    assert!(
        read_frame(&mut c_src).is_err(),
        "máy nguồn không được nhận HD của modal/hover"
    );
    // Đường một máy: bỏ qua lặng lẽ, không lỗi.
    server.send_to_station("MAY01", &thumb).unwrap();
    assert!(read_frame(&mut c_src).is_err());

    // Dừng chiếu: nguồn được khôi phục thumb bởi chính đường chiếu,
    // sau đó stream-mode tới nguồn hoạt động lại như thường.
    server.stop_broadcast(33);
    c_src
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    match recv_teacher(&mut c_src, &mut s_src) {
        TeacherPacket::SetStreamMode { hd: false, .. } => {}
        other => panic!("expected thumb restore after exhibit stop, got {other:?}"),
    }
    assert_eq!(
        server.send_to_targets(&["MAY01".to_string()], &hd).unwrap(),
        1
    );
    match recv_teacher(&mut c_src, &mut s_src) {
        TeacherPacket::SetStreamMode { hd: true, .. } => {}
        other => panic!("expected HD after exhibit stop, got {other:?}"),
    }

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn checkin_blocked_explicit_and_skipped_whole_class_during_theory_exam() {
    let dir = temp_data_dir("exam-checkin-block");
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin 1".into(),
        dir.clone(),
    )
    .unwrap();
    let port = server.bound_tcp_port();
    let (mut c_exam, mut s_exam) = connect_agent(port, TEST_SECRET, "MAY01", "Đang thi");
    let (mut c_free, mut s_free) = connect_agent(port, TEST_SECRET, "MAY02", "Ngoài ca");
    assert!(wait_until(2000, || server.connected_stations().len() == 2));
    start_exam_in_room(&server, "Phòng Tin 1", &["MAY01"]);

    let checkin = TeacherPacket::RequestCheckIn {
        request_id: 40,
        prompt: "Nhập họ tên và lớp".into(),
    };
    // Đích chỉ định có máy đang thi: chặn hẳn, không gửi máy nào,
    // kể cả máy ngoài ca trong cùng danh sách.
    let err = server
        .send_checkin(Some(&["MAY01".to_string(), "MAY02".to_string()]), &checkin)
        .unwrap_err();
    assert!(err.contains("ca kiểm tra lớp 7A9"), "{err}");
    assert!(err.contains("còn 1 học sinh chưa thu đủ bài"), "{err}");
    assert!(err.contains("MAY01"), "{err}");
    assert!(server
        .send_to_targets(&["MAY01".to_string()], &checkin)
        .is_err());
    assert!(server.send_to_station("MAY01", &checkin).is_err());
    for (client, _session) in [(&mut c_exam, &mut s_exam), (&mut c_free, &mut s_free)] {
        client
            .set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        // Chỉ có thể còn SetBubble lúc kết nối; không RequestCheckIn.
        loop {
            match read_frame(client) {
                Ok(frame) => {
                    let pkt = TeacherPacket::decode(&_session.open(&frame).unwrap()).unwrap();
                    assert!(
                        matches!(pkt, TeacherPacket::SetBubble { .. }),
                        "điểm danh bị chặn không được tới máy nào: {pkt:?}"
                    );
                }
                Err(_) => break,
            }
        }
    }
    assert!(server
        .connected_stations()
        .iter()
        .all(|st| !st.checkin_pending));

    // Đích cả lớp: bỏ qua máy đang thi, báo đúng máy bỏ qua, máy
    // ngoài ca vẫn nhận điểm danh và chỉ máy đó chờ điểm danh.
    let (sent, skipped) = server.send_checkin(None, &checkin).unwrap();
    assert_eq!(sent, 1);
    assert_eq!(skipped, vec!["MAY01".to_string()]);
    c_free
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    match recv_teacher(&mut c_free, &mut s_free) {
        TeacherPacket::RequestCheckIn { .. } => {}
        other => panic!("expected RequestCheckIn on free machine, got {other:?}"),
    }
    assert!(read_frame(&mut c_exam).is_err(), "máy đang thi bị bỏ qua");
    let stations = server.connected_stations();
    assert!(
        !stations
            .iter()
            .find(|st| st.machine_id == "MAY01")
            .unwrap()
            .checkin_pending
    );
    assert!(
        stations
            .iter()
            .find(|st| st.machine_id == "MAY02")
            .unwrap()
            .checkin_pending
    );
    // Đường cả lớp chung cũng tự bỏ qua máy đang thi.
    assert_eq!(server.send_to_all(&checkin).unwrap(), 1);
    match recv_teacher(&mut c_free, &mut s_free) {
        TeacherPacket::RequestCheckIn { .. } => {}
        other => panic!("expected second RequestCheckIn on free machine, got {other:?}"),
    }

    // Kết thúc ca: điểm danh đích chỉ định tới máy cũ lại được.
    server.exam_manager().finish(true).unwrap();
    let (sent, skipped) = server
        .send_checkin(Some(&["MAY01".to_string()]), &checkin)
        .unwrap();
    assert_eq!((sent, skipped.len()), (1, 0));
    c_exam
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    match recv_teacher(&mut c_exam, &mut s_exam) {
        TeacherPacket::RequestCheckIn { .. } => {}
        other => panic!("expected RequestCheckIn after exam finish, got {other:?}"),
    }
    // Agent báo hoãn điểm danh (máy đang thi, đua thời gian): cờ chờ
    // điểm danh được gỡ, không treo badge.
    assert!(
        server
            .connected_stations()
            .iter()
            .find(|st| st.machine_id == "MAY01")
            .unwrap()
            .checkin_pending
    );
    send_agent(
        &mut c_exam,
        &mut s_exam,
        &AgentPacket::ActionAck {
            request_id: 40,
            ok: false,
            summary: "Máy đang làm bài kiểm tra lý thuyết: đã hoãn điểm danh để không chiếm màn hình làm bài, giáo viên gửi lại sau ca thi nhé".into(),
        },
    );
    assert!(wait_until(1000, || !server
        .connected_stations()
        .iter()
        .find(|st| st.machine_id == "MAY01")
        .unwrap()
        .checkin_pending));

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dangerous_commands_blocked_explicit_skipped_whole_class_during_exam() {
    // Bảng quy tắc phía máy chủ: mọi lệnh nguy hiểm tới máy thuộc ca
    // chưa thu đủ đều bị chặn ở đích chỉ định (không máy nào nhận,
    // kể cả máy ngoài ca trong cùng danh sách) và bị bỏ qua + báo
    // máy khi gửi cả lớp. Lệnh cứu hộ (hủy tắt máy, mở khóa màn
    // hình, gửi lại đúng trạng thái khóa ca đang giữ) vẫn qua.
    let dir = temp_data_dir("exam-dangerous-guard");
    fs::create_dir_all(&dir).unwrap();
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin 1".into(),
        dir.clone(),
    )
    .unwrap();
    let port = server.bound_tcp_port();
    let (mut c_exam, mut s_exam) = connect_agent(port, TEST_SECRET, "MAY01", "HS thi");
    let (mut c_free, mut s_free) = connect_agent(port, TEST_SECRET, "MAY02", "HS ngoài ca");
    assert!(wait_until(1000, || server.connected_stations().len() == 2));
    let session_id = start_exam_in_room(&server, "Phòng Tin 1", &["MAY01"]);

    let dangerous = vec![
        TeacherPacket::Power {
            request_id: 101,
            mode: 1,
            delay_secs: 0,
            reason: String::new(),
        },
        TeacherPacket::Power {
            request_id: 102,
            mode: 2,
            delay_secs: 0,
            reason: String::new(),
        },
        TeacherPacket::ClearDesktop {
            request_id: 103,
            archive_first: true,
            preserve_shortcuts: true,
        },
        TeacherPacket::CloseApp {
            request_id: 104,
            process_name: "WINWORD.EXE".into(),
            force: true,
        },
        TeacherPacket::CloseAllStudentApps {
            request_id: 105,
            extra_preserve: Vec::new(),
            force: true,
        },
        TeacherPacket::LaunchApp {
            request_id: 106,
            program: "notepad.exe".into(),
            args: Vec::new(),
            maximize: false,
        },
        TeacherPacket::PushFile {
            request_id: 107,
            dest_subdir: "BaiTap".into(),
            filename: "de.txt".into(),
            data: b"de".to_vec(),
            open_mode: 0,
            open_subdir: String::new(),
        },
        TeacherPacket::CollectFiles {
            request_id: 108,
            source_dir: "NopBai".into(),
            max_bytes: 1024,
        },
        TeacherPacket::RemoteInput {
            request_id: 109,
            kind: 2,
            x: 500,
            y: 500,
            button: 0,
            wheel: 0,
            key_code: 0,
            modifiers: 0,
            text: String::new(),
        },
        TeacherPacket::SetScreenLock {
            request_id: 110,
            locked: true,
            message: "Khóa".into(),
        },
        // Mở Internet giữa ca (ca lý thuyết đang khóa Internet + ứng dụng).
        TeacherPacket::SetHardInternetLock {
            request_id: 111,
            enabled: false,
            teacher_lan_subnet: String::new(),
        },
        // Khóa thêm USB lệch cấu hình ca cũng bị chặn.
        TeacherPacket::SetUsbLock {
            request_id: 112,
            locked: true,
        },
    ];
    for packet in &dangerous {
        let err = server
            .send_to_targets_report(&["MAY01".to_string(), "MAY02".to_string()], packet)
            .unwrap_err();
        assert!(
            err.message.contains("ca kiểm tra lớp 7A9"),
            "{}",
            err.message
        );
        assert_eq!(err.skipped_exam_machine_ids, vec!["MAY01".to_string()]);
        let blocker = err.exam_blocker.expect("blocker cho UI mở đúng ca");
        assert_eq!(blocker.session_id, session_id);
        assert_eq!(blocker.open_action, "open_active_session");
        assert!(server.send_to_station("MAY01", packet).is_err());
    }
    // Không máy nào nhận gói nguy hiểm bị chặn (chỉ còn SetBubble
    // lúc kết nối).
    for (client, session) in [(&mut c_exam, &mut s_exam), (&mut c_free, &mut s_free)] {
        client
            .set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        loop {
            match read_frame(client) {
                Ok(frame) => {
                    let pkt = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
                    assert!(
                        matches!(pkt, TeacherPacket::SetBubble { .. }),
                        "lệnh bị chặn không được tới máy nào: {pkt:?}"
                    );
                }
                Err(_) => break,
            }
        }
    }

    // Cả lớp: bỏ qua máy thuộc ca, máy ngoài ca vẫn nhận, báo rõ.
    let clear = TeacherPacket::ClearDesktop {
        request_id: 120,
        archive_first: true,
        preserve_shortcuts: true,
    };
    let report = server.send_to_all_report(&clear).unwrap();
    assert_eq!(report.sent, 1);
    assert_eq!(report.skipped_exam_machine_ids, vec!["MAY01".to_string()]);
    assert!(
        report.message.contains("bỏ qua 1 máy"),
        "{}",
        report.message
    );
    assert!(report.message.contains("MAY01"), "{}", report.message);
    c_free
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    assert!(matches!(
        recv_teacher(&mut c_free, &mut s_free),
        TeacherPacket::ClearDesktop { .. }
    ));
    c_exam
        .set_read_timeout(Some(Duration::from_millis(300)))
        .unwrap();
    assert!(read_frame(&mut c_exam).is_err(), "máy thuộc ca bị bỏ qua");

    // Lệnh cứu hộ vẫn tới máy thuộc ca: hủy tắt máy, mở khóa màn hình.
    let cancel = TeacherPacket::Power {
        request_id: 121,
        mode: 3,
        delay_secs: 0,
        reason: String::new(),
    };
    assert_eq!(
        server
            .send_to_targets(&["MAY01".to_string()], &cancel)
            .unwrap(),
        1
    );
    c_exam
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    assert!(matches!(
        recv_teacher(&mut c_exam, &mut s_exam),
        TeacherPacket::Power { mode: 3, .. }
    ));

    // Khóa lệch trạng thái ca qua send_rules: mở Internet bị chặn ở
    // đích chỉ định, bỏ qua khi cả lớp; gửi lại đúng trạng thái ca
    // đang giữ (Internet khóa + ứng dụng khóa) thì qua.
    let err = server
        .send_rules_report(
            Some(&["MAY01".to_string()]),
            130,
            Some(false),
            Some(true),
            None,
            None,
        )
        .unwrap_err();
    assert!(err.message.contains("đổi quy tắc khóa"), "{}", err.message);
    let report = server
        .send_rules_report(None, 131, Some(false), Some(true), None, None)
        .unwrap();
    assert_eq!(report.sent, 1);
    assert_eq!(report.skipped_exam_machine_ids, vec!["MAY01".to_string()]);
    assert!(matches!(
        recv_teacher(&mut c_free, &mut s_free),
        TeacherPacket::SetRules { .. }
    ));
    let report = server
        .send_rules_report(
            Some(&["MAY01".to_string()]),
            132,
            Some(true),
            Some(true),
            None,
            None,
        )
        .unwrap();
    assert_eq!(report.sent, 1);
    assert!(matches!(
        recv_teacher(&mut c_exam, &mut s_exam),
        TeacherPacket::SetRules { .. }
    ));
    // Đổi từ khóa nhạy cảm giữa ca cũng là lệch trạng thái.
    assert!(server
        .send_rules(
            Some(&["MAY01".to_string()]),
            133,
            Some(true),
            Some(true),
            Some(false),
            None,
        )
        .is_err());

    // Thu thường + gửi thư mục: đích chỉ định chặn, cả lớp bỏ qua.
    let collect = TeacherPacket::CollectFiles {
        request_id: 140,
        source_dir: "NopBai".into(),
        max_bytes: 1024,
    };
    assert!(server
        .send_collect(Some(&["MAY01".to_string()]), &collect, false)
        .is_err());
    let report = server.send_collect_report(None, &collect, false).unwrap();
    assert_eq!(report.sent, 1);
    assert_eq!(report.skipped_exam_machine_ids, vec!["MAY01".to_string()]);
    assert!(matches!(
        recv_teacher(&mut c_free, &mut s_free),
        TeacherPacket::CollectFiles { .. }
    ));
    let folder = vec![TeacherPacket::PushFile {
        request_id: 141,
        dest_subdir: "BaiTap/ThuMuc".into(),
        filename: "a.txt".into(),
        data: b"a".to_vec(),
        open_mode: 0,
        open_subdir: String::new(),
    }];
    assert!(server
        .send_folder_packets(Some(&["MAY01".to_string()]), &folder, "ThuMuc", 1)
        .is_err());
    let report = server
        .send_folder_packets_report(None, &folder, "ThuMuc", 1)
        .unwrap();
    assert_eq!(report.sent, 1);
    assert_eq!(report.skipped_exam_machine_ids, vec!["MAY01".to_string()]);
    assert!(matches!(
        recv_teacher(&mut c_free, &mut s_free),
        TeacherPacket::PushFile { .. }
    ));

    // Cập nhật bị chặn nêu lớp/trạng thái/số chưa thu + blocker mở ca.
    let status = server.update_status();
    let blocker = status.exam_blocker.expect("update status có blocker");
    assert_eq!(blocker.session_id, session_id);
    assert_eq!(blocker.class_name, "7A9");
    assert_eq!(blocker.state, "running");
    assert_eq!(blocker.uncollected_count, 1);
    let err = server
        .start_update_report(150, None, qlpm_common::update::UPDATE_MODE_NOW, 0)
        .unwrap_err();
    assert!(err.message.contains("lớp 7A9"), "{}", err.message);
    assert!(err.message.contains("đang làm bài"), "{}", err.message);
    assert!(
        err.message.contains("còn 1 học sinh chưa thu đủ bài"),
        "{}",
        err.message
    );
    assert_eq!(
        err.exam_blocker.expect("blocker cập nhật").session_id,
        session_id
    );

    // Kết thúc ca: lệnh nguy hiểm tới máy cũ lại được, hết blocker.
    server.exam_manager().finish(true).unwrap();
    assert!(server.update_status().exam_blocker.is_none());
    assert_eq!(
        server
            .send_to_targets(&["MAY01".to_string()], &clear)
            .unwrap(),
        1
    );

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn exam_guard_by_session_state_lobby_pause_expire_closing_finish() {
    // Ca chờ chưa mở phòng chờ: giáo viên vẫn chuẩn bị máy được.
    // Mở phòng chờ: mọi máy của phòng được bảo vệ. Tạm dừng/hết
    // giờ/đang thu để kết thúc: vẫn bảo vệ máy chưa thu đủ. Kết
    // thúc xong: hết bảo vệ.
    let dir = temp_data_dir("exam-guard-states");
    fs::create_dir_all(&dir).unwrap();
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin 1".into(),
        dir.clone(),
    )
    .unwrap();
    let port = server.bound_tcp_port();
    let (_c1, _s1) = connect_agent(port, TEST_SECRET, "MAY01", "HS 1");
    let (_c2, _s2) = connect_agent(port, TEST_SECRET, "MAY02", "HS 2");
    assert!(wait_until(1000, || server.connected_stations().len() == 2));
    let manager = server.exam_manager();
    let exam_id = manager
        .save_exam(
            "Đề trạng thái",
            "Tin học",
            "7",
            "[MCQ|diem=1] Câu 1: Thủ đô?\nA. Huế  *B. Hà Nội\n",
            Vec::new(),
        )
        .unwrap();
    manager
        .create_session_with_attendance_in_room(
            "Phòng Tin 1",
            &exam_id,
            "7A9",
            15,
            true,
            true,
            vec![(
                "HS01".into(),
                "Học sinh 1".into(),
                "MAY01".into(),
                "present".into(),
            )],
            qlpm_common::practical::PracticalConfig::default(),
            Vec::new(),
            true,
        )
        .unwrap();
    let clear = TeacherPacket::ClearDesktop {
        request_id: 201,
        archive_first: true,
        preserve_shortcuts: true,
    };
    assert!(server.update_status().exam_blocker.is_none());
    assert_eq!(
        server
            .send_to_targets(&["MAY01".to_string()], &clear)
            .unwrap(),
        1
    );

    // Phòng chờ mở: máy chưa gắn tên trong danh sách (MAY02) cũng
    // được bảo vệ vì màn chọn danh tính hiện trên mọi máy.
    manager.open_lobby("Phòng Tin 1").unwrap();
    let err = server
        .send_to_targets_report(&["MAY02".to_string()], &clear)
        .unwrap_err();
    let blocker = err.exam_blocker.expect("blocker phòng chờ");
    assert!(blocker.lobby_open);
    assert_eq!(blocker.state, "waiting");
    assert!(
        blocker.state_label.contains("phòng chờ"),
        "{}",
        blocker.state_label
    );
    let report = server.send_to_all_report(&clear).unwrap();
    assert_eq!(report.sent, 0);
    assert_eq!(report.skipped_exam_machine_ids.len(), 2);
    assert!(server.update_status().exam_blocker.is_some());
    manager.close_lobby().unwrap();
    assert_eq!(
        server
            .send_to_targets(&["MAY01".to_string()], &clear)
            .unwrap(),
        1
    );

    // Ca đang chạy -> tạm dừng -> hết giờ -> đang thu để kết thúc:
    // máy chưa thu đủ vẫn được bảo vệ ở mọi trạng thái.
    start_exam_in_room(&server, "Phòng Tin 1", &["MAY01"]);
    manager.pause().unwrap();
    let err = server
        .send_to_targets_report(&["MAY01".to_string()], &clear)
        .unwrap_err();
    assert_eq!(err.exam_blocker.unwrap().state, "paused");
    manager.resume().unwrap();
    manager.set_session_ends_unix_for_test(1);
    let err = server
        .send_to_targets_report(&["MAY01".to_string()], &clear)
        .unwrap_err();
    let blocker = err.exam_blocker.unwrap();
    assert_eq!(blocker.state, "expired");
    assert!(
        blocker.state_label.contains("hết giờ"),
        "{}",
        blocker.state_label
    );
    let (finished, pending) = manager.finish(false).unwrap();
    assert!(!finished);
    assert_eq!(pending, 1);
    let err = server
        .send_to_targets_report(&["MAY01".to_string()], &clear)
        .unwrap_err();
    assert_eq!(err.exam_blocker.unwrap().state, "closing");
    manager.finish(true).unwrap();
    assert!(server.update_status().exam_blocker.is_none());
    assert_eq!(
        server
            .send_to_targets(&["MAY01".to_string()], &clear)
            .unwrap(),
        1
    );
    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn archived_unfinished_session_still_guards_and_blocks_update() {
    // Ca đã lưu riêng chưa thu đủ cùng phòng vẫn bảo vệ máy của ca
    // và chặn cập nhật; blocker chỉ đúng ca đó để UI chọn lại ca
    // trước khi mở, không mở nhầm ca đang chọn.
    let dir = temp_data_dir("exam-guard-archived");
    fs::create_dir_all(&dir).unwrap();
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin 1".into(),
        dir.clone(),
    )
    .unwrap();
    let port = server.bound_tcp_port();
    let (_c1, _s1) = connect_agent(port, TEST_SECRET, "MAY01", "HS 1");
    let (_c2, _s2) = connect_agent(port, TEST_SECRET, "MAY02", "HS 2");
    assert!(wait_until(1000, || server.connected_stations().len() == 2));
    let session_a = start_exam_in_room(&server, "Phòng Tin 1", &["MAY01"]);
    server.exam_manager().finish(true).unwrap();
    let session_b = start_exam_in_room(&server, "Phòng Tin 1", &["MAY02"]);
    // Ca B hết giờ chưa thu đủ, giáo viên chọn lại ca cũ đã kết
    // thúc để xem: ca B được lưu riêng, không còn là ca đang chọn.
    server.exam_manager().set_session_ends_unix_for_test(1);
    server
        .exam_manager()
        .select_session(&session_a, false, "Phòng Tin 1")
        .unwrap();
    let clear = TeacherPacket::ClearDesktop {
        request_id: 211,
        archive_first: true,
        preserve_shortcuts: true,
    };
    let err = server
        .send_to_targets_report(&["MAY02".to_string()], &clear)
        .unwrap_err();
    let blocker = err.exam_blocker.expect("blocker ca lưu riêng");
    assert_eq!(blocker.session_id, session_b);
    assert_eq!(blocker.state, "expired");
    assert!(!blocker.active);
    assert_eq!(blocker.open_action, "select_session");
    // Máy của ca đã kết thúc không bị ca lưu riêng chặn nhầm.
    assert_eq!(
        server
            .send_to_targets(&["MAY01".to_string()], &clear)
            .unwrap(),
        1
    );
    // Cập nhật vẫn bị ca lưu riêng chặn, blocker chỉ đúng ca đó.
    let blocker = server
        .update_status()
        .exam_blocker
        .expect("ca lưu riêng chặn cập nhật");
    assert_eq!(blocker.session_id, session_b);
    assert_eq!(blocker.open_action, "select_session");

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn same_machine_id_other_room_gets_no_exam_payload_or_lease_restore() {
    const KEY2: &str = "derived-key-phong-2-0123456789abcdef";
    let dir = temp_data_dir("exam-room-isolation");
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin 1".into(),
        dir.clone(),
    )
    .unwrap();
    let port = server.bound_tcp_port();
    let next_req_id = AtomicU64::new(100);

    // Ca ở phòng 1, MAY01 có lease khóa chưa hoàn nguyên khi ca kết
    // thúc (máy ngắt kết nối trước khi hoàn nguyên).
    let (client1, _session1) = connect_agent(port, TEST_SECRET, "MAY01", "HS Phòng 1");
    assert!(wait_until(1000, || server.connected_stations().len() == 1));
    let session_id = start_exam_in_room(&server, "Phòng Tin 1", &["MAY01"]);
    server.capture_exam_lock_leases_in_room(
        "Phòng Tin 1",
        &["MAY01".to_string()],
        &session_id,
        (true, false, true),
    );
    assert!(exam_lock_lease(&server.shared, "Phòng Tin 1", "MAY01").is_some());
    assert!(exam_lock_lease(&server.shared, "Phòng Tin 2", "MAY01").is_none());
    server.exam_manager().finish(true).unwrap();
    drop(client1);
    assert!(wait_until(1000, || server.connected_stations().is_empty()));
    server.switch_room("Phòng Tin 2", KEY2).unwrap();

    // MAY01 của phòng 2 kết nối: không nhận đề ca phòng 1, không bị
    // hoàn nguyên lease phòng 1, lease phòng 1 giữ nguyên.
    let (mut client2, mut session2) = connect_agent(port, KEY2, "MAY01", "HS Phòng 2");
    assert!(wait_until(1000, || server.connected_stations().len() == 1));
    server.restore_exam_lock_leases_in_room("Phòng Tin 1", &["MAY01".to_string()], &next_req_id);
    client2
        .set_read_timeout(Some(Duration::from_millis(700)))
        .unwrap();
    // Gói đầu tiên là bong bóng số máy; sau đó không gói kiểm tra nào.
    let frame = read_frame(&mut client2).unwrap();
    let first = TeacherPacket::decode(&session2.open(&frame).unwrap()).unwrap();
    assert!(
        matches!(first, TeacherPacket::SetBubble { .. }),
        "chỉ bong bóng số máy, không đề/khóa ca phòng 1: {first:?}"
    );
    assert!(
        read_frame(&mut client2).is_err(),
        "máy phòng 2 trùng mã không được nhận gói kiểm tra của ca phòng 1"
    );
    assert!(
        exam_lock_lease(&server.shared, "Phòng Tin 1", "MAY01").is_some(),
        "lease phòng 1 phải giữ nguyên khi đang ở phòng 2"
    );
    drop(client2);
    assert!(wait_until(1000, || server.connected_stations().is_empty()));

    // Quay lại phòng 1, MAY01 kết nối lại: lease được hoàn nguyên
    // đúng máy này (Internet mở lại như trước ca, ứng dụng giữ khóa
    // mặc định) và lease bị xóa.
    server.switch_room("Phòng Tin 1", TEST_SECRET).unwrap();
    let (mut client1, mut session1) = connect_agent(port, TEST_SECRET, "MAY01", "HS Phòng 1");
    assert!(wait_until(1000, || server.connected_stations().len() == 1));
    let mut restored = false;
    for _ in 0..4 {
        match recv_teacher(&mut client1, &mut session1) {
            TeacherPacket::SetRules {
                internet_lock,
                app_lock,
                ..
            } => {
                assert!(
                    !internet_lock,
                    "khóa Internet của ca phải mở khi hoàn nguyên"
                );
                assert!(app_lock, "khóa ứng dụng mặc định phải giữ nguyên");
                restored = true;
                break;
            }
            TeacherPacket::ExamControl { .. } | TeacherPacket::ExamPracticalControl { .. } => {}
            other => panic!("gói không mong đợi khi hoàn nguyên lease: {other:?}"),
        }
    }
    assert!(
        restored,
        "lease phòng 1 phải được hoàn nguyên khi quay lại phòng 1"
    );
    // Gói hoàn nguyên tới máy trước khi luồng kết nối xóa lease khỏi
    // map/lưu đĩa, nên chờ trạng thái cuối thay vì đọc tức thì.
    assert!(wait_until(1000, || {
        exam_lock_lease(&server.shared, "Phòng Tin 1", "MAY01").is_none()
    }));
    drop(client1);

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn legacy_exam_lock_lease_file_without_room_loads_into_current_room() {
    let dir = temp_data_dir("lease-legacy");
    fs::create_dir_all(&dir).unwrap();
    // File lease cũ 8 cột, thiếu phòng: máy, session, 6 bit khóa.
    fs::write(
        dir.join("exam_lock_leases.tsv"),
        "MAY01\ts-old\t1\t0\t0\t1\t1\t1\n",
    )
    .unwrap();
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin 1".into(),
        dir.clone(),
    )
    .unwrap();
    // Dòng cũ được gán phòng hiện tại lúc nạp, không mất lease và
    // không thuộc phòng khác.
    let lease = exam_lock_lease(&server.shared, "Phòng Tin 1", "MAY01")
        .expect("lease cũ phải nạp được vào phòng hiện tại");
    assert_eq!(lease.session_id, "s-old");
    assert!(lease.pre_internet && lease.applied_usb);
    assert!(exam_lock_lease(&server.shared, "Phòng Tin 2", "MAY01").is_none());

    // Lần ghi tiếp theo ghi lại theo định dạng mới có phòng (9 cột).
    let port = server.bound_tcp_port();
    let (_client, _session) = connect_agent(port, TEST_SECRET, "MAY02", "HS");
    assert!(wait_until(1000, || server.connected_stations().len() == 1));
    server.capture_exam_lock_leases_in_room(
        "Phòng Tin 1",
        &["MAY02".to_string()],
        "s-new",
        (true, false, true),
    );
    let text = fs::read_to_string(dir.join("exam_lock_leases.tsv")).unwrap();
    for line in text.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        assert_eq!(fields.len(), 9, "dòng lease mới phải có phòng: {line}");
        assert_eq!(fields[0], "Phòng Tin 1", "{line}");
    }
    assert!(text.contains("MAY01"), "lease cũ không được mất: {text}");

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn expire_watchdog_collects_without_status_poll_after_submit_at_expiry() {
    let dir = temp_data_dir("expire-watchdog");
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin 1".into(),
        dir.clone(),
    )
    .unwrap();
    let port = server.bound_tcp_port();
    let (mut client1, mut session1) = connect_agent(port, TEST_SECRET, "MAY01", "HS 1");
    let (mut client2, mut session2) = connect_agent(port, TEST_SECRET, "MAY02", "HS 2");
    assert!(wait_until(1000, || server.connected_stations().len() == 2));
    let session_id = start_exam_in_room(&server, "Phòng Tin 1", &["MAY01", "MAY02"]);

    // Hết giờ, panel Kiểm tra đóng (không poll /api/exam/status):
    // MAY01 nộp đúng giây hết giờ, MAY02 vẫn phải nhận lệnh thu từ
    // luồng nền phía máy giáo viên.
    server.exam_manager().set_session_ends_unix_for_test(1);
    send_agent(
        &mut client1,
        &mut session1,
        &AgentPacket::ExamAnswer {
            session_id: session_id.clone(),
            seq: 1,
            answers: qlpm_common::exam::encode_answers(&[]),
            submitted: true,
            focus_warnings: 0,
        },
    );
    // Gói khóa/SetRules lúc bắt đầu ca có thể còn xếp hàng trước lệnh
    // thu tùy nhịp luồng kết nối; bỏ qua các gói đó, chỉ chờ lệnh thu.
    // CI Windows tải nặng: hạn đọc 5 giây của handshake có thể hết
    // trước khi luồng nền phát lệnh thu, nên nới hạn chờ ở ca này.
    client2
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    loop {
        match recv_teacher(&mut client2, &mut session2) {
            TeacherPacket::ExamControl {
                session_id: got,
                action: 2,
                ..
            } => {
                assert_eq!(got, session_id);
                break;
            }
            TeacherPacket::SetRules { .. }
            | TeacherPacket::ExamStart { .. }
            | TeacherPacket::ExamControl { .. }
            | TeacherPacket::ExamPracticalControl { .. } => {}
            other => panic!("MAY02 phải nhận lệnh thu bài hết giờ, got {other:?}"),
        }
    }
    // Phát thành công thì cờ chờ phát bị xóa, không phát trùng.
    assert!(wait_until(1000, || {
        !server.exam_manager().expire_broadcast_pending()
    }));
    client2
        .set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let deadline = Instant::now() + Duration::from_millis(1200);
    while Instant::now() < deadline {
        let Ok(frame) = read_frame(&mut client2) else {
            continue;
        };
        let pt = session2.open(&frame).unwrap();
        let packet = TeacherPacket::decode(&pt).unwrap();
        assert!(
            !matches!(packet, TeacherPacket::ExamControl { action: 2, .. }),
            "lệnh thu hết giờ không được phát trùng vô hạn: {packet:?}"
        );
    }

    drop(client1);
    drop(client2);
    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn lock_status_summary_separates_temporary_from_default_locks() {
    // (màn hình, Internet, USB, ứng dụng, từ khóa, Cốc Cốc)
    let summary = summarize_lock_states([
        // Khóa tạm thời màn hình + Internet, mặc định nguyên vẹn.
        (true, true, false, true, true, true),
        // Khóa tạm thời USB, SafeGuard đang mở tạm thời.
        (false, false, true, false, true, true),
        // Sạch: không khóa tạm thời, mặc định đang khóa.
        (false, false, false, true, true, true),
    ]);
    assert_eq!(summary.total, 3);
    assert_eq!(summary.screen_locked, 1);
    assert_eq!(summary.internet_locked, 1);
    assert_eq!(summary.usb_locked, 1);
    assert_eq!(summary.app_locked, 2);
    assert_eq!(summary.temporary_machines, 2);
    assert_eq!(summary.default_opened_machines, 1);
    assert!(summary.has_temporary());
    assert!(summary.has_default_opened());
    assert!(summary.has_deviation());

    // Mặc định đang khóa không phải "khóa tạm thời" để mở lúc Thoát.
    let clean = summarize_lock_states([(false, false, false, true, true, true)]);
    assert!(!clean.has_deviation());
}
