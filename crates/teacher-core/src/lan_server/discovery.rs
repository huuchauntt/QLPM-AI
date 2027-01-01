use super::*;

pub(super) fn run_udp_beacon(shared: Arc<ServerShared>, udp_port: u16) {
    let socket = match UdpSocket::bind("0.0.0.0:0") {
        Ok(s) => s,
        Err(_) => return,
    };
    let _ = socket.set_broadcast(true);
    // Send on every subnet broadcast, not only 255.255.255.255, which
    // Windows may route through a virtual/VPN adapter (real-test
    // failure mode 26/12/2026).
    let targets = broadcast_targets();

    while !shared.shutdown.load(Ordering::SeqCst) {
        // Fresh timestamp + nonce each second; the beacon is HMAC-signed and
        // never contains the room secret itself. Read the active room each
        // round so a room switch is announced within a second.
        let room = active_room_snapshot(&shared);
        let beacon = TeacherBeacon {
            tcp_port: shared.bound_tcp_port,
            teacher_label: room.name.clone(),
            timestamp: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            nonce_hex: hex_encode(&random_bytes(16)),
        };
        let payload = beacon.encode_with_secret(&room.derived_key);
        let announce = encode_room_announcement_with_teacher(
            &room.name,
            shared.bound_tcp_port,
            &teacher_machine_label(),
        );
        for target in &targets {
            let _ = socket.send_to(payload.as_bytes(), (*target, udp_port));
            let _ = socket.send_to(announce.as_bytes(), (*target, udp_port));
        }
        for _ in 0..10 {
            if shared.shutdown.load(Ordering::SeqCst) {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Plain room announcement for the student installer scan: always the
/// *active* room, so after a switch students only see the new lab.
pub(super) fn announcement_payload(shared: &ServerShared) -> String {
    encode_room_announcement_with_teacher(
        &active_room_snapshot(shared).name,
        shared.bound_tcp_port,
        &teacher_machine_label(),
    )
}

/// Tên máy giáo viên để phân biệt hai phòng trùng tên khi quét.
fn teacher_machine_label() -> String {
    std::env::var("COMPUTERNAME")
        .unwrap_or_default()
        .chars()
        .filter(|c| *c != '|' && !c.is_control())
        .take(40)
        .collect()
}

pub(super) fn signed_beacon_payload(shared: &ServerShared) -> String {
    let room = active_room_snapshot(shared);
    TeacherBeacon {
        tcp_port: shared.bound_tcp_port,
        teacher_label: room.name,
        timestamp: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        nonce_hex: hex_encode(&random_bytes(16)),
    }
    .encode_with_secret(&room.derived_key)
}

/// Answer active discovery probes with a signed beacon, unicast to the
/// student. The reply matches the student's outbound UDP flow, so it
/// passes the student firewall even on a Public network profile where
/// inbound broadcast is filtered.
pub(super) fn run_udp_probe_responder(shared: Arc<ServerShared>, udp_port: u16) {
    let socket = match UdpSocket::bind(("0.0.0.0", udp_port)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[QLPM-AI] Không mở được cổng UDP {udp_port} trả lời dò máy giáo viên: {e}");
            return;
        }
    };
    let _ = socket.set_read_timeout(Some(Duration::from_millis(500)));
    let mut buf = [0u8; 2048];
    while !shared.shutdown.load(Ordering::SeqCst) {
        match socket.recv_from(&mut buf) {
            Ok((n, src)) => {
                if let Ok(text) = std::str::from_utf8(&buf[..n]) {
                    if is_discovery_probe(text) {
                        {
                            let mut seen =
                                shared.probe_seen.lock().unwrap_or_else(|e| e.into_inner());
                            let ip = src.ip().to_string();
                            let due = seen
                                .get(&ip)
                                .map(|t| t.elapsed() >= Duration::from_secs(30))
                                .unwrap_or(true);
                            if due {
                                seen.insert(ip, Instant::now());
                                drop(seen);
                                record_connection_event_kind(&shared, &src.to_string(), "", "probe",
                                    "Đã nhận tín hiệu dò phòng từ máy học sinh/bộ cài; đang chờ agent kết nối điều khiển và xác thực.");
                            }
                        }
                        let payload = signed_beacon_payload(&shared);
                        let _ = socket.send_to(payload.as_bytes(), src);
                        // Student installer scan sees only the active room.
                        let announce = announcement_payload(&shared);
                        let _ = socket.send_to(announce.as_bytes(), src);
                    }
                }
            }
            Err(_) => {}
        }
    }
}
