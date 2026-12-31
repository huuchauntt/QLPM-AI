use super::*;
use crate::lan_server::TeacherServer;
use qlpm_common::crypto::{hex_encode, random_bytes};
use qlpm_common::protocol::{read_frame, write_frame};
use qlpm_common::wire::{agent_proof, AgentPacket, SecureSession};
use std::time::{SystemTime, UNIX_EPOCH};

const TEST_SECRET: &str = "test-room-secret-0123456789abcdef";

#[test]
fn send_file_and_subdir_validation_rejects_traversal_and_devices() {
    assert_eq!(validate_send_filename("DeThi.docx").unwrap(), "DeThi.docx");
    assert_eq!(validate_send_filename("Bài 1.pdf").unwrap(), "Bài 1.pdf");
    for bad in [
        "",
        "../evil.exe",
        "a/b.docx",
        "a\\b.docx",
        "CON",
        "con.txt",
        "NUL.docx",
        "COM1",
        "ten.",
        "ten ",
        " Bài 1.pdf ",
        "a:b.docx",
        "..",
    ] {
        assert!(validate_send_filename(bad).is_err(), "{bad:?}");
    }
    assert_eq!(validate_dest_subdir(None).unwrap(), "BaiTap");
    assert_eq!(validate_dest_subdir(Some("")).unwrap(), "BaiTap");
    assert_eq!(validate_dest_subdir(Some("BaiTap")).unwrap(), "BaiTap");
    assert_eq!(
        validate_dest_subdir(Some("BaiTap\\Nhom1")).unwrap(),
        "BaiTap/Nhom1"
    );
    for bad in [
        "../NopBai",
        "BaiTap/../NopBai",
        "/BaiTap",
        "C:/BaiTap",
        "\\\\server\\share",
        "CON",
        "BaiTap/NUL",
        "BaiTap//Nhom1",
        ".",
    ] {
        assert!(validate_dest_subdir(Some(bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn broadcast_audio_field_defaults_off_and_rejects_garbage() {
    // Thiếu trường (client cũ) -> tắt tiếng, không lỗi.
    assert_eq!(parse_broadcast_audio(None).unwrap(), false);
    assert_eq!(parse_broadcast_audio(Some("")).unwrap(), false);
    assert_eq!(parse_broadcast_audio(Some("false")).unwrap(), false);
    assert_eq!(parse_broadcast_audio(Some("0")).unwrap(), false);
    assert_eq!(parse_broadcast_audio(Some("true")).unwrap(), true);
    assert_eq!(parse_broadcast_audio(Some(" TRUE ")).unwrap(), true);
    assert_eq!(parse_broadcast_audio(Some("1")).unwrap(), true);
    assert!(parse_broadcast_audio(Some("maybe")).is_err());
    assert!(parse_broadcast_audio(Some("2")).is_err());
}

#[test]
fn checkin_response_reports_skipped_exam_machines() {
    // Điểm danh cả lớp: response báo số máy đang thi bị bỏ qua kèm
    // mã máy để giao diện không đánh dấu chờ điểm danh nhầm.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let client = thread::spawn(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        resp
    });
    let (mut server_stream, _) = listener.accept().unwrap();
    respond_checkin_result(
        &mut server_stream,
        7,
        Ok(crate::lan_server::DispatchReport {
            sent: 2,
            skipped_exam_machine_ids: vec!["MAY01".to_string(), "MAY03".to_string()],
            exam_blocker: None,
            message: String::new(),
        }),
    );
    drop(server_stream);
    let resp = client.join().unwrap();
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    assert!(resp.contains(r#""sent":2"#), "{resp}");
    assert!(resp.contains(r#""skipped_exam":2"#), "{resp}");
    assert!(
        resp.contains(r#""skipped_machine_ids":["MAY01","MAY03"]"#),
        "{resp}"
    );

    // Đích chỉ định bị chặn: lỗi rõ để giáo viên hoãn điểm danh.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let client = thread::spawn(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        resp
    });
    let (mut server_stream, _) = listener.accept().unwrap();
    respond_checkin_result(
        &mut server_stream,
        8,
        Err(ActionError::server_error(
            "Chưa gửi điểm danh được: máy MAY01 đang làm bài kiểm tra lý thuyết chưa nộp",
        )),
    );
    drop(server_stream);
    let resp = client.join().unwrap();
    assert!(resp.starts_with("HTTP/1.1 500"), "{resp}");
    assert!(resp.contains("đang làm bài kiểm tra lý thuyết"), "{resp}");
}

#[test]
fn wol_broadcast_and_lan_subnet_validation() {
    assert_eq!(validate_wol_broadcast(None).unwrap(), "255.255.255.255");
    assert_eq!(
        validate_wol_broadcast(Some("192.168.1.255")).unwrap(),
        "192.168.1.255"
    );
    for bad in [
        "evil.example.com",
        "255.255.255.255:9",
        "127.0.0.1",
        "0.0.0.0",
        "224.0.0.1",
        "192.168.01.255",
        "999.1.1.1",
        "192.168.1",
    ] {
        assert!(validate_wol_broadcast(Some(bad)).is_err(), "{bad}");
    }

    assert_eq!(validate_lan_subnet(None).unwrap(), "AUTO");
    assert_eq!(validate_lan_subnet(Some("auto")).unwrap(), "AUTO");
    assert_eq!(
        validate_lan_subnet(Some("192.168.1.10/24")).unwrap(),
        "192.168.1.0/24"
    );
    assert_eq!(
        validate_lan_subnet(Some("10.0.0.0/8")).unwrap(),
        "10.0.0.0/8"
    );
    for bad in [
        "0.0.0.0/0",
        "192.168.1.0/33",
        "192.168.1.0",
        "192.168.1.0/024",
        "192.168.01.0/24",
        "evil;rm",
        "192.168.1.0/24;evil",
        "AUTO/24",
    ] {
        assert!(validate_lan_subnet(Some(bad)).is_err(), "{bad}");
    }
}

fn http_request(port: u16, raw_req: &[u8]) -> Vec<u8> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .unwrap();
    stream.write_all(raw_req).unwrap();
    stream.flush().unwrap();
    let mut resp = Vec::new();
    stream.read_to_end(&mut resp).unwrap();
    resp
}

fn authed_request(port: u16, token: &str, method: &str, path: &str, body: &[u8]) -> String {
    let mut req = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-QLPM-Token: {token}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
    req.extend_from_slice(body);
    String::from_utf8_lossy(&http_request(port, &req)).into_owned()
}

#[test]
fn inject_api_token_never_corrupts_js_identifiers() {
    // Regression: token starting with a digit used to turn
    // `window.__QLPM_TOKEN__` into `window.5073...`, a JS syntax
    // error that killed the whole UI script.
    let html = "<script>const embedded = \"__QLPM_TOKEN__\";\nconst t = window.QLPM_API_TOKEN || embedded;</script>";
    let out = inject_api_token(html, "5073d66cdeadbeef");
    assert!(
        out.contains("const embedded = \"5073d66cdeadbeef\";"),
        "{out}"
    );
    assert!(out.contains("window.QLPM_API_TOKEN"), "{out}");
    assert!(!out.contains("window.5073"), "{out}");
    // Fallback injection when the placeholder is absent.
    let out2 = inject_api_token("<head></head><body>x</body>", "abc123");
    assert!(out2.contains("window.QLPM_API_TOKEN=\"abc123\";"), "{out2}");
}

#[test]
fn http_bridge_token_host_origin_targets_and_encrypted_agent() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("qlpm_http_test_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    let html_path = dir.join("index.html");
    fs::write(
            &html_path,
            "<!doctype html><html><head><title>QLPM</title></head><body>QLPM-AI OK<script>const T=\"__QLPM_TOKEN__\";</script></body></html>",
        )
        .unwrap();

    let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
    let tcp_port = server.bound_tcp_port();

    // Agent handshake (challenge-response) + encrypted session.
    let mut agent = TcpStream::connect(("127.0.0.1", tcp_port)).unwrap();
    agent
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let server_nonce = match TeacherPacket::read_from(&mut agent).unwrap() {
        TeacherPacket::Challenge { server_nonce } => server_nonce,
        other => panic!("Expected Challenge, got {other:?}"),
    };
    let agent_nonce = hex_encode(&random_bytes(16));
    AgentPacket::Hello {
        machine_id: "MAY01".into(),
        hostname: "LAB-01".into(),
        student_name: "Lê Minh \"An\"".into(),
        mac_address: "AA:BB:CC:DD:EE:11".into(),
        agent_nonce: agent_nonce.clone(),
        proof: agent_proof(TEST_SECRET, &agent_nonce, &server_nonce, "MAY01"),
    }
    .write_to(&mut agent)
    .unwrap();
    agent.flush().unwrap();
    match TeacherPacket::read_from(&mut agent).unwrap() {
        TeacherPacket::Welcome { accepted, .. } => assert!(accepted),
        other => panic!("Expected Welcome, got {other:?}"),
    }
    let mut session = SecureSession::new(TEST_SECRET, &agent_nonce, &server_nonce, false);
    let send_agent = |agent: &mut TcpStream, session: &mut SecureSession, pkt: &AgentPacket| {
        let sealed = session.seal(&pkt.encode());
        write_frame(agent, &sealed).unwrap();
        agent.flush().unwrap();
    };
    let jpg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x01, 0x02, 0xFF, 0xD9];
    send_agent(
        &mut agent,
        &mut session,
        &AgentPacket::ScreenThumb {
            width: 320,
            height: 180,
            format: "jpeg".into(),
            image_bytes: jpg.clone(),
        },
    );
    send_agent(
        &mut agent,
        &mut session,
        &AgentPacket::SafetyViolation {
            category_code: 6,
            matched_rule: "watchdog_restart".into(),
            detail: "MayTram bị tắt trái phép".into(),
            auto_locked: false,
        },
    );
    send_agent(
        &mut agent,
        &mut session,
        &AgentPacket::ActionAck {
            request_id: 99,
            ok: true,
            summary: "Sẵn sàng".into(),
        },
    );
    for _ in 0..100 {
        if server.latest_thumb("MAY01").is_some()
            && !server.recent_acks().is_empty()
            && !server.recent_violations().is_empty()
        {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }

    let (http_port, http_shutdown) =
        start_http_bridge("127.0.0.1:0", server.clone(), Some(html_path), None, None).unwrap();

    // GET / embeds the per-run token and carries CSP, no CORS.
    let index_resp = String::from_utf8_lossy(&http_request(
        http_port,
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    ))
    .into_owned();
    assert!(index_resp.starts_with("HTTP/1.1 200 OK"));
    assert!(index_resp.contains("Content-Security-Policy:"));
    assert!(index_resp.contains("object-src 'none'"));
    assert!(!index_resp.contains("Access-Control-Allow-Origin"));
    assert!(
        !index_resp.contains("__QLPM_TOKEN__"),
        "placeholder must be replaced"
    );
    let token = index_resp
        .split("const T=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("token embedded in HTML")
        .to_string();
    assert_eq!(token.len(), 64);

    // API without token -> 401; with wrong token -> 401.
    let no_token = String::from_utf8_lossy(&http_request(
        http_port,
        format!(
            "GET /api/info HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n"
        )
        .as_bytes(),
    ))
    .into_owned();
    assert!(no_token.starts_with("HTTP/1.1 401"), "{no_token}");
    let wrong_token = authed_request(http_port, "deadbeef", "GET", "/api/info", b"");
    assert!(wrong_token.starts_with("HTTP/1.1 401"));

    // Evil Host (DNS rebinding) -> 403 even with the token.
    let evil_host = String::from_utf8_lossy(&http_request(
            http_port,
            format!(
                "GET /api/info HTTP/1.1\r\nHost: evil.example.com\r\nX-QLPM-Token: {token}\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        ))
        .into_owned();
    assert!(evil_host.starts_with("HTTP/1.1 403"), "{evil_host}");

    // Cross-site Origin -> 403; OPTIONS gets no CORS headers.
    let evil_origin = String::from_utf8_lossy(&http_request(
            http_port,
            format!(
                "POST /api/action/power?mode=shutdown&targets=all HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nOrigin: http://evil.example.com\r\nX-QLPM-Token: {token}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        ))
        .into_owned();
    assert!(evil_origin.starts_with("HTTP/1.1 403"), "{evil_origin}");
    let options_resp = String::from_utf8_lossy(&http_request(
            http_port,
            format!(
                "OPTIONS /api/action/power HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nOrigin: http://evil.example.com\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        ))
        .into_owned();
    assert!(!options_resp.contains("Access-Control-Allow"));

    // /api/info works with token and never leaks the room secret.
    let info_resp = authed_request(http_port, &token, "GET", "/api/info", b"");
    assert!(info_resp.contains(r#""name":"QLPM-AI""#));
    assert!(!info_resp.contains(TEST_SECRET));
    assert!(!info_resp.contains("room_key"));
    assert!(!info_resp.contains("room_secret"));

    // Stations / thumb / violations.
    let st_resp = authed_request(http_port, &token, "GET", "/api/stations", b"");
    assert!(st_resp.contains(r#""thumb_format":"jpeg""#));
    assert!(st_resp.contains(r#""student_name":"Lê Minh \"An\"""#));

    let thumb_req = format!(
            "GET /api/thumb/MAY01?seq=1 HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nX-QLPM-Token: {token}\r\nConnection: close\r\n\r\n"
        );
    let thumb_resp = http_request(http_port, thumb_req.as_bytes());
    let split_pos = thumb_resp
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .unwrap();
    assert!(String::from_utf8_lossy(&thumb_resp[..split_pos]).contains("image/jpeg"));
    assert_eq!(&thumb_resp[split_pos + 4..], jpg.as_slice());

    let v_resp = authed_request(http_port, &token, "GET", "/api/violations", b"");
    assert!(v_resp.contains("watchdog_restart"));

    // Layout roundtrip.
    let layout_json = br#"{"rows":["Day 1","Day 2"],"machines":{},"order":["MAY01"]}"#;
    let save_resp = authed_request(http_port, &token, "POST", "/api/layout", layout_json);
    assert!(save_resp.starts_with("HTTP/1.1 200 OK"), "{save_resp}");
    let get_layout = authed_request(http_port, &token, "GET", "/api/layout", b"");
    assert!(get_layout.contains(r#""rows":["Day 1","Day 2"]"#));

    // Missing targets -> 400 (never whole room); targets=all works.
    let no_targets = authed_request(http_port, &token, "POST", "/api/action/lock", b"");
    assert!(no_targets.starts_with("HTTP/1.1 400"), "{no_targets}");
    let empty_targets = authed_request(http_port, &token, "POST", "/api/action/lock?targets=", b"");
    assert!(empty_targets.starts_with("HTTP/1.1 400"));
    let all_targets = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/lock?targets=all",
        b"",
    );
    assert!(all_targets.starts_with("HTTP/1.1 200 OK"), "{all_targets}");
    // Skip the automatic SetBubble pushed on connect.
    let pkt = loop {
        let frame = read_frame(&mut agent).unwrap();
        let pkt = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
        if !matches!(pkt, TeacherPacket::SetBubble { .. }) {
            break pkt;
        }
    };
    assert!(matches!(
        pkt,
        TeacherPacket::SetScreenLock { locked: true, .. }
    ));

    // Power without mode -> 400 (no default shutdown).
    let no_mode = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/power?targets=MAY01",
        b"",
    );
    assert!(no_mode.starts_with("HTTP/1.1 400"), "{no_mode}");

    // Stream mode + checkin + internet-lock with explicit targets.
    let sm_resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/stream-mode?mode=hd&targets=MAY01",
        b"",
    );
    assert!(sm_resp.starts_with("HTTP/1.1 200 OK"));
    let frame = read_frame(&mut agent).unwrap();
    match TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap() {
        TeacherPacket::SetStreamMode {
            hd, width, height, ..
        } => {
            assert!(hd);
            assert_eq!((width, height), (1280, 720));
        }
        other => panic!("Expected SetStreamMode, got {other:?}"),
    }

    let net_resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/internet-lock?enabled=false&targets=all",
        b"",
    );
    assert!(net_resp.starts_with("HTTP/1.1 200 OK"));
    let frame = read_frame(&mut agent).unwrap();
    match TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap() {
        TeacherPacket::SetHardInternetLock {
            enabled,
            teacher_lan_subnet,
            ..
        } => {
            assert!(!enabled);
            assert_eq!(teacher_lan_subnet, "AUTO");
        }
        other => panic!("Expected SetHardInternetLock, got {other:?}"),
    }

    // Send-file with explicit target.
    let payload = b"De thi Tin hoc 7";
    let send_file_resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/send-file?filename=DeThi.txt&subdir=BaiTap&targets=MAY01",
        payload,
    );
    assert!(
        send_file_resp.starts_with("HTTP/1.1 200 OK"),
        "{send_file_resp}"
    );
    let frame = read_frame(&mut agent).unwrap();
    assert!(matches!(
        TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap(),
        TeacherPacket::PushFile { .. }
    ));

    http_shutdown.store(true, Ordering::SeqCst);
    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn parse_flat_json_strings_escapes_and_literals() {
    let fields = parse_flat_json(
        r#"{"name":"Phòng Tin học 2","code":"a\"b\\c","confirm":true,"n":3}"#.as_bytes(),
    )
    .unwrap();
    assert_eq!(fields["name"], "Phòng Tin học 2");
    assert_eq!(fields["code"], "a\"b\\c");
    assert_eq!(fields["confirm"], "true");
    let unicode = parse_flat_json(br#"{"name":"Ph\u00f2ng \ud83d\ude00"}"#).unwrap();
    assert_eq!(unicode["name"], "Phòng \u{1F600}");
    assert!(parse_flat_json(br#"{"name":{"nested":1}}"#).is_err());
    assert!(parse_flat_json(b"not json").is_err());
    assert!(parse_flat_json(br#"{"name":"x"} trailing"#).is_err());
    assert!(parse_flat_json(b"{}").unwrap().is_empty());
}

#[test]
fn rooms_api_token_auth_crud_switch_and_no_code_or_key_leak() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("qlpm_http_rooms_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    let html_path = dir.join("index.html");
    fs::write(
        &html_path,
        "<html><head></head><body><script>const T=\"__QLPM_TOKEN__\";</script></body></html>",
    )
    .unwrap();

    // Migrated legacy room is the first active profile.
    let store = RoomStore::load_or_migrate(
        dir.join(crate::rooms::ROOMS_FILE_NAME),
        Some(dir.join("teacher_config.conf")),
        Some(("Phòng Tin học 1".into(), TEST_SECRET.into())),
    )
    .unwrap();
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin học 1".into(),
        dir.clone(),
    )
    .unwrap();
    let switched = Arc::new(Mutex::new(Vec::<String>::new()));
    let switched_cb = Arc::clone(&switched);
    let hooks = RoomHooks {
        store: Arc::new(Mutex::new(store)),
        on_room_switched: Arc::new(move |name: &str| {
            switched_cb.lock().unwrap().push(name.to_string())
        }),
    };
    let (http_port, http_shutdown) = start_http_bridge(
        "127.0.0.1:0",
        server.clone(),
        Some(html_path),
        None,
        Some(hooks),
    )
    .unwrap();
    let index = String::from_utf8_lossy(&http_request(
        http_port,
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    ))
    .into_owned();
    let token = index
        .split("const T=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_string();

    // No token -> 401, same as every /api/* route.
    let no_token = String::from_utf8_lossy(&http_request(
        http_port,
        format!(
            "GET /api/rooms HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n"
        )
        .as_bytes(),
    ))
    .into_owned();
    assert!(no_token.starts_with("HTTP/1.1 401"), "{no_token}");

    let list = authed_request(http_port, &token, "GET", "/api/rooms", b"");
    assert!(list.contains("Phòng Tin học 1"), "{list}");
    assert!(
        !list.contains(TEST_SECRET),
        "derived key must never be returned: {list}"
    );

    // Create Phòng Tin học 2: code/derived key never echo back.
    let created = authed_request(
        http_port,
        &token,
        "POST",
        "/api/rooms",
        r#"{"name":"Phòng Tin học 2","code":"P2B2"}"#.as_bytes(),
    );
    assert!(created.starts_with("HTTP/1.1 200 OK"), "{created}");
    assert!(created.contains("Phòng Tin học 2"), "{created}");
    assert!(
        !created.contains("P2B2"),
        "code must never be returned: {created}"
    );
    let derived2 = qlpm_common::discovery::derive_room_key("Phòng Tin học 2", "P2B2");
    assert!(
        !created.contains(&derived2),
        "derived key must never be returned"
    );
    assert_eq!(
        server.room_name(),
        "Phòng Tin học 1",
        "create must not switch"
    );

    // Find the new room id from the list response.
    let id2 = created
        .split("\"name\":\"Phòng Tin học 2\"")
        .next()
        .and_then(|head| head.rsplit("\"id\":\"").next())
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_string();
    assert!(!id2.is_empty());

    // Select switches the running server without restart.
    let selected = authed_request(
        http_port,
        &token,
        "POST",
        &format!("/api/rooms/{id2}/select"),
        b"{}",
    );
    assert!(selected.starts_with("HTTP/1.1 200 OK"), "{selected}");
    assert_eq!(server.room_name(), "Phòng Tin học 2");
    assert_eq!(switched.lock().unwrap().as_slice(), ["Phòng Tin học 2"]);
    let info = authed_request(http_port, &token, "GET", "/api/info", b"");
    assert!(info.contains("Phòng Tin học 2"), "{info}");

    // Rename active room without code -> 400; with code -> applies.
    let bad_edit = authed_request(
        http_port,
        &token,
        "POST",
        &format!("/api/rooms/{id2}/edit"),
        r#"{"name":"Phòng Tin học 2B"}"#.as_bytes(),
    );
    assert!(bad_edit.starts_with("HTTP/1.1 400"), "{bad_edit}");
    assert_eq!(server.room_name(), "Phòng Tin học 2");
    let edited = authed_request(
        http_port,
        &token,
        "POST",
        &format!("/api/rooms/{id2}/edit"),
        r#"{"name":"Phòng Tin học 2B","code":"P2B2"}"#.as_bytes(),
    );
    assert!(edited.starts_with("HTTP/1.1 200 OK"), "{edited}");
    assert_eq!(server.room_name(), "Phòng Tin học 2B");

    // Delete needs explicit confirm; deleting the active room
    // switches back to the remaining profile.
    let unconfirmed = authed_request(
        http_port,
        &token,
        "POST",
        &format!("/api/rooms/{id2}/delete"),
        b"{}",
    );
    assert!(unconfirmed.starts_with("HTTP/1.1 400"), "{unconfirmed}");
    let deleted = authed_request(
        http_port,
        &token,
        "POST",
        &format!("/api/rooms/{id2}/delete"),
        br#"{"confirm":true}"#,
    );
    assert!(deleted.starts_with("HTTP/1.1 200 OK"), "{deleted}");
    assert_eq!(server.room_name(), "Phòng Tin học 1");

    http_shutdown.store(true, Ordering::SeqCst);
    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn new_action_packet_validation() {
    // RemoteInput: move forces request_id 0, others keep it.
    let mv = build_remote_input_packet(Some("kind=1&x=500&y=250&targets=MAY01"), 77).unwrap();
    assert_eq!(
        mv,
        TeacherPacket::RemoteInput {
            request_id: 0,
            kind: 1,
            x: 500,
            y: 250,
            button: 0,
            wheel: 0,
            key_code: 0,
            modifiers: 0,
            text: String::new(),
        }
    );
    let key = build_remote_input_packet(Some("kind=5&key=65&modifiers=3"), 78).unwrap();
    assert!(matches!(
        key,
        TeacherPacket::RemoteInput {
            request_id: 78,
            key_code: 65,
            modifiers: 3,
            ..
        }
    ));
    let txt = build_remote_input_packet(Some("kind=7&text=Hello%20class"), 79).unwrap();
    assert!(
        matches!(txt, TeacherPacket::RemoteInput { kind: 7, ref text, .. } if text == "Hello class")
    );
    // Invalid inputs are rejected, never clamped silently.
    for bad in [
        "x=1&y=2", // missing kind
        "kind=0&x=1&y=2",
        "kind=8&x=1&y=2",
        "kind=1&x=1001&y=2", // permille out of range
        "kind=1&y=2",        // missing x for move
        "kind=2&x=1&y=2&button=3",
        "kind=4&x=1&y=2&wheel=0",
        "kind=4&x=1&y=2&wheel=abc",
        "kind=5", // missing key
        "kind=5&key=0",
        "kind=5&key=65&modifiers=16",
        "kind=7", // missing text
        "kind=abc&x=1&y=2",
    ] {
        assert!(
            build_remote_input_packet(Some(bad), 1).is_err(),
            "must reject: {bad}"
        );
    }
    let long_text = format!(
        "kind=7&text={}",
        "a".repeat(MAX_REMOTE_INPUT_TEXT_CHARS + 1)
    );
    assert!(build_remote_input_packet(Some(&long_text), 1).is_err());

    // Bubble: enabled required, machine number validated, chat off by default.
    assert!(parse_bubble_params(Some("locked=true")).is_err());
    assert!(parse_bubble_params(Some("enabled=maybe")).is_err());
    assert!(parse_bubble_params(Some("enabled=true&chat_enabled=maybe")).is_err());
    assert!(parse_bubble_params(Some("enabled=true&machine_number=07%3Cscript%3E")).is_err());
    let bubble = parse_bubble_params(Some(
        "enabled=true&locked=true&machine_number=07&chat_enabled=true",
    ))
    .unwrap();
    assert!(bubble.enabled && bubble.locked && bubble.chat_enabled);
    assert_eq!(bubble.machine_number.as_deref(), Some("07"));
    let bubble = parse_bubble_params(Some("enabled=false")).unwrap();
    assert!(
        !bubble.enabled
            && !bubble.locked
            && !bubble.chat_enabled
            && bubble.machine_number.is_none()
    );
    let long_number = format!("enabled=true&machine_number={}", "7".repeat(21));
    assert!(parse_bubble_params(Some(&long_number)).is_err());

    // Rules: at least one rule, each boolean.
    assert!(parse_rules_params(Some("targets=all")).is_err());
    assert!(parse_rules_params(Some("app_lock=maybe")).is_err());
    let rules = parse_rules_params(Some("internet_lock=true&sensitive_keywords=false")).unwrap();
    assert_eq!(rules.internet_lock, Some(true));
    assert_eq!(rules.sensitive_keywords, Some(false));
    assert_eq!(rules.app_lock, None);

    // Message: text required, title defaults.
    assert!(build_message_packet(Some("title=Hi"), 1).is_err());
    assert!(build_message_packet(Some("text=%20%20"), 1).is_err());
    let msg = build_message_packet(Some("text=Chao%20ca%20lop"), 6).unwrap();
    assert!(
        matches!(msg, TeacherPacket::ShowMessage { ref title, ref text, .. }
            if title == "Thông báo từ giáo viên" && text == "Chao ca lop")
    );
    let long_title = format!(
        "text=x&title={}",
        "a".repeat(MAX_SHOW_MESSAGE_TITLE_CHARS + 1)
    );
    assert!(build_message_packet(Some(&long_title), 1).is_err());
}

#[test]
fn classroom_action_apis_dispatch_and_validate() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("qlpm_http_classroom_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    let html_path = dir.join("index.html");
    fs::write(
        &html_path,
        "<html><head></head><body><script>const T=\"__QLPM_TOKEN__\";</script></body></html>",
    )
    .unwrap();
    let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
    let tcp_port = server.bound_tcp_port();

    let mut agent = TcpStream::connect(("127.0.0.1", tcp_port)).unwrap();
    agent
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let server_nonce = match TeacherPacket::read_from(&mut agent).unwrap() {
        TeacherPacket::Challenge { server_nonce } => server_nonce,
        other => panic!("Expected Challenge, got {other:?}"),
    };
    let agent_nonce = hex_encode(&random_bytes(16));
    AgentPacket::Hello {
        machine_id: "MAY01".into(),
        hostname: "LAB-01".into(),
        student_name: "HS MAY01".into(),
        mac_address: "AA:BB:CC:DD:EE:11".into(),
        agent_nonce: agent_nonce.clone(),
        proof: agent_proof(TEST_SECRET, &agent_nonce, &server_nonce, "MAY01"),
    }
    .write_to(&mut agent)
    .unwrap();
    agent.flush().unwrap();
    assert!(matches!(
        TeacherPacket::read_from(&mut agent).unwrap(),
        TeacherPacket::Welcome { accepted: true, .. }
    ));
    let mut session = SecureSession::new(TEST_SECRET, &agent_nonce, &server_nonce, false);
    let recv_teacher = |agent: &mut TcpStream, session: &mut SecureSession| loop {
        // Skip the automatic SetBubble pushed on (re)connect.
        let frame = read_frame(agent).unwrap();
        let packet = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
        if !matches!(packet, TeacherPacket::SetBubble { .. }) {
            break packet;
        }
    };
    let recv_any = |agent: &mut TcpStream, session: &mut SecureSession| {
        let frame = read_frame(agent).unwrap();
        TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap()
    };
    for _ in 0..500 {
        if server.connected_stations().len() == 1 {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }

    let (http_port, http_shutdown) =
        start_http_bridge("127.0.0.1:0", server.clone(), Some(html_path), None, None).unwrap();
    let index_resp = String::from_utf8_lossy(&http_request(
        http_port,
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    ))
    .into_owned();
    let token = index_resp
        .split("const T=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("token embedded")
        .to_string();

    // Stations JSON carries the new classroom fields with defaults.
    let stations = authed_request(http_port, &token, "GET", "/api/stations", b"");
    for field in [
        "\"hand\":false",
        "\"help\":false",
        "\"done\":false",
        "\"student_message\":\"\"",
        "\"student_event_at\":\"\"",
        "\"checkin_pending\":false",
        "\"collected_dir\":\"\"",
        "\"last_collect_summary\":\"\"",
    ] {
        assert!(
            stations.contains(field),
            "stations missing {field}: {stations}"
        );
    }

    // Check-in then cancel toggles checkin_pending.
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/checkin?targets=MAY01",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    assert!(matches!(
        recv_teacher(&mut agent, &mut session),
        TeacherPacket::RequestCheckIn { .. }
    ));
    let stations = authed_request(http_port, &token, "GET", "/api/stations", b"");
    assert!(stations.contains("\"checkin_pending\":true"), "{stations}");
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/checkin-cancel?targets=MAY01",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    assert!(matches!(
        recv_teacher(&mut agent, &mut session),
        TeacherPacket::CancelCheckIn { .. }
    ));
    let stations = authed_request(http_port, &token, "GET", "/api/stations", b"");
    assert!(stations.contains("\"checkin_pending\":false"), "{stations}");
    // Targets stay mandatory for the new actions too.
    let resp = authed_request(http_port, &token, "POST", "/api/action/checkin-cancel", b"");
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");

    // Remote input move: request_id 0 in response and packet.
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/remote-input?kind=1&x=500&y=500&targets=MAY01",
        b"",
    );
    assert!(resp.contains("\"request_id\":0"), "{resp}");
    assert!(matches!(
        recv_teacher(&mut agent, &mut session),
        TeacherPacket::RemoteInput {
            request_id: 0,
            kind: 1,
            x: 500,
            y: 500,
            ..
        }
    ));
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/remote-input?kind=9&x=1&y=2&targets=MAY01",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");

    // Machine number: exactly one target, persisted, pushed to station.
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/machine-number?number=07&targets=all",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/machine-number?number=07&targets=MAY01",
        b"",
    );
    assert!(resp.contains("\"machine_number\":\"07\""), "{resp}");
    assert!(resp.contains("\"saved\":true"), "{resp}");
    // Bubble + message dispatch. Bubble keeps the assigned number when
    // machine_number is not given, and can open chat.
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/bubble?enabled=true&locked=true&chat_enabled=true&targets=MAY01",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    let stations = authed_request(http_port, &token, "GET", "/api/stations", b"");
    for field in [
        "\"machine_number\":\"07\"",
        "\"bubble_enabled\":true",
        "\"bubble_locked\":true",
        "\"chat_enabled\":true",
        "\"internet_lock\":false",
        "\"app_lock\":true",
        "\"sensitive_keywords\":true",
        "\"coccoc_lock\":true",
    ] {
        assert!(
            stations.contains(field),
            "stations missing {field}: {stations}"
        );
    }
    // Hand-clear sends a confirmation ShowMessage.
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/hand-clear?targets=MAY01",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    // Partial rules update: every rule toggles via SetRules tag 118,
    // unspecified rules keep the station's current state.
    let resp = authed_request(
            http_port, &token, "POST",
            "/api/action/rules?internet_lock=true&app_lock=false&sensitive_keywords=false&coccoc_lock=false&targets=MAY01", b"",
        );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    let stations = authed_request(http_port, &token, "GET", "/api/stations", b"");
    assert!(stations.contains("\"internet_lock\":true"), "{stations}");
    assert!(stations.contains("\"app_lock\":false"), "{stations}");
    assert!(
        stations.contains("\"sensitive_keywords\":false"),
        "{stations}"
    );
    assert!(stations.contains("\"coccoc_lock\":false"), "{stations}");
    // Partial re-enable keeps the other rules as they were.
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/rules?app_lock=true&targets=MAY01",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    let stations = authed_request(http_port, &token, "GET", "/api/stations", b"");
    assert!(stations.contains("\"app_lock\":true"), "{stations}");
    assert!(stations.contains("\"internet_lock\":true"), "{stations}");
    assert!(stations.contains("\"coccoc_lock\":false"), "{stations}");
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/rules?targets=MAY01",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
    // Drain queued packets: number push, bubble, hand-clear
    // confirmation, rules x2 (auto-bubble was skipped earlier).
    let mut seen = Vec::new();
    for _ in 0..5 {
        seen.push(format!("{:?}", recv_any(&mut agent, &mut session)));
    }
    let seen = seen.join(" | ");
    assert!(seen.contains("machine_number: \"07\""), "{seen}");
    assert!(seen.contains("chat_enabled: true"), "{seen}");
    assert!(seen.contains("ShowMessage"), "{seen}");
    assert!(seen.contains("SetRules"), "{seen}");
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/message?title=Thong%20bao&text=Chao%20ca%20lop&targets=all",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    assert!(matches!(
        recv_teacher(&mut agent, &mut session),
        TeacherPacket::ShowMessage { ref text, .. } if text == "Chao ca lop"
    ));
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/message?targets=MAY01",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");

    // Open-collected: server-derived BaiDaThu root, client path ignored.
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/open-collected?path=/etc/passwd",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    assert!(resp.contains("BaiDaThu"), "{resp}");
    assert!(!resp.contains("/etc/passwd"), "{resp}");
    assert!(dir.join("BaiDaThu").is_dir());

    // New routes still require the token.
    let resp = authed_request(
        http_port,
        "deadbeef",
        "POST",
        "/api/action/open-collected",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 401"), "{resp}");

    http_shutdown.store(true, Ordering::SeqCst);
    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}
#[test]
fn paths_settings_send_files_usb_lock_and_exam_collect_api() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("qlpm_http_paths_{nanos}"));
    let send_dir = dir.join("DeThi");
    let collect_dir = dir.join("BaiKiemTra");
    fs::create_dir_all(send_dir.join("ThuMucCon")).unwrap();
    fs::write(send_dir.join("De_Le.txt"), b"de le").unwrap();
    fs::write(send_dir.join("De_Chan.txt"), b"de chan!").unwrap();
    fs::write(send_dir.join("ThuMucCon").join("An.txt"), b"an").unwrap();
    let html_path = dir.join("index.html");
    fs::write(
        &html_path,
        "<html><head></head><body><script>const T=\"__QLPM_TOKEN__\";</script></body></html>",
    )
    .unwrap();
    let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
    let tcp_port = server.bound_tcp_port();

    let mut agent = TcpStream::connect(("127.0.0.1", tcp_port)).unwrap();
    agent
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let server_nonce = match TeacherPacket::read_from(&mut agent).unwrap() {
        TeacherPacket::Challenge { server_nonce } => server_nonce,
        other => panic!("Expected Challenge, got {other:?}"),
    };
    let agent_nonce = hex_encode(&random_bytes(16));
    AgentPacket::Hello {
        machine_id: "MAY01".into(),
        hostname: "LAB-01".into(),
        student_name: "HS MAY01".into(),
        mac_address: "AA:BB:CC:DD:EE:11".into(),
        agent_nonce: agent_nonce.clone(),
        proof: agent_proof(TEST_SECRET, &agent_nonce, &server_nonce, "MAY01"),
    }
    .write_to(&mut agent)
    .unwrap();
    agent.flush().unwrap();
    assert!(matches!(
        TeacherPacket::read_from(&mut agent).unwrap(),
        TeacherPacket::Welcome { accepted: true, .. }
    ));
    let mut session = SecureSession::new(TEST_SECRET, &agent_nonce, &server_nonce, false);
    let recv_teacher = |agent: &mut TcpStream, session: &mut SecureSession| loop {
        let frame = read_frame(agent).unwrap();
        let packet = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
        if !matches!(packet, TeacherPacket::SetBubble { .. }) {
            break packet;
        }
    };
    for _ in 0..500 {
        if server.connected_stations().len() == 1 {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }

    let (http_port, http_shutdown) = start_http_bridge(
        "127.0.0.1:0",
        server.clone(),
        Some(html_path.clone()),
        None,
        None,
    )
    .unwrap();
    let index_resp = String::from_utf8_lossy(&http_request(
        http_port,
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    ))
    .into_owned();
    let token = index_resp
        .split("const T=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("token embedded")
        .to_string();
    let enc = |p: &PathBuf| {
        p.to_string_lossy()
            .replace('%', "%25")
            .replace('\\', "%5C")
            .replace(' ', "%20")
            .replace('&', "%26")
    };

    // Mặc định: send rỗng, collect là server_data/BaiDaThu (dir/BaiDaThu).
    let resp = authed_request(http_port, &token, "GET", "/api/settings/paths", b"");
    assert!(resp.contains("\"send_dir\":\"\""), "{resp}");
    assert!(resp.contains("BaiDaThu"), "{resp}");
    let resp = authed_request(http_port, &token, "GET", "/api/send-files", b"");
    assert!(resp.contains("\"files\":[]"), "{resp}");

    // Đường dẫn tương đối bị từ chối; tuyệt đối được lưu bền vững.
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/settings/paths?send_dir=tuong-doi",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        &format!(
            "/api/settings/paths?send_dir={}&collect_dir={}",
            enc(&send_dir),
            enc(&collect_dir)
        ),
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    assert!(
        collect_dir.is_dir(),
        "collect_dir được tạo để kiểm chứng ghi được"
    );
    assert!(dir.join("teacher_paths.conf").is_file());

    // Liệt kê chỉ tệp thường thẳng trong send_dir, kèm dung lượng.
    let resp = authed_request(http_port, &token, "GET", "/api/send-files", b"");
    assert!(
        resp.contains("\"name\":\"De_Chan.txt\",\"size\":8"),
        "{resp}"
    );
    assert!(resp.contains("\"name\":\"De_Le.txt\",\"size\":5"), "{resp}");
    assert!(
        !resp.contains("An.txt"),
        "không liệt kê thư mục con: {resp}"
    );

    // Gửi từ thư mục: PushFile đúng nội dung; traversal bị chặn.
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/send-from-folder?filename=De_Le.txt&targets=MAY01",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    match recv_teacher(&mut agent, &mut session) {
        TeacherPacket::PushFile {
            filename,
            data,
            dest_subdir,
            ..
        } => {
            assert_eq!(filename, "De_Le.txt");
            assert_eq!(data, b"de le");
            assert_eq!(dest_subdir, "BaiTap");
        }
        other => panic!("Expected PushFile, got {other:?}"),
    }
    for bad in [
        "..%2Fteacher_paths.conf",
        "ThuMucCon%2FAn.txt",
        "KhongCo.txt",
    ] {
        let resp = authed_request(
            http_port,
            &token,
            "POST",
            &format!("/api/action/send-from-folder?filename={bad}&targets=MAY01"),
            b"",
        );
        assert!(resp.starts_with("HTTP/1.1 400"), "{bad}: {resp}");
    }

    // Khóa USB: thiếu locked/targets là 400; đúng thì SetUsbLock tới agent.
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/usb-lock?targets=MAY01",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/usb-lock?locked=true",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/usb-lock?locked=true&targets=MAY01",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    assert!(matches!(
        recv_teacher(&mut agent, &mut session),
        TeacherPacket::SetUsbLock { locked: true, .. }
    ));
    // Stations JSON có usb_locked/usb_lock_error.
    let stations = authed_request(http_port, &token, "GET", "/api/stations", b"");
    assert!(stations.contains("\"usb_locked\":false"), "{stations}");
    assert!(stations.contains("\"usb_lock_error\":\"\""), "{stations}");

    // Thu kiểm tra qua HTTP: exam=1 đăng ký phiên hai pha.
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/collect?exam=1&targets=MAY01",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    let collect_id = match recv_teacher(&mut agent, &mut session) {
        TeacherPacket::CollectFiles {
            request_id,
            source_dir,
            ..
        } => {
            assert_eq!(source_dir, "NopBai");
            request_id
        }
        other => panic!("Expected CollectFiles, got {other:?}"),
    };
    let send_agent = |agent: &mut TcpStream, session: &mut SecureSession, pkt: &AgentPacket| {
        let sealed = session.seal(&pkt.encode());
        write_frame(agent, &sealed).unwrap();
        agent.flush().unwrap();
    };
    send_agent(
        &mut agent,
        &mut session,
        &AgentPacket::FileCollected {
            request_id: collect_id,
            relative_path: "BaiLam.txt".into(),
            data: b"bai lam".to_vec(),
        },
    );
    send_agent(
        &mut agent,
        &mut session,
        &AgentPacket::ActionAck {
            request_id: collect_id,
            ok: true,
            summary: "Đã thu 1 tệp (7 bytes) từ 'NopBai'".into(),
        },
    );
    // Pha 2: gói xóa đúng tệp đã thu, bài lưu dưới collect_dir đã chọn.
    match recv_teacher(&mut agent, &mut session) {
        TeacherPacket::DeleteCollectedFiles { relative_paths, .. } => {
            assert_eq!(relative_paths, vec!["BaiLam.txt"]);
        }
        other => panic!("Expected DeleteCollectedFiles, got {other:?}"),
    }
    let mut found = false;
    for room in fs::read_dir(&collect_dir).unwrap().flatten() {
        for date in fs::read_dir(room.path()).unwrap().flatten() {
            for sess in fs::read_dir(date.path()).unwrap().flatten() {
                if sess.path().join("BaiLam.txt").is_file() {
                    found = true;
                }
            }
        }
    }
    assert!(
        found,
        "bài thu phải nằm dưới collect_dir/<phòng>/<ngày>/<giờ>_MAY01"
    );

    // pick-folder: kind sai là 400; ngoài Windows lỗi rõ 501 + đủ trường.
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/pick-folder?kind=sai",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
    #[cfg(not(windows))]
    {
        let resp = authed_request(
            http_port,
            &token,
            "POST",
            "/api/action/pick-folder?kind=send",
            b"",
        );
        assert!(resp.starts_with("HTTP/1.1 501"), "{resp}");
        assert!(resp.contains("\"ok\":false"), "{resp}");
        assert!(resp.contains("\"path\":\"\""), "{resp}");
        assert!(resp.contains("Windows"), "{resp}");
    }

    http_shutdown.store(true, Ordering::SeqCst);
    server.shutdown();

    // Khởi động lại server cùng data_dir: lựa chọn thư mục còn nguyên.
    let server2 = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
    let settings = server2.paths_settings();
    assert_eq!(settings.send_dir, send_dir.to_string_lossy().into_owned());
    assert_eq!(
        settings.collect_dir,
        collect_dir.to_string_lossy().into_owned()
    );
    server2.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn attendance_and_activity_log_apis_contract_auth_and_csv_export() {
    use crate::records::{ActivityEntry, LocalDateTime, RecordsStore};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("qlpm_http_records_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    let html_path = dir.join("index.html");
    fs::write(
            &html_path,
            "<!doctype html><html><head><title>QLPM</title></head><body><script>const T=\"__QLPM_TOKEN__\";</script></body></html>",
        )
        .unwrap();

    // Seed one attendance row + one activity row on disk.
    let store = RecordsStore::new(dir.clone());
    let entry = store
        .record_checkin(
            "Phòng Tin 1",
            "MAY01",
            "07",
            "HS07",
            "Nguyen Van A",
            "7A9",
            &LocalDateTime::new("2026-12-27", "08:58:00").unwrap(),
        )
        .unwrap();
    store
        .append_activity(&ActivityEntry {
            at: "2026-12-27T08:59:00".into(),
            room: "Phòng Tin 1".into(),
            machine_id: "MAY01".into(),
            machine_number: "07".into(),
            student_name: "Nguyen Van A (7A9)".into(),
            kind: "hand-raise".into(),
            detail: "✋ Giơ tay".into(),
        })
        .unwrap();

    // Same machine id in another room: the default view must not mix
    // the two rooms, the all-rooms view must show both.
    let entry_room2 = store
        .record_checkin(
            "Phòng Tin 2",
            "MAY01",
            "01",
            "HS01",
            "Tran Thi B",
            "8A11",
            &LocalDateTime::new("2026-12-27", "08:58:00").unwrap(),
        )
        .unwrap();
    store
        .append_activity(&ActivityEntry {
            at: "2026-12-27T08:59:30".into(),
            room: "Phòng Tin 2".into(),
            machine_id: "MAY01".into(),
            machine_number: "01".into(),
            student_name: "Tran Thi B (8A11)".into(),
            kind: "hand-raise".into(),
            detail: "Giơ tay phòng 2".into(),
        })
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
    let (http_port, http_shutdown) =
        start_http_bridge("127.0.0.1:0", server.clone(), Some(html_path), None, None).unwrap();
    let index_resp = String::from_utf8_lossy(&http_request(
        http_port,
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    ))
    .into_owned();
    let token = index_resp
        .split("const T=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("token embedded in HTML")
        .to_string();

    // Token required, same as every other /api/* route.
    let resp = authed_request(
        http_port,
        "deadbeef",
        "GET",
        "/api/attendance?date=2026-12-27",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 401"), "{resp}");
    let resp = authed_request(
        http_port,
        "deadbeef",
        "GET",
        "/api/activity-log/export?date=2026-12-27",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 401"), "{resp}");

    // Attendance list: exact contract fields.
    let resp = authed_request(
        http_port,
        &token,
        "GET",
        "/api/attendance?date=2026-12-27",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    for field in [
        r#""date":"2026-12-27""#,
        r#""entries":["#,
        r#""room":"Phòng Tin 1""#,
        r#""class_name":"7A9""#,
        r#""period":"Tiết 3 (sáng)""#,
        r#""machine_id":"MAY01""#,
        r#""machine_number":"07""#,
        r#""user_name":"HS07""#,
        r#""student_name":"Nguyen Van A""#,
        r#""checked_at":"2026-12-27T08:58:00""#,
    ] {
        assert!(resp.contains(field), "missing {field} in {resp}");
    }
    assert!(resp.contains(&format!(r#""id":"{}""#, entry.id)), "{resp}");
    // Default room scope = current room only.
    assert!(resp.contains(r#""room_filter":"Phòng Tin 1""#), "{resp}");
    assert!(
        !resp.contains("Tran Thi B"),
        "phòng khác lọt vào mặc định: {resp}"
    );
    let resp_all = authed_request(
        http_port,
        &token,
        "GET",
        "/api/attendance?date=2026-12-27&room=all",
        b"",
    );
    assert!(resp_all.contains(r#""room_filter":"all""#), "{resp_all}");
    assert!(
        resp_all.contains("Nguyen Van A") && resp_all.contains("Tran Thi B"),
        "{resp_all}"
    );
    assert!(resp_all.contains(r#""room":"Phòng Tin 2""#), "{resp_all}");
    let encode_room = |raw: &str| -> String { raw.bytes().map(|b| format!("%{b:02X}")).collect() };
    let resp_room2 = authed_request(
        http_port,
        &token,
        "GET",
        &format!(
            "/api/attendance?date=2026-12-27&room={}",
            encode_room("Phòng Tin 2")
        ),
        b"",
    );
    assert!(resp_room2.contains("Tran Thi B"), "{resp_room2}");
    assert!(!resp_room2.contains("Nguyen Van A"), "{resp_room2}");

    // Teacher fixes the mistyped name/class by id (URL-encoded UTF-8).
    let encode = |raw: &str| -> String { raw.bytes().map(|b| format!("%{b:02X}")).collect() };
    let path = format!(
        "/api/attendance/update?id={}&student_name={}&class_name=7A10",
        entry.id,
        encode("Nguyễn Văn An")
    );
    let resp = authed_request(http_port, &token, "POST", &path, b"");
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    assert!(resp.contains(r#""ok":true"#), "{resp}");
    assert!(resp.contains(r#""student_name":"Nguyễn Văn An""#), "{resp}");
    assert!(resp.contains(r#""class_name":"7A10""#), "{resp}");
    // Editing by id is not limited to the current-room view.
    let path = format!(
        "/api/attendance/update?id={}&student_name={}",
        entry_room2.id,
        encode("Trần Thị Bình")
    );
    let resp = authed_request(http_port, &token, "POST", &path, b"");
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    assert!(resp.contains(r#""room":"Phòng Tin 2""#), "{resp}");
    // Unknown id -> 404 with a clear error; empty name -> 400.
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/attendance/update?id=khong-co&student_name=X",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 404"), "{resp}");
    let path = format!("/api/attendance/update?id={}&student_name=%20", entry.id);
    let resp = authed_request(http_port, &token, "POST", &path, b"");
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");

    // Activity list + invalid date.
    let resp = authed_request(
        http_port,
        &token,
        "GET",
        "/api/activity-log?date=2026-12-27",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    for field in [
        r#""at":"2026-12-27T08:59:00""#,
        r#""kind":"hand-raise""#,
        r#""machine_number":"07""#,
        "Giơ tay",
    ] {
        assert!(resp.contains(field), "missing {field} in {resp}");
    }
    assert!(resp.contains(r#""room_filter":"Phòng Tin 1""#), "{resp}");
    assert!(
        !resp.contains("Giơ tay phòng 2"),
        "nhật ký phòng khác lọt vào mặc định: {resp}"
    );
    let resp_all = authed_request(
        http_port,
        &token,
        "GET",
        "/api/activity-log?date=2026-12-27&room=all",
        b"",
    );
    assert!(resp_all.contains("Giơ tay phòng 2"), "{resp_all}");
    assert!(resp_all.contains(r#""room":"Phòng Tin 2""#), "{resp_all}");
    let resp = authed_request(
        http_port,
        &token,
        "GET",
        "/api/attendance?date=2026-02-30",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
    let resp = authed_request(
        http_port,
        &token,
        "GET",
        "/api/activity-log?date=..%2F..%2Fetc",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");

    // CSV exports: BOM, download header, corrected name, no secret.
    for (path, filename, needle) in [
        (
            "/api/attendance/export?date=2026-12-27",
            "DiemDanh_2026-12-27.csv",
            "Nguyễn Văn An",
        ),
        (
            "/api/activity-log/export?date=2026-12-27",
            "NhatKyHoatDong_2026-12-27.csv",
            "Giơ tay",
        ),
    ] {
        let req = format!(
                "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nX-QLPM-Token: {token}\r\nConnection: close\r\n\r\n"
            );
        let resp = http_request(http_port, req.as_bytes());
        let split = resp.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&resp[..split]).into_owned();
        assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
        assert!(head.contains("text/csv; charset=utf-8"), "{head}");
        assert!(
            head.contains(&format!(
                "Content-Disposition: attachment; filename=\"{filename}\""
            )),
            "{head}"
        );
        let body = &resp[split + 4..];
        assert_eq!(&body[..3], &[0xEF, 0xBB, 0xBF], "UTF-8 BOM for Excel");
        let text = String::from_utf8_lossy(body).into_owned();
        assert!(text.contains(needle), "{text}");
        assert!(
            !text.contains(TEST_SECRET),
            "room secret must never be exported"
        );
        // Default CSV = current room only, Phòng column always present.
        assert!(text.contains("Phòng"), "{text}");
        assert!(
            !text.contains("Phòng Tin 2"),
            "CSV mặc định lẫn phòng khác: {text}"
        );
    }
    // CSV with room=all exports exactly the all-rooms view.
    for (path, needle) in [
        (
            "/api/attendance/export?date=2026-12-27&room=all",
            "Trần Thị Bình",
        ),
        (
            "/api/activity-log/export?date=2026-12-27&room=all",
            "Giơ tay phòng 2",
        ),
    ] {
        let resp = authed_request(http_port, &token, "GET", path, b"");
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        assert!(
            resp.contains(needle),
            "thiếu {needle} trong CSV room=all: {resp}"
        );
        assert!(resp.contains("Phòng Tin 2"), "{resp}");
    }

    http_shutdown.store(true, Ordering::SeqCst);
    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}
#[test]
fn scan_send_folder_limits_traversal_and_symlink_skip() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("qlpm_scan_folder_{nanos}"));
    let root = dir.join("BaiTapTin7");
    fs::create_dir_all(root.join("HinhAnh")).unwrap();
    fs::create_dir_all(root.join("Trong")).unwrap();
    fs::write(root.join("De.txt"), b"de").unwrap();
    fs::write(root.join("HinhAnh").join("Hinh1.txt"), b"hinh").unwrap();

    // Chưa chọn / rỗng: lỗi tiếng Việt rõ ràng.
    assert!(scan_send_folder("")
        .unwrap_err()
        .contains("Chưa chọn thư mục"));
    let empty = dir.join("Rong");
    fs::create_dir_all(&empty).unwrap();
    assert!(scan_send_folder(&empty.to_string_lossy())
        .unwrap_err()
        .contains("đang trống"));

    #[cfg(unix)]
    {
        // Symlink trỏ ra ngoài bị bỏ qua, không gửi file ngoài thư mục.
        let outside = dir.join("ngoai.txt");
        fs::write(&outside, b"ngoai").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("lien-ket.txt")).unwrap();
        std::os::unix::fs::symlink(&dir, root.join("lien-ket-thu-muc")).unwrap();
    }
    let scan = scan_send_folder(&root.to_string_lossy()).unwrap();
    assert_eq!(scan.root_name, "BaiTapTin7");
    assert_eq!(scan.files.len(), 2);
    assert_eq!(scan.total_bytes, 6);
    assert_eq!(scan.files[0].dest_subdir, "BaiTap/BaiTapTin7");
    assert_eq!(scan.files[0].filename, "De.txt");
    assert_eq!(scan.files[1].dest_subdir, "BaiTap/BaiTapTin7/HinhAnh");
    assert_eq!(scan.skipped_empty_dirs, 1);
    #[cfg(unix)]
    assert_eq!(scan.skipped_symlinks, 2);

    // Trùng tên không phân biệt hoa/thường (Windows ghi đè) bị chặn.
    #[cfg(not(windows))]
    {
        fs::write(root.join("de.txt"), b"trung").unwrap();
        let err = scan_send_folder(&root.to_string_lossy()).unwrap_err();
        assert!(err.contains("trùng tên"), "{err}");
        fs::remove_file(root.join("de.txt")).unwrap();
    }

    // open param: mặc định folder, giá trị lạ bị từ chối.
    assert_eq!(parse_open_param(None).unwrap(), PUSH_OPEN_FOLDER);
    assert_eq!(parse_open_param(Some("open=none")).unwrap(), PUSH_OPEN_NONE);
    assert_eq!(parse_open_param(Some("open=file")).unwrap(), PUSH_OPEN_FILE);
    assert!(parse_open_param(Some("open=chay")).is_err());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn send_open_modes_folder_and_class_log_survive_restart() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("qlpm_http_send_open_{nanos}"));
    let send_dir = dir.join("DeThi");
    fs::create_dir_all(send_dir.join("ThuMucCon")).unwrap();
    fs::write(send_dir.join("De_Chan.txt"), b"de chan!").unwrap();
    fs::write(send_dir.join("De_Le.txt"), b"de le").unwrap();
    fs::write(send_dir.join("ThuMucCon").join("An.txt"), b"an").unwrap();
    let html_path = dir.join("index.html");
    fs::write(
        &html_path,
        "<html><head></head><body><script>const T=\"__QLPM_TOKEN__\";</script></body></html>",
    )
    .unwrap();
    let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
    let tcp_port = server.bound_tcp_port();
    let mut agent = TcpStream::connect(("127.0.0.1", tcp_port)).unwrap();
    agent
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let server_nonce = match TeacherPacket::read_from(&mut agent).unwrap() {
        TeacherPacket::Challenge { server_nonce } => server_nonce,
        other => panic!("Expected Challenge, got {other:?}"),
    };
    let agent_nonce = hex_encode(&random_bytes(16));
    AgentPacket::Hello {
        machine_id: "MAY01".into(),
        hostname: "LAB-01".into(),
        student_name: "HS MAY01".into(),
        mac_address: "AA:BB:CC:DD:EE:11".into(),
        agent_nonce: agent_nonce.clone(),
        proof: agent_proof(TEST_SECRET, &agent_nonce, &server_nonce, "MAY01"),
    }
    .write_to(&mut agent)
    .unwrap();
    agent.flush().unwrap();
    assert!(matches!(
        TeacherPacket::read_from(&mut agent).unwrap(),
        TeacherPacket::Welcome { accepted: true, .. }
    ));
    let mut session = SecureSession::new(TEST_SECRET, &agent_nonce, &server_nonce, false);
    let recv_teacher = |agent: &mut TcpStream, session: &mut SecureSession| loop {
        let frame = read_frame(agent).unwrap();
        let packet = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
        if !matches!(packet, TeacherPacket::SetBubble { .. }) {
            break packet;
        }
    };
    for _ in 0..500 {
        if server.connected_stations().len() == 1 {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let (http_port, http_shutdown) = start_http_bridge(
        "127.0.0.1:0",
        server.clone(),
        Some(html_path.clone()),
        None,
        None,
    )
    .unwrap();
    let index_resp = String::from_utf8_lossy(&http_request(
        http_port,
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    ))
    .into_owned();
    let token = index_resp
        .split("const T=\"")
        .nth(1)
        .and_then(|r| r.split('"').next())
        .unwrap()
        .to_string();
    let enc = |p: &PathBuf| {
        p.to_string_lossy()
            .replace('%', "%25")
            .replace('\\', "%5C")
            .replace(' ', "%20")
    };
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        &format!("/api/settings/paths?send_dir={}", enc(&send_dir)),
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");

    // send-file: open=file / none / mặc định folder / open lạ 400.
    for (path, want) in [
        (
            "/api/action/send-file?filename=De.txt&targets=MAY01&open=file",
            PUSH_OPEN_FILE,
        ),
        (
            "/api/action/send-file?filename=De.txt&targets=MAY01&open=none",
            PUSH_OPEN_NONE,
        ),
        (
            "/api/action/send-file?filename=De.txt&targets=MAY01",
            PUSH_OPEN_FOLDER,
        ),
    ] {
        let resp = authed_request(http_port, &token, "POST", path, b"de");
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{path}: {resp}");
        match recv_teacher(&mut agent, &mut session) {
            TeacherPacket::PushFile {
                open_mode,
                open_subdir,
                ..
            } => {
                assert_eq!(open_mode, want, "{path}");
                assert!(open_subdir.is_empty());
            }
            other => panic!("Expected PushFile, got {other:?}"),
        }
    }
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/send-file?filename=De.txt&targets=MAY01&open=chay",
        b"de",
    );
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");

    // send-from-folder open=none.
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/send-from-folder?filename=De_Le.txt&targets=MAY01&open=none",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    assert!(matches!(
        recv_teacher(&mut agent, &mut session),
        TeacherPacket::PushFile {
            open_mode: PUSH_OPEN_NONE,
            ..
        }
    ));

    // send-folder open=file: mở thư mục gốc một lần sau tệp cuối.
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/send-folder?targets=MAY01&open=file",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    for field in [
        r#""ok":true"#,
        r#""files":3"#,
        r#""bytes":15"#,
        r#""sent":1"#,
        "open=file",
    ] {
        assert!(resp.contains(field), "missing {field} in {resp}");
    }
    let mut folder_ids = Vec::new();
    let mut seen = Vec::new();
    for _ in 0..3 {
        match recv_teacher(&mut agent, &mut session) {
            TeacherPacket::PushFile {
                request_id,
                dest_subdir,
                filename,
                open_mode,
                open_subdir,
                ..
            } => {
                folder_ids.push(request_id);
                seen.push((dest_subdir, filename, open_mode, open_subdir));
            }
            other => panic!("Expected PushFile, got {other:?}"),
        }
    }
    assert_eq!(
        seen[0],
        (
            "BaiTap/DeThi".into(),
            "De_Chan.txt".into(),
            PUSH_OPEN_NONE,
            String::new()
        )
    );
    assert_eq!(seen[1].1, "De_Le.txt");
    assert_eq!(
        seen[2],
        (
            "BaiTap/DeThi/ThuMucCon".into(),
            "An.txt".into(),
            PUSH_OPEN_FOLDER,
            "BaiTap/DeThi".into()
        )
    );

    // Ack trung gian không vào nhật ký; ack cuối ghi rõ thư mục.
    let send_agent = |agent: &mut TcpStream, session: &mut SecureSession, pkt: &AgentPacket| {
        let sealed = session.seal(&pkt.encode());
        write_frame(agent, &sealed).unwrap();
        agent.flush().unwrap();
    };
    send_agent(&mut agent, &mut session, &AgentPacket::ActionAck {
            request_id: folder_ids[0], ok: true,
            summary: "Đã nhận tệp 'De_Chan.txt' (8 bytes) vào 'BaiTap/DeThi/De_Chan.txt'; chỉ lưu, không mở".into(),
        });
    send_agent(&mut agent, &mut session, &AgentPacket::ActionAck {
            request_id: folder_ids[2], ok: true,
            summary: "Đã nhận tệp 'An.txt' (2 bytes) vào 'BaiTap/DeThi/ThuMucCon/An.txt'; Đã mở thư mục 'BaiTap/DeThi'".into(),
        });

    // class-log POST + lọc nhiễu + GET gộp sự kiện server.
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/class-log",
        "{\"type\":\"info\",\"text\":\"Giáo viên bắt đầu tiết Tin học 7\" }".as_bytes(),
    );
    assert!(resp.contains(r#""stored":true"#), "{resp}");
    let resp = authed_request(
        http_port,
        &token,
        "POST",
        "/api/class-log",
        "{\"type\":\"info\",\"text\":\"Đã chụp và gửi ảnh màn hình JPEG\" }".as_bytes(),
    );
    assert!(resp.contains(r#""stored":false"#), "{resp}");
    let resp = authed_request(http_port, &token, "POST", "/api/class-log", b"not json");
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
    // Chờ ack cuối vào nhật ký.
    let mut class_log = String::new();
    for _ in 0..100 {
        class_log = authed_request(http_port, &token, "GET", "/api/class-log", b"");
        if class_log.contains("Gửi thư mục 'DeThi' (3 tệp)") {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(class_log.contains(r#""entries":["#), "{class_log}");
    assert!(
        class_log.contains("Giáo viên bắt đầu tiết Tin học 7"),
        "{class_log}"
    );
    assert!(
        class_log.contains("Gửi thư mục 'DeThi' (3 tệp)"),
        "{class_log}"
    );
    assert!(
        !class_log.contains("De_Chan.txt' (8 bytes)"),
        "ack trung gian phải bị lọc: {class_log}"
    );
    assert!(!class_log.contains("chụp và gửi ảnh"), "{class_log}");
    assert!(!class_log.contains(TEST_SECRET), "{class_log}");

    http_shutdown.store(true, Ordering::SeqCst);
    server.shutdown();
    drop(agent);

    // Khởi động lại server + HTTP cùng data_dir (reload/mở lại app):
    // nhật ký lớp hôm nay còn nguyên.
    let server2 = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
    let (http_port2, http_shutdown2) =
        start_http_bridge("127.0.0.1:0", server2.clone(), Some(html_path), None, None).unwrap();
    let index_resp = String::from_utf8_lossy(&http_request(
        http_port2,
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{http_port2}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    ))
    .into_owned();
    let token2 = index_resp
        .split("const T=\"")
        .nth(1)
        .and_then(|r| r.split('"').next())
        .unwrap()
        .to_string();
    let resp = authed_request(http_port2, &token2, "GET", "/api/class-log", b"");
    assert!(resp.contains("Giáo viên bắt đầu tiết Tin học 7"), "{resp}");
    assert!(resp.contains("Gửi thư mục 'DeThi' (3 tệp)"), "{resp}");
    http_shutdown2.store(true, Ordering::SeqCst);
    server2.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn single_station_endpoint_returns_json_404_and_401() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("qlpm_http_single_station_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    let html_path = dir.join("index.html");
    fs::write(
        &html_path,
        b"<html><head></head><body><script>const T=\"__QLPM_TOKEN__\";</script></body></html>",
    )
    .unwrap();

    let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
    let (http_port, http_shutdown) =
        start_http_bridge("127.0.0.1:0", server.clone(), Some(html_path), None, None).unwrap();
    let index_resp = String::from_utf8_lossy(&http_request(
        http_port,
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    ))
    .into_owned();
    let token = index_resp
        .split("const T=\"")
        .nth(1)
        .and_then(|r| r.split('"').next())
        .unwrap()
        .to_string();

    // Missing token -> 401
    let unauth = String::from_utf8_lossy(&http_request(
            http_port,
            format!("GET /api/station/MAY01 HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n").as_bytes(),
        ))
        .into_owned();
    assert!(unauth.starts_with("HTTP/1.1 401"), "{unauth}");

    // Unknown station -> 404
    let missing = authed_request(http_port, &token, "GET", "/api/station/MAY99", b"");
    assert!(missing.starts_with("HTTP/1.1 404"), "{missing}");
    assert!(missing.contains("station_not_found"), "{missing}");

    // Connected station -> 200 with full JSON object (not array)
    let mut agent = TcpStream::connect(("127.0.0.1", server.bound_tcp_port())).unwrap();
    agent
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let server_nonce = match TeacherPacket::read_from(&mut agent).unwrap() {
        TeacherPacket::Challenge { server_nonce } => server_nonce,
        other => panic!("Expected Challenge, got {other:?}"),
    };
    let agent_nonce = hex_encode(&random_bytes(16));
    AgentPacket::Hello {
        machine_id: "MAY01".into(),
        hostname: "LAB-01".into(),
        student_name: "HS MAY01".into(),
        mac_address: "AA:BB:CC:DD:EE:11".into(),
        agent_nonce: agent_nonce.clone(),
        proof: agent_proof(TEST_SECRET, &agent_nonce, &server_nonce, "MAY01"),
    }
    .write_to(&mut agent)
    .unwrap();
    agent.flush().unwrap();
    assert!(matches!(
        TeacherPacket::read_from(&mut agent).unwrap(),
        TeacherPacket::Welcome { accepted: true, .. }
    ));
    let mut ready = false;
    for _ in 0..500 {
        if server.connected_stations().len() == 1 {
            ready = true;
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(ready, "MAY01 did not become ready");

    let ok = authed_request(http_port, &token, "GET", "/api/station/MAY01", b"");
    assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
    let body = ok.split("\r\n\r\n").nth(1).unwrap_or("");
    assert!(
        body.starts_with('{') && body.contains("\"machine_id\":\"MAY01\""),
        "{body}"
    );

    // Explicit offline target returns 500 disconnected error, not Ok(0)
    let offline = authed_request(
        http_port,
        &token,
        "POST",
        "/api/action/lock?targets=MAY99",
        b"",
    );
    assert!(offline.starts_with("HTTP/1.1 500"), "{offline}");
    assert!(offline.contains("MAY99"), "{offline}");

    http_shutdown.store(true, Ordering::SeqCst);
    server.shutdown();
    drop(agent);
    let _ = fs::remove_dir_all(&dir);
}

fn json_str_field<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("\"{key}\":\"");
    let start = json.find(&pat)? + pat.len();
    let end = json[start..].find('"')? + start;
    Some(&json[start..end])
}

fn json_u64_field(json: &str, key: &str) -> Option<u64> {
    let pat = format!("\"{key}\":");
    let start = json.find(&pat)? + pat.len();
    let digits: String = json[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

#[test]
fn mobile_lan_default_off_qr_pin_lockout_token_isolation_and_disable() {
    let dir = std::env::temp_dir().join(format!(
        "qlpm_mobile_lan_test_{}_{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let ui_path = dir.join("index.html");
    fs::write(
        &ui_path,
        r#"<script>const T="__QLPM_TOKEN__";const M="__QLPM_CLIENT_MODE__";</script>"#,
    )
    .unwrap();

    let server =
        TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.to_string(), dir.clone()).unwrap();
    let (desktop_port, http_shutdown) = start_http_bridge_with_mobile_port(
        "127.0.0.1:0",
        server.clone(),
        Some(ui_path),
        None,
        None,
        0,
    )
    .unwrap();

    let desktop_html_resp = String::from_utf8_lossy(&http_request(
        desktop_port,
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{desktop_port}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    ))
    .into_owned();
    let desktop_token = json_str_field(&desktop_html_resp, "const T=")
        .or_else(|| {
            let marker = r#"const T=""#;
            let s = desktop_html_resp.find(marker)? + marker.len();
            let e = desktop_html_resp[s..].find('"')? + s;
            Some(&desktop_html_resp[s..e])
        })
        .expect("desktop token")
        .to_string();
    assert!(!desktop_token.is_empty());
    assert!(desktop_html_resp.contains(r#"const M="desktop";"#));

    // 1. Default OFF
    let st_off = authed_request(
        desktop_port,
        &desktop_token,
        "GET",
        "/api/mobile/status",
        b"",
    );
    assert!(st_off.starts_with("HTTP/1.1 200 OK"), "{st_off}");
    assert!(st_off.contains(r#""enabled":false"#), "{st_off}");

    // 2. Enable on ephemeral port 0
    let enabled = authed_request(
        desktop_port,
        &desktop_token,
        "POST",
        "/api/mobile/enable",
        br#"{"ttl_minutes":120}"#,
    );
    assert!(enabled.starts_with("HTTP/1.1 200 OK"), "{enabled}");
    let en_body = enabled.split("\r\n\r\n").nth(1).unwrap_or("");
    assert!(en_body.contains(r#""enabled":true"#), "{en_body}");
    let mobile_port = json_u64_field(en_body, "port").expect("mobile port") as u16;
    let pin = json_str_field(en_body, "pin")
        .expect("mobile pin")
        .to_string();
    assert_eq!(pin.len(), 6);
    assert!(en_body.contains("<svg"), "{en_body}");
    assert!(en_body.contains(&format!(":{mobile_port}/")), "{en_body}");

    // 3. Mobile GET / never leaks desktop token or placeholder
    let mobile_html = String::from_utf8_lossy(&http_request(
        mobile_port,
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{mobile_port}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    ))
    .into_owned();
    assert!(mobile_html.starts_with("HTTP/1.1 200 OK"), "{mobile_html}");
    assert!(
        mobile_html.contains(r#"const M="mobile";"#),
        "{mobile_html}"
    );
    assert!(mobile_html.contains(r#"const T="";"#), "{mobile_html}");
    assert!(!mobile_html.contains(&desktop_token));
    assert!(!mobile_html.contains("__QLPM_TOKEN__"));

    // 4. DNS rebinding host rejected
    let bad_host = String::from_utf8_lossy(&http_request(
        mobile_port,
        format!("GET / HTTP/1.1\r\nHost: evil.example:{mobile_port}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    ))
    .into_owned();
    assert!(bad_host.starts_with("HTTP/1.1 403"), "{bad_host}");

    // 5. Desktop token rejected on Mobile LAN
    let cross_tok = authed_request(mobile_port, &desktop_token, "GET", "/api/stations", b"");
    assert!(cross_tok.starts_with("HTTP/1.1 401"), "{cross_tok}");

    // 6. 5 wrong PINs -> 429 lockout; correct PIN rejected while locked
    let wrong = if pin == "000000" { "111111" } else { "000000" };
    let wrong_body = format!(r#"{{"pin":"{wrong}"}}"#);
    for attempt in 1..=4 {
        let resp = String::from_utf8_lossy(&http_request(
                mobile_port,
                format!(
                    "POST /api/mobile/login HTTP/1.1\r\nHost: 127.0.0.1:{mobile_port}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    wrong_body.len(),
                    wrong_body
                )
                .as_bytes(),
            ))
            .into_owned();
        assert!(
            resp.starts_with("HTTP/1.1 401"),
            "attempt {attempt}: {resp}"
        );
        let expected_left = 5 - attempt;
        assert!(
            resp.contains(&format!(r#""attempts_left":{expected_left}"#)),
            "attempt {attempt}: {resp}"
        );
    }
    let lock_resp = String::from_utf8_lossy(&http_request(
            mobile_port,
            format!(
                "POST /api/mobile/login HTTP/1.1\r\nHost: 127.0.0.1:{mobile_port}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                wrong_body.len(),
                wrong_body
            )
            .as_bytes(),
        ))
        .into_owned();
    assert!(lock_resp.starts_with("HTTP/1.1 429"), "{lock_resp}");
    assert!(lock_resp.contains(r#""locked":true"#), "{lock_resp}");

    let right_body = format!(r#"{{"pin":"{pin}"}}"#);
    let locked_right = String::from_utf8_lossy(&http_request(
            mobile_port,
            format!(
                "POST /api/mobile/login HTTP/1.1\r\nHost: 127.0.0.1:{mobile_port}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                right_body.len(),
                right_body
            )
            .as_bytes(),
        ))
        .into_owned();
    assert!(locked_right.starts_with("HTTP/1.1 429"), "{locked_right}");

    // 7. Rotate PIN from desktop clears lockout and yields new PIN
    let rotated = authed_request(
        desktop_port,
        &desktop_token,
        "POST",
        "/api/mobile/rotate-pin",
        b"",
    );
    assert!(rotated.starts_with("HTTP/1.1 200 OK"), "{rotated}");
    let rot_body = rotated.split("\r\n\r\n").nth(1).unwrap_or("");
    let new_pin = json_str_field(rot_body, "pin")
        .expect("new pin")
        .to_string();
    let login_body = format!(r#"{{"pin":"{new_pin}"}}"#);
    let login_ok = String::from_utf8_lossy(&http_request(
            mobile_port,
            format!(
                "POST /api/mobile/login HTTP/1.1\r\nHost: 127.0.0.1:{mobile_port}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                login_body.len(),
                login_body
            )
            .as_bytes(),
        ))
        .into_owned();
    assert!(login_ok.starts_with("HTTP/1.1 200 OK"), "{login_ok}");
    let mobile_token = json_str_field(&login_ok, "token")
        .expect("mobile token")
        .to_string();

    // 8. Allowed vs desktop-only routes on Mobile LAN
    let stations_ok = authed_request(mobile_port, &mobile_token, "GET", "/api/stations", b"");
    assert!(stations_ok.starts_with("HTTP/1.1 200 OK"), "{stations_ok}");
    // room_hooks is None in this unit test, so /api/rooms answers 409 (not 401/403).
    let rooms_ok = authed_request(mobile_port, &mobile_token, "GET", "/api/rooms", b"");
    assert!(
        rooms_ok.starts_with("HTTP/1.1 200 OK") || rooms_ok.starts_with("HTTP/1.1 409"),
        "{rooms_ok}"
    );

    for (method, path) in [
        ("POST", "/api/mobile/disable"),
        ("POST", "/api/action/firewall-repair"),
        ("POST", "/api/action/pick-folder?kind=send"),
        ("POST", "/api/rooms"),
        ("POST", "/api/rooms/r1/edit"),
        ("POST", "/api/rooms/r1/delete"),
        ("GET", "/api/settings/teacher-password"),
        ("POST", "/api/settings/teacher-password"),
        ("POST", "/api/settings/pairing-code"),
        ("POST", "/api/settings/pairing-code/cancel"),
    ] {
        let blocked = authed_request(mobile_port, &mobile_token, method, path, b"{}");
        assert!(
            blocked.starts_with("HTTP/1.1 403"),
            "{method} {path} should be 403: {blocked}"
        );
    }

    // 9. Logout revokes mobile token; desktop disable shuts listener down
    let logout = authed_request(
        mobile_port,
        &mobile_token,
        "POST",
        "/api/mobile/logout",
        b"",
    );
    assert!(logout.starts_with("HTTP/1.1 200 OK"), "{logout}");
    let after_logout = authed_request(mobile_port, &mobile_token, "GET", "/api/stations", b"");
    assert!(after_logout.starts_with("HTTP/1.1 401"), "{after_logout}");

    let disabled = authed_request(
        desktop_port,
        &desktop_token,
        "POST",
        "/api/mobile/disable",
        b"",
    );
    assert!(disabled.starts_with("HTTP/1.1 200 OK"), "{disabled}");
    assert!(disabled.contains(r#""enabled":false"#), "{disabled}");

    http_shutdown.store(true, Ordering::SeqCst);
    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn broadcast_and_monitors_http_endpoints() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("qlpm_http_bc_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    let html_path = dir.join("index.html");
    fs::write(
            &html_path,
            "<!doctype html><html><head><title>QLPM</title></head><body><script>const T=\"__QLPM_TOKEN__\";const M=\"__QLPM_CLIENT_MODE__\";</script></body></html>",
        )
        .unwrap();

    let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
    let (port, shutdown) =
        start_http_bridge("127.0.0.1:0", server.clone(), Some(html_path), None, None).unwrap();

    let html = String::from_utf8_lossy(&http_request(
        port,
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").as_bytes(),
    ))
    .into_owned();
    let marker = "const T=\"";
    let start = html.find(marker).unwrap() + marker.len();
    let end = html[start..].find('"').unwrap() + start;
    let token = html[start..end].to_string();

    let monitors = authed_request(port, &token, "GET", "/api/monitors", b"");
    assert!(monitors.starts_with("HTTP/1.1 200 OK"), "{monitors}");
    assert!(
        monitors.contains(r#""monitors":["{}"#) || monitors.contains(r#""index":0"#),
        "{monitors}"
    );

    let info_before = authed_request(port, &token, "GET", "/api/info", b"");
    assert!(
        info_before.contains(r#""broadcast_active":false"#),
        "{info_before}"
    );

    let bad_student = authed_request(
        port,
        &token,
        "POST",
        "/api/broadcast/start",
        br#"{"kind":"student","mode":"locked"}"#,
    );
    assert!(bad_student.starts_with("HTTP/1.1 400"), "{bad_student}");

    let started = authed_request(
        port,
        &token,
        "POST",
        "/api/broadcast/start",
        br#"{"kind":"teacher","monitor":"0","mode":"window","fps":"10","targets":"all"}"#,
    );
    assert!(started.starts_with("HTTP/1.1 200 OK"), "{started}");
    assert!(started.contains(r#""active":true"#), "{started}");
    assert!(started.contains(r#""mode":2"#), "{started}");
    assert!(started.contains(r#""profile":"slide""#), "{started}");
    // Không gửi trường audio -> mặc định tắt tiếng.
    assert!(started.contains(r#""audio_enabled":false"#), "{started}");
    assert!(started.contains(r#""audio_active":false"#), "{started}");
    assert!(started.contains(r#""audio_packets_sent":0"#), "{started}");
    assert!(
        started.contains(r#""audio_packets_dropped":0"#),
        "{started}"
    );

    let info_active = authed_request(port, &token, "GET", "/api/info", b"");
    assert!(
        info_active.contains(r#""broadcast_active":true"#),
        "{info_active}"
    );

    let status = authed_request(port, &token, "GET", "/api/broadcast/status", b"");
    assert!(status.starts_with("HTTP/1.1 200 OK"), "{status}");
    assert!(status.contains(r#""active":true"#), "{status}");

    let bad_profile = authed_request(
        port,
        &token,
        "POST",
        "/api/broadcast/start",
        br#"{"kind":"teacher","profile":"4k"}"#,
    );
    assert!(bad_profile.starts_with("HTTP/1.1 400"), "{bad_profile}");
    let video = authed_request(port, &token, "POST", "/api/broadcast/start", br#"{"kind":"teacher","monitor":"0","mode":"window","profile":"video","fps":"10","targets":"all"}"#);
    assert!(video.starts_with("HTTP/1.1 200 OK"), "{video}");
    assert!(video.contains(r#""profile":"video""#), "{video}");
    assert!(video.contains(r#""fps":15"#), "{video}");
    assert!(video.contains(r#""machines":["#), "{video}");

    // audio=true (bool JSON) với nguồn giáo viên: phiên nhận yêu cầu
    // tiếng; trên máy không phải Windows/không có thiết bị, hình vẫn
    // chiếu và audio_error báo rõ thay vì làm hỏng phiên.
    let with_audio = authed_request(port, &token, "POST", "/api/broadcast/start", br#"{"kind":"teacher","monitor":"0","mode":"window","profile":"video","fps":"18","targets":"all","audio":true}"#);
    assert!(with_audio.starts_with("HTTP/1.1 200 OK"), "{with_audio}");
    assert!(with_audio.contains(r#""active":true"#), "{with_audio}");
    assert!(
        with_audio.contains(r#""audio_enabled":true"#),
        "{with_audio}"
    );
    #[cfg(not(windows))]
    {
        let mut status_audio = String::new();
        for _ in 0..50 {
            status_audio = authed_request(port, &token, "GET", "/api/broadcast/status", b"");
            if status_audio.contains("Windows") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(
            status_audio.contains(r#""audio_enabled":true"#),
            "{status_audio}"
        );
        assert!(
            status_audio.contains(r#""audio_active":false"#),
            "{status_audio}"
        );
        assert!(status_audio.contains("Windows"), "{status_audio}");
    }
    let bad_audio = authed_request(
        port,
        &token,
        "POST",
        "/api/broadcast/start",
        br#"{"kind":"teacher","audio":"maybe"}"#,
    );
    assert!(bad_audio.starts_with("HTTP/1.1 400"), "{bad_audio}");

    let stopped = authed_request(port, &token, "POST", "/api/broadcast/stop", b"");
    assert!(stopped.starts_with("HTTP/1.1 200 OK"), "{stopped}");
    assert!(stopped.contains(r#""active":false"#), "{stopped}");

    shutdown.store(true, Ordering::SeqCst);
    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn room_schedule_api_create_conflict_delete_occurrence_and_series() {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("qlpm_http_schedule_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    let html_path = dir.join("index.html");
    fs::write(
        &html_path,
        "<html><head></head><body><script>const T=\"__QLPM_TOKEN__\";</script></body></html>",
    )
    .unwrap();
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin học 1".into(),
        dir.clone(),
    )
    .unwrap();
    let (http_port, http_shutdown) =
        start_http_bridge("127.0.0.1:0", server.clone(), Some(html_path), None, None).unwrap();
    let index = String::from_utf8_lossy(&http_request(
        http_port,
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    ))
    .into_owned();
    let token = index
        .split("const T=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_string();

    // Thứ 3 tiết 3 sáng, lặp học kỳ 07/09/2026-19/12/2026.
    let body = r#"{"weekday":3,"session":"morning","period":3,"class_name":"7A9","subject":"Tin học","teacher":"Trần Hữu Châu","semester_start":"2026-09-07","semester_end":"2026-12-19"}"#;
    let created = authed_request(
        http_port,
        &token,
        "POST",
        "/api/room-schedule",
        body.as_bytes(),
    );
    assert!(created.starts_with("HTTP/1.1 200 OK"), "{created}");
    assert!(created.contains("7A9"), "{created}");
    let entry_id = created
        .split("\"entry\":{\"id\":\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_string();
    assert!(!entry_id.is_empty());

    // Trùng cùng phòng/thứ/buổi/tiết -> 409 kèm lớp đang giữ chỗ.
    let conflict = authed_request(
        http_port,
        &token,
        "POST",
        "/api/room-schedule",
        body.as_bytes(),
    );
    assert!(conflict.starts_with("HTTP/1.1 409"), "{conflict}");
    assert!(conflict.contains("Trùng lịch"), "{conflict}");

    // Xem tuần đầu: có buổi 2026-09-08.
    let week = authed_request(
        http_port,
        &token,
        "GET",
        "/api/room-schedule?week_start=2026-09-07",
        b"",
    );
    assert!(week.contains("\"date\":\"2026-09-08\""), "{week}");
    assert!(week.contains("\"week_start\":\"2026-09-07\""), "{week}");

    // Xóa một buổi: tuần đó trống, tuần sau còn.
    let del_occ = authed_request(
        http_port,
        &token,
        "POST",
        &format!("/api/room-schedule/{entry_id}/delete-occurrence"),
        br#"{"date":"2026-09-08","confirm":true}"#,
    );
    assert!(del_occ.starts_with("HTTP/1.1 200 OK"), "{del_occ}");
    let week_after = authed_request(
        http_port,
        &token,
        "GET",
        "/api/room-schedule?week_start=2026-09-07",
        b"",
    );
    assert!(
        !week_after.contains("\"date\":\"2026-09-08\""),
        "{week_after}"
    );
    let next_week = authed_request(
        http_port,
        &token,
        "GET",
        "/api/room-schedule?week_start=2026-09-14",
        b"",
    );
    assert!(next_week.contains("\"date\":\"2026-09-15\""), "{next_week}");

    // Lọc phòng khác tên -> lỗi rõ; xóa cả chuỗi cần confirm.
    let bad_room = authed_request(
        http_port,
        &token,
        "GET",
        "/api/room-schedule?room_name=Ph%C3%B2ng%20kh%C3%A1c",
        b"",
    );
    assert!(
        bad_room.starts_with("HTTP/1.1 400") || bad_room.contains("Phòng Tin học 1"),
        "{bad_room}"
    );
    let unconfirmed = authed_request(
        http_port,
        &token,
        "POST",
        &format!("/api/room-schedule/{entry_id}/delete"),
        b"{}",
    );
    assert!(unconfirmed.starts_with("HTTP/1.1 400"), "{unconfirmed}");
    let deleted = authed_request(
        http_port,
        &token,
        "POST",
        &format!("/api/room-schedule/{entry_id}/delete"),
        br#"{"confirm":true}"#,
    );
    assert!(deleted.starts_with("HTTP/1.1 200 OK"), "{deleted}");
    let empty = authed_request(http_port, &token, "GET", "/api/room-schedule", b"");
    assert!(empty.contains("\"entries\":[]"), "{empty}");

    // Sửa lịch là desktop-only (điện thoại chỉ xem).
    assert!(is_desktop_only_route("POST", "/api/room-schedule"));
    assert!(is_desktop_only_route(
        "POST",
        "/api/room-schedule/abc/delete"
    ));
    assert!(!is_desktop_only_route("GET", "/api/room-schedule"));

    http_shutdown.store(true, Ordering::SeqCst);
    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rooms_api_switch_edit_delete_blocked_during_unfinished_exam() {
    const KEY2: &str = "derived-key-phong-2-0123456789abcdef";
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("qlpm_http_rooms_exam_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    let mut store = RoomStore::load_or_migrate(
        dir.join(crate::rooms::ROOMS_FILE_NAME),
        Some(dir.join("teacher_config.conf")),
        Some(("Phòng Tin học 1".into(), TEST_SECRET.into())),
    )
    .unwrap();
    let room2 = store
        .create_with_key("Phòng Tin học 2".into(), KEY2.into())
        .unwrap();
    let room1_id = store.active_id().to_string();
    let server = TeacherServer::start_with_room_name(
        "127.0.0.1",
        0,
        0,
        TEST_SECRET.into(),
        "Phòng Tin học 1".into(),
        dir.clone(),
    )
    .unwrap();
    // Ca kiểm tra chưa kết thúc ở phòng 1.
    let manager = server.exam_manager();
    let exam_id = manager
        .save_exam(
            "Đề chặn chuyển phòng",
            "Tin học",
            "7",
            "[MCQ|diem=1] Câu 1: Thủ đô?\nA. Huế  *B. Hà Nội\n",
            Vec::new(),
        )
        .unwrap();
    manager
        .create_session_with_practical_in_room(
            "Phòng Tin học 1",
            &exam_id,
            "7A9",
            15,
            true,
            true,
            vec![("HS01".into(), "Nguyễn Văn A".into(), "MAY01".into())],
            qlpm_common::practical::PracticalConfig::default(),
            Vec::new(),
        )
        .unwrap();
    let switched = Arc::new(Mutex::new(Vec::<String>::new()));
    let switched_cb = Arc::clone(&switched);
    let hooks = Some(RoomHooks {
        store: Arc::new(Mutex::new(store)),
        on_room_switched: Arc::new(move |name: &str| {
            switched_cb.lock().unwrap().push(name.to_string())
        }),
    });
    let call_rooms = |action: RoomsAction<'_>| -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let mut client = TcpStream::connect(addr).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let (mut stream, _) = listener.accept().unwrap();
        respond_rooms(&mut stream, &server, &hooks, action);
        drop(stream);
        let mut resp = String::new();
        client.read_to_string(&mut resp).unwrap();
        resp
    };

    // Chọn phòng 2 giữa ca: 400, hồ sơ + máy chủ vẫn ở phòng 1.
    let resp = call_rooms(RoomsAction::Select(&room2.id));
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
    assert!(resp.contains("ca kiểm tra chưa kết thúc"), "{resp}");
    assert_eq!(server.room_name(), "Phòng Tin học 1");
    assert!(switched.lock().unwrap().is_empty());
    {
        let store = hooks.as_ref().unwrap().store.lock().unwrap();
        assert_eq!(
            store.active_id(),
            room1_id,
            "hồ sơ phòng không được đổi khi bị chặn"
        );
    }
    // Đổi tên phòng đang dùng giữa ca cũng bị chặn trước khi sửa hồ sơ.
    let resp = call_rooms(RoomsAction::Edit(
        &room1_id,
        r#"{"name":"Phòng Tin học 1B","code":"P1B1"}"#.as_bytes(),
    ));
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
    assert!(resp.contains("ca kiểm tra chưa kết thúc"), "{resp}");
    // Xóa phòng đang dùng giữa ca cũng bị chặn, hồ sơ còn nguyên.
    let resp = call_rooms(RoomsAction::Delete(&room1_id, br#"{"confirm":true}"#));
    assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
    assert!(resp.contains("ca kiểm tra chưa kết thúc"), "{resp}");
    {
        let store = hooks.as_ref().unwrap().store.lock().unwrap();
        assert_eq!(store.summaries().len(), 2);
        assert_eq!(store.active().unwrap().name, "Phòng Tin học 1");
    }

    // Kết thúc ca xong chọn phòng 2 qua HTTP chạy bình thường.
    manager.finish(true).unwrap();
    let resp = call_rooms(RoomsAction::Select(&room2.id));
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    assert_eq!(server.room_name(), "Phòng Tin học 2");
    assert_eq!(switched.lock().unwrap().as_slice(), ["Phòng Tin học 2"]);

    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn exam_guard_http_desktop_mobile_and_update_blocker() {
    // Cùng một guard phía máy chủ cho máy giáo viên và điện thoại
    // LAN: đích chỉ định có máy thuộc ca trả 409 kèm exam_blocker
    // (đủ dữ liệu mở đúng ca), cả lớp trả 200 kèm máy bỏ qua.
    // Trạng thái/bắt đầu cập nhật cũng nêu lớp/trạng thái/số chưa thu.
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("qlpm_http_exam_guard_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    let ui_path = dir.join("index.html");
    fs::write(
        &ui_path,
        r#"<script>const T="__QLPM_TOKEN__";const M="__QLPM_CLIENT_MODE__";</script>"#,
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
    fn connect_agent(port: u16, machine_id: &str) -> TcpStream {
        let mut agent = TcpStream::connect(("127.0.0.1", port)).unwrap();
        agent
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let server_nonce = match TeacherPacket::read_from(&mut agent).unwrap() {
            TeacherPacket::Challenge { server_nonce } => server_nonce,
            other => panic!("Expected Challenge, got {other:?}"),
        };
        let agent_nonce = hex_encode(&random_bytes(16));
        AgentPacket::Hello {
            machine_id: machine_id.into(),
            hostname: format!("PC-{machine_id}"),
            student_name: "Học sinh".into(),
            mac_address: "AA:BB:CC:DD:EE:01".into(),
            agent_nonce: agent_nonce.clone(),
            proof: agent_proof(TEST_SECRET, &agent_nonce, &server_nonce, machine_id),
        }
        .write_to(&mut agent)
        .unwrap();
        agent.flush().unwrap();
        match TeacherPacket::read_from(&mut agent).unwrap() {
            TeacherPacket::Welcome { accepted, .. } => assert!(accepted),
            other => panic!("Expected Welcome, got {other:?}"),
        }
        agent
    }
    let _agent_exam = connect_agent(server.bound_tcp_port(), "MAY01");
    let _agent_free = connect_agent(server.bound_tcp_port(), "MAY02");
    for _ in 0..100 {
        if server.connected_stations().len() == 2 {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(server.connected_stations().len(), 2);
    let manager = server.exam_manager();
    let exam_id = manager
        .save_exam(
            "Đề guard HTTP",
            "Tin học",
            "7",
            "[MCQ|diem=1] Câu 1: Thủ đô?\nA. Huế  *B. Hà Nội\n",
            Vec::new(),
        )
        .unwrap();
    let session_id = manager
        .create_session_with_practical_in_room(
            "Phòng Tin 1",
            &exam_id,
            "7A9",
            15,
            true,
            true,
            vec![("HS01".into(), "Học sinh 1".into(), "MAY01".into())],
            qlpm_common::practical::PracticalConfig::default(),
            Vec::new(),
        )
        .unwrap();
    let (desktop_port, http_shutdown) = start_http_bridge_with_mobile_port(
        "127.0.0.1:0",
        server.clone(),
        Some(ui_path),
        None,
        None,
        0,
    )
    .unwrap();
    let desktop_html = String::from_utf8_lossy(&http_request(
        desktop_port,
        format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{desktop_port}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    ))
    .into_owned();
    let marker = r#"const T=""#;
    let token_start = desktop_html.find(marker).unwrap() + marker.len();
    let token_end = desktop_html[token_start..].find('"').unwrap() + token_start;
    let desktop_token = desktop_html[token_start..token_end].to_string();

    // Đích chỉ định: 409 + blocker mở đúng ca.
    let resp = authed_request(
        desktop_port,
        &desktop_token,
        "POST",
        "/api/action/clear-desktop?targets=MAY01",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 409"), "{resp}");
    assert!(
        resp.contains(&format!(r#""session_id":"{session_id}""#)),
        "{resp}"
    );
    assert!(resp.contains(r#""class_name":"7A9""#), "{resp}");
    assert!(resp.contains(r#""state":"running""#), "{resp}");
    assert!(resp.contains(r#""uncollected_count":1"#), "{resp}");
    assert!(
        resp.contains(r#""open_action":"open_active_session""#),
        "{resp}"
    );
    assert!(
        resp.contains(r#""skipped_machine_ids":["MAY01"]"#),
        "{resp}"
    );
    // Tắt máy + mở Internet giữa ca cũng 409.
    for path in [
        "/api/action/power?mode=shutdown&targets=MAY01",
        "/api/action/internet-lock?enabled=false&targets=MAY01",
        "/api/action/close-all?targets=MAY01",
        "/api/action/collect?targets=MAY01",
    ] {
        let resp = authed_request(desktop_port, &desktop_token, "POST", path, b"");
        assert!(resp.starts_with("HTTP/1.1 409"), "{path}: {resp}");
        assert!(resp.contains("exam_blocker"), "{path}: {resp}");
    }
    // Cả lớp: máy ngoài ca nhận, máy thuộc ca bị bỏ qua + báo rõ.
    let resp = authed_request(
        desktop_port,
        &desktop_token,
        "POST",
        "/api/action/clear-desktop?targets=all",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    assert!(resp.contains(r#""sent":1"#), "{resp}");
    assert!(resp.contains(r#""skipped_exam":1"#), "{resp}");
    assert!(
        resp.contains(r#""skipped_machine_ids":["MAY01"]"#),
        "{resp}"
    );
    assert!(resp.contains("bỏ qua 1 máy"), "{resp}");

    // Cập nhật: trạng thái và bắt đầu đều nêu ca chặn.
    let resp = authed_request(
        desktop_port,
        &desktop_token,
        "GET",
        "/api/update/status",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    assert!(resp.contains(r#""exam_blocked":true"#), "{resp}");
    assert!(
        resp.contains(&format!(r#""session_id":"{session_id}""#)),
        "{resp}"
    );
    let resp = authed_request(
        desktop_port,
        &desktop_token,
        "POST",
        "/api/update/start?targets=all",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 409"), "{resp}");
    assert!(resp.contains("lớp 7A9"), "{resp}");
    assert!(resp.contains("còn 1 học sinh chưa thu đủ bài"), "{resp}");
    assert!(
        resp.contains(r#""open_action":"open_active_session""#),
        "{resp}"
    );

    // Điện thoại LAN: cùng guard, cùng định dạng báo cáo.
    let enabled = authed_request(
        desktop_port,
        &desktop_token,
        "POST",
        "/api/mobile/enable",
        br#"{"ttl_minutes":120}"#,
    );
    assert!(enabled.starts_with("HTTP/1.1 200 OK"), "{enabled}");
    let en_body = enabled.split("\r\n\r\n").nth(1).unwrap_or("");
    let mobile_port = json_u64_field(en_body, "port").expect("mobile port") as u16;
    let pin = json_str_field(en_body, "pin")
        .expect("mobile pin")
        .to_string();
    let login_body = format!(r#"{{"pin":"{pin}"}}"#);
    let login_ok = String::from_utf8_lossy(&http_request(
        mobile_port,
        format!(
            "POST /api/mobile/login HTTP/1.1\r\nHost: 127.0.0.1:{mobile_port}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            login_body.len(),
            login_body
        )
        .as_bytes(),
    ))
    .into_owned();
    assert!(login_ok.starts_with("HTTP/1.1 200 OK"), "{login_ok}");
    let mobile_token = json_str_field(&login_ok, "token")
        .expect("mobile token")
        .to_string();
    let resp = authed_request(
        mobile_port,
        &mobile_token,
        "POST",
        "/api/action/power?mode=restart&targets=MAY01",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 409"), "{resp}");
    assert!(
        resp.contains(&format!(r#""session_id":"{session_id}""#)),
        "{resp}"
    );
    let resp = authed_request(
        mobile_port,
        &mobile_token,
        "POST",
        "/api/action/clear-desktop?targets=all",
        b"",
    );
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
    assert!(
        resp.contains(r#""skipped_machine_ids":["MAY01"]"#),
        "{resp}"
    );

    http_shutdown.store(true, Ordering::SeqCst);
    server.shutdown();
    let _ = fs::remove_dir_all(&dir);
}
