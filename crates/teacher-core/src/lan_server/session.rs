use super::*;

pub(super) fn handshake_failure_reason(err: &str) -> String {
    if err.contains("Quá hạn") {
        format!(
            "Quá hạn chờ bắt tay (handshake timeout {} giây): máy học sinh đã kết nối TCP nhưng không gửi Hello xác thực.",
            HANDSHAKE_TIMEOUT.as_secs()
        )
    } else if err.contains("Kết nối đã đóng") {
        "Máy học sinh đóng kết nối trước khi gửi Hello xác thực.".to_string()
    } else if err.contains("khung quá lớn") {
        "Máy học sinh gửi khung dữ liệu quá lớn/không hợp lệ trong lúc bắt tay.".to_string()
    } else if err.contains("Server đang tắt") {
        "Máy giáo viên đang tắt trong lúc bắt tay.".to_string()
    } else {
        format!("Lỗi đọc dữ liệu bắt tay từ máy học sinh: {err}")
    }
}

/// Gói tin kiểm tra từ một kết nối có được xử lí không: chưa có ca
/// thì để các hàm ghi nhận tự báo lỗi như cũ; đã có ca thì máy phải ở
/// đúng phòng của ca, máy phòng khác trùng mã không nộp bài/gửi file
/// thực hành/báo vi phạm thay học sinh của ca này được.
fn exam_packet_in_room(shared: &ServerShared, room_name: &str) -> bool {
    shared.exam.session_room_name().is_none() || shared.exam.session_matches_room(room_name)
}

/// Mở khóa một máy của ca thuộc phòng `room_name` (rỗng = ca cũ,
/// coi như phòng hiện tại). Đang phục vụ phòng khác thì không gửi gì
/// và giữ nguyên lease: máy trùng mã ở phòng đang phục vụ không bị
/// mở khóa/hoàn nguyên lease của ca phòng này.
fn send_exam_unlock_to_machine(
    shared: &ServerShared,
    room_name: &str,
    machine_id: &str,
    session_id: &str,
) {
    let active = active_room_snapshot(shared);
    if !room_name.is_empty() && active.name != room_name {
        return;
    }
    let lease_room = if room_name.is_empty() {
        active.name.as_str()
    } else {
        room_name
    };
    let writer = {
        let guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get(machine_id)
            .filter(|st| st.room_generation == active.generation)
            .map(|st| Arc::clone(&st.writer))
    };
    if let Some(writer) = writer {
        let _ = write_teacher_packet(
            &writer,
            &TeacherPacket::ExamPracticalControl {
                request_id: 0,
                session_id: session_id.to_string(),
                action: 2,
                remaining_secs: 0,
                message: "Bài đã thu và kiểm chứng đủ, ca kiểm tra kết thúc.".to_string(),
                payload: String::new(),
            },
        );
        let _ = write_teacher_packet(
            &writer,
            &TeacherPacket::ExamControl {
                request_id: 0,
                session_id: session_id.to_string(),
                action: 3,
                remaining_secs: 0,
                message: "Bài đã thu và kiểm chứng đủ, ca kiểm tra kết thúc.".to_string(),
            },
        );
    }
    // Giáo viên hoàn nguyên lease khóa về trạng thái trước ca (agent
    // không tự mở khóa). Máy ngoại tuyến lúc kết thúc ca được hoàn
    // nguyên tại đây khi kết nối lại; khóa có từ trước ca giữ nguyên.
    restore_exam_lock_lease(shared, lease_room, machine_id, 0);
}

/// Phần khóa ca thi đang áp dụng `(Internet, USB, ứng dụng)` cho đồng
/// bộ khi máy kết nối lại/agent khởi động lại giữa ca.
fn exam_applied_locks_shared(shared: &ServerShared) -> (bool, bool, bool) {
    let practical = shared.exam.practical_config();
    let practical_enabled = practical.as_ref().map(|c| c.enabled).unwrap_or(false);
    (
        shared.exam.active_lock_internet()
            || practical
                .as_ref()
                .map(|c| c.enabled && c.lock_internet)
                .unwrap_or(false),
        practical
            .as_ref()
            .map(|c| c.enabled && c.lock_usb)
            .unwrap_or(false),
        if practical_enabled {
            practical.map(|c| c.block_other_apps).unwrap_or(false)
        } else {
            true
        },
    )
}

fn send_exam_unlock_to_all_finished(shared: &Arc<ServerShared>) {
    if shared.exam.session_state().as_deref() != Some("finished") {
        return;
    }
    // Ca đã kết thúc ở phòng khác: không mở khóa/hoàn nguyên lease
    // lên máy trùng mã ở phòng đang phục vụ. Lease giữ nguyên theo
    // (phòng, máy) và được hoàn nguyên khi quay lại đúng phòng.
    let active = active_room_snapshot(shared);
    if !shared.exam.session_matches_room(&active.name) {
        return;
    }
    let session_room = shared
        .exam
        .session_room_name()
        .filter(|room| !room.is_empty())
        .unwrap_or_else(|| active.name.clone());
    // Ca đã Finished (thu đủ hoặc giáo viên ép kết thúc chấp nhận giữ
    // bản chưa thu trên máy học sinh): mở khóa MỌI máy, kể cả máy chưa
    // thu đủ/ngoại tuyến khi kết nối lại. Trước đây chỉ mở máy thu đủ
    // nên máy ép kết thúc bị khóa Internet/USB/ứng dụng vô hạn.
    for (machine_id, session_id, _) in shared.exam.control_targets_for_room(Some(&active.name)) {
        send_exam_unlock_to_machine(shared, &session_room, &machine_id, &session_id);
    }
    // Ca kết thúc (kể cả thu đủ tự chuyển Finished, không qua nút kết
    // thúc của giáo viên): đợt cập nhật máy học sinh bị dừng vì ca tự
    // chạy lại. Hàm này được gọi ở mọi đường ca vừa finished và cả
    // khi máy kết nối lại sau ca; `resume_update_after_exam` tự bỏ qua
    // khi không có hàng chờ hoặc thầy đã tạm dừng/hủy đợt.
    super::update::resume_update_after_exam(shared);
}

pub(super) fn run_accept_loop(listener: TcpListener, shared: Arc<ServerShared>) {
    while !shared.shutdown.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, peer)) => {
                if shared.active_connections.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                    shared.active_connections.fetch_sub(1, Ordering::SeqCst);
                    eprintln!(
                        "[QLPM-AI] Từ chối kết nối từ {peer}: vượt quá {MAX_CONNECTIONS} kết nối đồng thời"
                    );
                    record_connection_event(
                        &shared,
                        &peer.to_string(),
                        "",
                        false,
                        &format!("Vượt quá {MAX_CONNECTIONS} kết nối đồng thời; máy giáo viên từ chối kết nối mới."),
                    );
                    let _ = stream.shutdown(Shutdown::Both);
                    continue;
                }
                let client_shared = Arc::clone(&shared);
                let spawned = thread::Builder::new()
                    .name("qlpm-student-conn".to_string())
                    .spawn(move || {
                        handle_client(stream, Arc::clone(&client_shared));
                        client_shared
                            .active_connections
                            .fetch_sub(1, Ordering::SeqCst);
                    });
                if spawned.is_err() {
                    shared.active_connections.fetch_sub(1, Ordering::SeqCst);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(15));
            }
            Err(_) => {
                if shared.shutdown.load(Ordering::SeqCst) {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

/// Buffered length-prefixed frame reader that preserves partial frames across
/// read timeouts, so a heartbeat deadline can be enforced without losing data.
pub(super) struct FrameReader {
    stream: TcpStream,
    buf: Vec<u8>,
}

impl FrameReader {
    fn new(stream: TcpStream) -> Self {
        Self {
            stream,
            buf: Vec::new(),
        }
    }

    /// Read one frame, giving up at `deadline` (or on server shutdown).
    fn next_frame(&mut self, deadline: Instant, shared: &ServerShared) -> Result<Vec<u8>, String> {
        loop {
            if self.buf.len() >= 4 {
                let len = u32::from_be_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]])
                    as usize;
                if len > MAX_FRAME_BYTES {
                    return Err(format!("Từ chối khung quá lớn: {len} bytes"));
                }
                if self.buf.len() >= 4 + len {
                    let frame: Vec<u8> = self.buf.drain(..4 + len).skip(4).collect();
                    return Ok(frame);
                }
            }
            // Kiểm tra hạn chót trước mỗi lần đọc thêm, không chỉ khi
            // socket báo hết hạn đọc: đối tác gửi nhỏ giọt từng byte
            // dưới nhịp đọc 1 giây cũng không kéo dài quá hạn tổng.
            // Khung đã đủ trong bộ đệm ở trên vẫn được trả như cũ.
            if Instant::now() >= deadline {
                return Err("Quá hạn chờ khung dữ liệu/heartbeat".to_string());
            }
            let mut chunk = [0u8; 64 * 1024];
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err("Kết nối đã đóng".to_string()),
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e)
                    if e.kind() == io::ErrorKind::WouldBlock
                        || e.kind() == io::ErrorKind::TimedOut
                        || e.kind() == io::ErrorKind::Interrupted =>
                {
                    if Instant::now() >= deadline {
                        return Err("Quá hạn chờ khung dữ liệu/heartbeat".to_string());
                    }
                    if shared.shutdown.load(Ordering::SeqCst) {
                        return Err("Server đang tắt".to_string());
                    }
                }
                Err(e) => return Err(format!("Lỗi đọc TCP: {e}")),
            }
        }
    }
}

pub(super) fn handle_client(stream: TcpStream, shared: Arc<ServerShared>) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    // Short read timeout so FrameReader can enforce deadlines; writes are
    // bounded so one stuck station cannot block commands indefinitely.
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));

    let peer_addr = stream
        .peer_addr()
        .map(|a| a.to_string())
        .unwrap_or_else(|_| "unknown".to_string());

    let mut writer_stream = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let _ = writer_stream.set_write_timeout(Some(WRITE_TIMEOUT));

    // --- Challenge-response handshake (C1/C3) ---
    let server_nonce = hex_encode(&random_bytes(16));
    let challenge = TeacherPacket::Challenge {
        server_nonce: server_nonce.clone(),
    };
    if challenge.write_to(&mut writer_stream).is_err() || writer_stream.flush().is_err() {
        eprintln!("[QLPM-AI] Từ chối kết nối từ {peer_addr}: không gửi được Challenge xác thực");
        record_connection_event(
            &shared,
            &peer_addr,
            "",
            false,
            "Không gửi được thử thách xác thực (Challenge) tới máy học sinh.",
        );
        return;
    }

    let mut reader = FrameReader::new(stream);
    let hello_frame = match reader.next_frame(Instant::now() + HANDSHAKE_TIMEOUT, &shared) {
        Ok(frame) => frame,
        Err(err) => {
            // Distinguish handshake timeout from a peer that vanished:
            // both used to disappear silently, leaving an empty grid with
            // no diagnosable trace on the teacher side.
            let reason = handshake_failure_reason(&err);
            eprintln!("[QLPM-AI] Từ chối kết nối từ {peer_addr}: {reason}");
            record_connection_event(&shared, &peer_addr, "", false, &reason);
            let _ = writer_stream.shutdown(Shutdown::Both);
            return;
        }
    };
    // Bộ cài máy học sinh ghép nối bằng mã 6 số gửi PairingClaim thay
    // cho Hello: trả hash mật khẩu giáo viên đã niêm phong (không bao
    // giờ mật khẩu gốc), không đăng ký máy trạm, rồi đóng kết nối. Mã
    // ghép nối dùng một lần và bị tiêu thụ ngay cả khi gửi kết quả lỗi.
    if let Ok(AgentPacket::PairingClaim {
        claim_id,
        client_nonce,
        proof,
    }) = AgentPacket::decode(&hello_frame)
    {
        let peer_ip = peer_addr
            .rsplit_once(':')
            .map(|(ip, _)| ip.to_string())
            .unwrap_or_else(|| peer_addr.clone());
        let locked_secs = shared
            .join_rate_limiter
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .locked_for(&peer_ip);
        let (result, accepted, log_reason) = if locked_secs > 0 {
            (
                TeacherPacket::PairingResult {
                    accepted: false,
                    reason_code: qlpm_common::pairing::PAIRING_WRONG_CODE,
                    attempts_left: 0,
                    message: format!(
                        "Nhập sai mã phòng nhiều lần. Thầy chờ {locked_secs} giây rồi thử lại."
                    ),
                    server_nonce: server_nonce.clone(),
                    sealed_password_hash: Vec::new(),
                },
                false,
                "Tạm khóa gia nhập do sai mã nhiều lần.".to_string(),
            )
        } else {
            let out =
                handle_pairing_claim(&shared, &claim_id, &client_nonce, &proof, &server_nonce);
            if out.1 {
                shared
                    .join_rate_limiter
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .record_success(&peer_ip);
            } else if !matches!(
                &out.0,
                TeacherPacket::PairingResult { reason_code, .. }
                    if *reason_code == qlpm_common::pairing::PAIRING_PASSWORD_NOT_SET
            ) {
                // Đúng mã phòng nhưng máy giáo viên chưa đặt mật khẩu
                // không phải lần sai mã: không tính vào khóa gia nhập,
                // tránh cài thủ công thử ghim khóa nhiều lần tự khóa máy.
                shared
                    .join_rate_limiter
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .record_failure(&peer_ip);
            }
            out
        };
        let sent = result.write_to(&mut writer_stream).is_ok() && writer_stream.flush().is_ok();
        record_connection_event_kind(
            &shared,
            &peer_addr,
            &claim_id,
            if accepted {
                "pairing"
            } else {
                "pairing-rejected"
            },
            &if sent {
                log_reason
            } else {
                format!("{log_reason} (gửi kết quả về bộ cài thất bại; nếu mã đã đúng thì mã đã bị tiêu thụ, thầy tạo mã mới.)")
            },
        );
        let _ = writer_stream.shutdown(Shutdown::Both);
        return;
    }
    let (machine_id, hostname_raw, student_raw, mac_raw, agent_nonce, proof) =
        match AgentPacket::decode(&hello_frame) {
            Ok(AgentPacket::Hello {
                machine_id,
                hostname,
                student_name,
                mac_address,
                agent_nonce,
                proof,
            }) => (
                machine_id,
                hostname,
                student_name,
                mac_address,
                agent_nonce,
                proof,
            ),
            _ => {
                eprintln!(
                    "[QLPM-AI] Từ chối kết nối từ {peer_addr}: gói đầu tiên không phải Hello hợp lệ"
                );
                record_connection_event(&shared, &peer_addr, "", false,
                    "Gói đầu tiên máy học sinh gửi không phải Hello hợp lệ (sai phiên bản hoặc dữ liệu hỏng).");
                let _ = writer_stream.shutdown(Shutdown::Both);
                return;
            }
        };

    // Cờ khả năng nối cuối Hello (agent cũ = 0): quyết định gói xóa bài
    // kiểm tra có kèm checks hay gửi dạng cũ cho agent này.
    let agent_capabilities = hello_capabilities(&hello_frame);
    let agent_version = hello_agent_version(&hello_frame);
    let hostname = sanitize_limited_text(&hostname_raw, 128);
    let student_name = sanitize_limited_text(&student_raw, 128);
    let mac_address = sanitize_limited_text(&mac_raw, 32).filter(|mac| {
        mac.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'-' | b'.'))
    });
    let nonce_ok = hex_decode(&agent_nonce)
        .map(|n| (8..=64).contains(&n.len()))
        .unwrap_or(false);
    // Authenticate against the room active at handshake time. If the
    // teacher switches rooms mid-handshake, the generation check below
    // rejects this connection instead of letting an old-room student in.
    let room = active_room_snapshot(&shared);
    let peer_ip = peer_addr
        .rsplit_once(':')
        .map(|(ip, _)| ip.to_string())
        .unwrap_or_else(|| peer_addr.clone());
    // Chống dò mã phòng 4 ký tự: sai proof nhiều lần từ một IP thì khóa
    // tạm thời việc gia nhập từ IP đó (máy đã cài đúng mã không bị ảnh
    // hưởng vì proof đúng không tính là lần sai).
    let locked_secs = shared
        .join_rate_limiter
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .locked_for(&peer_ip);
    if locked_secs > 0 {
        record_connection_event(&shared, &peer_addr, &machine_id, false,
            &format!("Tạm khóa gia nhập từ địa chỉ này {locked_secs} giây do nhập sai mã phòng nhiều lần."));
        let _ = writer_stream.shutdown(Shutdown::Both);
        return;
    }
    let expected_proof = agent_proof(&room.derived_key, &agent_nonce, &server_nonce, &machine_id);
    let proof_ok = ct_eq(proof.as_bytes(), expected_proof.as_bytes());
    if proof_ok {
        shared
            .join_rate_limiter
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .record_success(&peer_ip);
    } else if validate_machine_id(&machine_id) {
        shared
            .join_rate_limiter
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .record_failure(&peer_ip);
    }

    if !validate_machine_id(&machine_id)
        || hostname.is_none()
        || student_name.is_none()
        || mac_address.is_none()
        || !nonce_ok
        || !proof_ok
    {
        eprintln!(
            "[QLPM-AI] Từ chối kết nối từ {peer_addr}: Hello không hợp lệ hoặc sai proof (machine_id hợp lệ: {})",
            validate_machine_id(&machine_id)
        );
        record_connection_event(
            &shared,
            &peer_addr,
            &machine_id,
            false,
            if proof_ok {
                "Thông tin máy học sinh không hợp lệ (machine_id/tên máy/MAC)."
            } else {
                "Sai mã phòng: máy học sinh đang dùng mã phòng khác với máy giáo viên."
            },
        );
        let _ = writer_stream.shutdown(Shutdown::Both);
        return;
    }
    let hostname = hostname.unwrap();
    let student_name = student_name.unwrap();
    let mac_address = mac_address.unwrap();
    // Last known display name for the disconnect activity row (the
    // station entry itself may already be gone after a room switch).
    let mut display_name = student_name.clone();
    // Khóa thiết bị riêng: máy đã bị giáo viên xóa (thu hồi) không vào
    // lại được bằng khóa cũ; máy mới/cài lại nhận khóa mới khi đúng mã.
    let device_token = hello_device_token(&hello_frame);
    let device_token_hash = if machine_id.starts_with("DIAG-") {
        String::new()
    } else {
        match shared
            .device_registry
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .check_and_register(&shared.data_dir, &room.name, &machine_id, &device_token)
        {
            Ok(hash) => hash,
            Err(reason) => {
                record_connection_event(&shared, &peer_addr, &machine_id, false, &reason);
                let reject = TeacherPacket::Welcome {
                    accepted: false,
                    message: reason,
                    thumb_interval_ms: 0,
                    server_nonce: server_nonce.clone(),
                    proof: teacher_proof(
                        &room.derived_key,
                        &agent_nonce,
                        &server_nonce,
                        &machine_id,
                    ),
                };
                let _ = reject.write_to(&mut writer_stream);
                let _ = writer_stream.flush();
                let _ = writer_stream.shutdown(Shutdown::Both);
                return;
            }
        }
    };

    // Installer diagnostics authenticate with a throwaway DIAG identity.
    // They prove network + room code only; registering them as a station
    // polluted the grid/log and masked whether the real agent connected.
    if machine_id.starts_with("DIAG-") && hostname == "KiemTraKetNoi" {
        let welcome = TeacherPacket::Welcome {
            accepted: true,
            message: "Kiểm tra kết nối đạt (không đăng ký máy trạm).".to_string(),
            thumb_interval_ms: 0,
            server_nonce: server_nonce.clone(),
            proof: teacher_proof(&room.derived_key, &agent_nonce, &server_nonce, &machine_id),
        };
        let _ = welcome.write_to(&mut writer_stream);
        let _ = writer_stream.flush();
        record_connection_event_kind(&shared, &peer_addr, &machine_id, "diagnostic",
            "Bộ cài kiểm tra kết nối đạt; đây không phải agent thật và không đăng ký vào lưới máy trạm.");
        let _ = writer_stream.shutdown(Shutdown::Both);
        return;
    }

    if active_room_snapshot(&shared).generation != room.generation {
        eprintln!(
            "[QLPM-AI] Từ chối kết nối từ {peer_addr}: phòng đã chuyển trong lúc bắt tay, máy học sinh thuộc phòng cũ."
        );
        record_connection_event(&shared, &peer_addr, &machine_id, false,
            "Phòng đã chuyển trong lúc bắt tay; máy học sinh thuộc phòng cũ nên không kết nối vào phòng mới.");
        let _ = writer_stream.shutdown(Shutdown::Both);
        return;
    }

    let session = SecureSession::new(&room.derived_key, &agent_nonce, &server_nonce, true);
    let writer = Arc::new(Mutex::new(StationWriter {
        stream: writer_stream,
        session: session.clone(),
    }));
    let conn_id = shared.next_conn_id.fetch_add(1, Ordering::SeqCst);

    // Tra số máy đã lưu TRƯỚC khi khóa stations: không lồng khóa
    // machine_numbers trong khóa stations. An toàn vì số máy được
    // đọc lại và đồng bộ vào station ngay trước khi bật `ready`
    // (xem dưới, cùng giá trị đẩy xuống bong bóng): giáo viên gán số
    // trong lúc máy đang bắt tay vẫn được áp, không kẹt số cũ.
    let machine_number = machine_number_for(&shared, &room.name, &machine_id);
    // Gieo trạng thái khóa từ lần kết nối trước (nếu có): agent giữ
    // khóa qua ngắt kết nối, nên station tạo lại với mặc định sẽ hiện
    // sai trên giao diện và làm lease ca thi chụp sai trạng thái
    // trước ca (mở oan khóa giáo viên khóa tay). Máy chưa từng được
    // biết dùng mặc định của agent.
    let remembered_locks =
        remembered_station_lock_state(&shared, &room.name, &machine_id).unwrap_or_default();
    // Reserve the machine_id atomically. A duplicate that is already online is
    // REJECTED (the existing station is never kicked off).
    let duplicate = {
        let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        if guard.contains_key(&machine_id) {
            true
        } else {
            guard.insert(
                machine_id.clone(),
                StationState {
                    conn_id,
                    agent_capabilities,
                    device_token_hash: device_token_hash.clone(),
                    room_generation: room.generation,
                    machine_id: machine_id.clone(),
                    hostname,
                    user_name: student_name.clone(),
                    student_name,
                    mac_address,
                    peer_addr: peer_addr.clone(),
                    active_app: String::new(),
                    window_title: String::new(),
                    cpu_pct: 0,
                    ram_pct: 0,
                    locked: false,
                    running_apps: Vec::new(),
                    latest_thumb: None,
                    thumb_seq: 0,
                    violations_count: 0,
                    collected_files: Vec::new(),
                    last_ack: None,
                    hand: false,
                    help: false,
                    done: false,
                    student_message: String::new(),
                    student_event_at: String::new(),
                    checkin_pending: false,
                    collected_dir: String::new(),
                    last_collect_summary: String::new(),
                    machine_number,
                    bubble_enabled: false,
                    bubble_locked: false,
                    chat_enabled: false,
                    // Trạng thái khóa đã nhớ từ lần kết nối trước
                    // (máy mới: mặc định SafeGuard của agent — khóa
                    // cứng Internet/USB tắt, ứng dụng/từ khóa/Cốc Cốc
                    // bật). Agent báo lại USB thật ngay sau bắt tay và
                    // gói dò sẵn sàng đồng bộ Internet/USB, nên giá trị
                    // gieo chỉ là điểm bắt đầu đúng nhất đã biết.
                    internet_lock: remembered_locks.internet,
                    app_lock: remembered_locks.app,
                    sensitive_keywords: remembered_locks.sensitive_keywords,
                    coccoc_lock: remembered_locks.coccoc,
                    usb_locked: remembered_locks.usb,
                    usb_lock_error: String::new(),
                    agent_version: agent_version.clone(),
                    last_seen_unix: Some(
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_secs() as i64)
                            .unwrap_or(0),
                    ),
                    update_state: String::new(),
                    update_percent: 0,
                    update_message: String::new(),
                    collect_sessions: BTreeMap::new(),
                    ready: false,
                    writer: Arc::clone(&writer),
                },
            );
            false
        }
    };

    let teacher_proof_value =
        teacher_proof(&room.derived_key, &agent_nonce, &server_nonce, &machine_id);

    if duplicate {
        eprintln!(
            "[QLPM-AI] Từ chối kết nối trùng machine_id '{machine_id}' từ {peer_addr}: máy đang online, giữ nguyên máy cũ"
        );
        record_connection_event(
            &shared,
            &peer_addr,
            &machine_id,
            false,
            "Trùng mã máy (machine_id) với một máy đang online.",
        );
        let reject = TeacherPacket::Welcome {
            accepted: false,
            message: "Từ chối kết nối: machine_id đang online từ một kết nối khác.".to_string(),
            thumb_interval_ms: 0,
            server_nonce: server_nonce.clone(),
            proof: teacher_proof_value,
        };
        if let Ok(mut guard) = writer.lock() {
            let _ = reject.write_to(&mut guard.stream);
            let _ = guard.stream.flush();
            let _ = guard.stream.shutdown(Shutdown::Both);
        }
        return;
    }

    let welcome = TeacherPacket::Welcome {
        accepted: true,
        message: "Chào mừng kết nối QLPM-AI".to_string(),
        thumb_interval_ms: 2500,
        server_nonce: server_nonce.clone(),
        proof: teacher_proof_value,
    };
    let welcome_sent = match writer.lock() {
        Ok(mut guard) => {
            welcome.write_to(&mut guard.stream).is_ok() && guard.stream.flush().is_ok()
        }
        Err(_) => false,
    };
    if !welcome_sent {
        let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        if guard.get(&machine_id).map(|st| st.conn_id) == Some(conn_id) {
            guard.remove(&machine_id);
        }
        drop(guard);
        eprintln!(
            "[QLPM-AI] Từ chối kết nối '{machine_id}' từ {peer_addr}: không gửi được Welcome xác thực"
        );
        record_connection_event(
            &shared,
            &peer_addr,
            &machine_id,
            false,
            "Xác thực đúng nhưng không gửi được Welcome tới máy học sinh (kết nối đã đứt).",
        );
        return;
    }
    println!(
        "[QLPM-AI] Máy học sinh '{machine_id}' ({peer_addr}) đã kết nối và xác thực thành công."
    );
    record_connection_event(
        &shared,
        &peer_addr,
        &machine_id,
        true,
        "Kết nối và xác thực thành công.",
    );
    // Đọc lại số máy ngoài khóa stations và đồng bộ vào station cùng
    // lúc bật ready: bao phủ trường hợp giáo viên vừa gán số trong
    // lúc bắt tay (bản tra trước khi khóa stations ở trên có thể đã
    // cũ). Cùng một giá trị dùng cho nhật ký và bong bóng dưới đây.
    let machine_number = machine_number_for(&shared, &room.name, &machine_id);
    // Only now may commands be dispatched to this station (Welcome is first).
    {
        let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(st) = guard.get_mut(&machine_id) {
            if st.conn_id == conn_id {
                st.machine_number = machine_number.clone();
                st.ready = true;
            }
        }
    }
    super::update::note_station_version(&shared, &machine_id, &agent_version);
    log_activity(
        &shared,
        &room.name,
        &machine_id,
        &machine_number,
        &display_name,
        "connected",
        "Kết nối và xác thực thành công.".to_string(),
    );

    // On (re)connect, push the bubble with the persisted machine number
    // for this room+machine; chat starts disabled every session (hand
    // raise still works), bubble itself shown and unlocked by default.
    {
        let packet = TeacherPacket::SetBubble {
            request_id: 0,
            enabled: true,
            locked: false,
            machine_number,
            chat_enabled: false,
        };
        if write_teacher_packet(&writer, &packet).is_ok() {
            apply_sent_packet_side_effects(&shared, &[machine_id.clone()], &packet);
        } else {
            record_connection_event_kind(
                &shared,
                &peer_addr,
                &machine_id,
                "warning",
                "Máy đã kết nối nhưng không gửi được trạng thái bong bóng/số máy ban đầu.",
            );
        }
    }
    shared.broadcast.maybe_start_for_new_station(
        room.generation,
        &machine_id,
        agent_capabilities,
        &writer,
    );
    // Đồng bộ khóa ca thi khi kết nối lại/agent khởi động lại giữa ca:
    // agent có thể đã mất trạng thái khóa Internet/ứng dụng trong bộ
    // nhớ, station phía giáo viên cũng vừa tạo mới. Chụp lease nếu
    // chưa có (máy ngoại tuyến lúc bắt đầu ca; lease đã có thì giữ
    // nguyên trạng thái trước ca) rồi gửi lệnh khóa + cập nhật giao
    // diện giáo viên theo cùng lệnh. Ca đã kết thúc thì không khóa
    // lại, phần hoàn nguyên lease ở dưới xử lí.
    // Mọi đồng bộ ca thi khi kết nối lại chỉ áp cho máy ở đúng phòng
    // của ca: máy phòng khác trùng mã không nhận đề/khóa/lệnh thu.
    let exam_in_this_room = shared.exam.session_matches_room(&room.name);
    if exam_in_this_room
        && !matches!(
            shared.exam.session_state().as_deref(),
            Some("finished") | None
        )
    {
        if let Some((_, session_id, _)) = shared
            .exam
            .control_targets_for_room(Some(&room.name))
            .into_iter()
            .find(|target| target.0 == machine_id)
        {
            let applied = exam_applied_locks_shared(&shared);
            capture_exam_lock_lease(&shared, &room.name, &machine_id, &session_id, applied);
            apply_exam_locks_to_machine(&shared, &room.name, &machine_id, applied, 0);
        }
    }
    // Phòng chờ kiểu B đang mở: máy kết nối lại (hoặc vừa vào phòng)
    // nhận ngay màn chọn tên/xác nhận danh tính của chính máy này;
    // tên đã xác nhận trước khi mất mạng vẫn khóa cho máy này.
    if exam_in_this_room && agent_capabilities & qlpm_common::wire::AGENT_CAP_EXAM_V4 != 0 {
        send_exam_lobby_to_machine(
            &shared,
            &room.name,
            &machine_id,
            qlpm_common::wire::EXAM_LOBBY_OPEN,
            "",
        );
    }
    // Ca kiểm tra đang chạy: máy kết nối lại nhận đúng đề đã đảo + bài
    // đã lưu + thời gian còn lại theo đồng hồ máy giáo viên.
    if exam_in_this_room
        && agent_capabilities & qlpm_common::wire::AGENT_CAP_EXAM != 0
        && (!shared.exam.session_needs_v2()
            || agent_capabilities & qlpm_common::wire::AGENT_CAP_EXAM_V2 != 0)
        && (!shared.exam.session_needs_v3()
            || agent_capabilities & qlpm_common::wire::AGENT_CAP_EXAM_V3 != 0)
    {
        if let Some((_, session_id, student_name, class_name, remaining, show_score, payload)) =
            shared
                .exam
                .start_payload_for_in_room(Some(&room.name), &machine_id)
        {
            let packet = TeacherPacket::ExamStart {
                request_id: 0,
                session_id: session_id.clone(),
                student_name,
                class_name,
                remaining_secs: remaining.max(0) as u32,
                show_score,
                payload,
            };
            let _ = write_teacher_packet(&writer, &packet);
            if agent_capabilities & qlpm_common::wire::AGENT_CAP_EXAM_V3 != 0 {
                for (_, practical_session, config_text, folder_name, practical_remaining, files) in
                    shared
                        .exam
                        .practical_start_payloads_for_room(Some(&room.name), Some(&machine_id))
                {
                    let transfer_id = format!("restore-{}", practical_session);
                    let _ = write_teacher_packet(
                        &writer,
                        &TeacherPacket::ExamPracticalStart {
                            request_id: 0,
                            session_id: practical_session.clone(),
                            config_text,
                            folder_name,
                            remaining_secs: practical_remaining.max(0) as u32,
                        },
                    );
                    for file in files {
                        let sha = file.sha256_hex();
                        let total = file.data.len() as u64;
                        let mut offset = 0usize;
                        loop {
                            let end = (offset + 1024 * 1024).min(file.data.len());
                            let _ = write_teacher_packet(
                                &writer,
                                &TeacherPacket::ExamPracticalFileChunk {
                                    request_id: 0,
                                    session_id: practical_session.clone(),
                                    transfer_id: transfer_id.clone(),
                                    relative_path: file.relative_path.clone(),
                                    offset: offset as u64,
                                    total_size: total,
                                    sha256_hex: sha.clone(),
                                    data: file.data[offset..end].to_vec(),
                                },
                            );
                            if end >= file.data.len() {
                                break;
                            }
                            offset = end;
                        }
                    }
                }
            }
            // Ca đang tạm dừng: máy kết nối lại cũng phải khóa nhập liệu,
            // đóng băng đồng hồ và đóng băng ứng dụng thực hành như cả lớp.
            if let Some(remaining) = shared.exam.paused_remaining() {
                if agent_capabilities & qlpm_common::wire::AGENT_CAP_EXAM_V3 != 0 {
                    let _ = write_teacher_packet(
                        &writer,
                        &TeacherPacket::ExamPracticalControl {
                            request_id: 0,
                            session_id: session_id.clone(),
                            action: 3,
                            remaining_secs: remaining.max(0) as u32,
                            message: "Ca kiểm tra đang tạm dừng.".to_string(),
                            payload: String::new(),
                        },
                    );
                }
                let pause = TeacherPacket::ExamControl {
                    request_id: 0,
                    session_id,
                    action: 4,
                    remaining_secs: remaining.max(0) as u32,
                    message: "Ca kiểm tra đang tạm dừng. Em chờ thầy cô tiếp tục nhé.".to_string(),
                };
                let _ = write_teacher_packet(&writer, &pause);
            }
        }
    }

    if exam_in_this_room
        && agent_capabilities & qlpm_common::wire::AGENT_CAP_EXAM_V3 != 0
        && shared
            .exam
            .practical_needs_collect_in_room(Some(&room.name), &machine_id)
    {
        for (_, practical_session, config_text, folder_name, practical_remaining, _files) in shared
            .exam
            .practical_start_payloads_for_room(Some(&room.name), Some(&machine_id))
        {
            let _ = write_teacher_packet(
                &writer,
                &TeacherPacket::ExamPracticalStart {
                    request_id: 0,
                    session_id: practical_session.clone(),
                    config_text,
                    folder_name,
                    remaining_secs: practical_remaining.max(0) as u32,
                },
            );
            if shared
                .exam
                .claim_expire_collect(&practical_session, &machine_id, "practical")
            {
                if write_teacher_packet(
                    &writer,
                    &TeacherPacket::ExamPracticalControl {
                        request_id: 0,
                        session_id: practical_session.clone(),
                        action: 1,
                        remaining_secs: 0,
                        message: "Thu lại bài thực hành sau khi kết nối lại.".to_string(),
                        payload: String::new(),
                    },
                )
                .is_err()
                {
                    shared.exam.release_expire_collect(
                        &practical_session,
                        &machine_id,
                        "practical",
                    );
                }
            }
        }
    }

    if exam_in_this_room
        && matches!(
            shared.exam.session_state().as_deref(),
            Some("closing" | "expired")
        )
    {
        if shared
            .exam
            .machine_fully_collected_in_room(Some(&room.name), &machine_id)
        {
            if let Some((_, session_id, _)) = shared
                .exam
                .control_targets_for_room(Some(&room.name))
                .into_iter()
                .find(|target| target.0 == machine_id)
            {
                send_exam_unlock_to_machine(&shared, &room.name, &machine_id, &session_id);
            }
        } else if let Some((_, session_id, _)) = shared
            .exam
            .control_targets_for_room(Some(&room.name))
            .into_iter()
            .find(|target| target.0 == machine_id)
        {
            if shared
                .exam
                .claim_expire_collect(&session_id, &machine_id, "theory")
            {
                if write_teacher_packet(
                    &writer,
                    &TeacherPacket::ExamControl {
                        request_id: 0,
                        session_id: session_id.clone(),
                        action: 2,
                        remaining_secs: 0,
                        message: "Hệ thống đang thu và kiểm chứng bài sau khi kết nối lại."
                            .to_string(),
                    },
                )
                .is_err()
                {
                    shared
                        .exam
                        .release_expire_collect(&session_id, &machine_id, "theory");
                }
            }
        }
    }
    send_exam_unlock_to_all_finished(&shared);
    // Lease còn sót của ca đã kết thúc ở đúng phòng này (kể cả khi ca
    // hiện tại đã là ca khác/phòng khác) được hoàn nguyên cho máy
    // vừa kết nối lại; ca chưa kết thúc của phòng này thì giữ khóa.
    restore_stale_exam_lock_lease(&shared, &room.name, &machine_id);

    // Keepalive: agent coi 30s không nhận khung nào là mất phiên (C12),
    // nên server gửi RequestThumb định kỳ 10s cho từng máy đang online.
    {
        let keepalive_shared = Arc::clone(&shared);
        let keepalive_writer = Arc::clone(&writer);
        let keepalive_machine = machine_id.clone();
        let _ = thread::Builder::new()
            .name("qlpm-keepalive".to_string())
            .spawn(move || loop {
                for _ in 0..100 {
                    if keepalive_shared.shutdown.load(Ordering::SeqCst) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(100));
                }
                let still_online = {
                    let guard = keepalive_shared
                        .stations
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    guard
                        .get(&keepalive_machine)
                        .map(|st| st.conn_id == conn_id && st.ready)
                        .unwrap_or(false)
                };
                if !still_online {
                    return;
                }
                if write_teacher_packet(
                    &keepalive_writer,
                    &TeacherPacket::RequestThumb { request_id: 0 },
                )
                .is_err()
                {
                    return;
                }
            });
    }

    // --- Encrypted session loop; heartbeat deadline 30s (C12-server) ---
    let mut read_session = session;
    let mut last_heartbeat = Instant::now();
    let mut disconnect_reason = "máy giáo viên đang tắt".to_string();
    while !shared.shutdown.load(Ordering::SeqCst) {
        if active_room_snapshot(&shared).generation != room.generation {
            disconnect_reason = "giáo viên đã chuyển sang phòng khác".to_string();
            break;
        }
        let frame = match reader.next_frame(last_heartbeat + HEARTBEAT_DEADLINE, &shared) {
            Ok(frame) => frame,
            Err(err) => {
                disconnect_reason = if err.contains("Quá hạn") {
                    format!(
                        "quá hạn heartbeat {} giây, máy học sinh không còn phản hồi",
                        HEARTBEAT_DEADLINE.as_secs()
                    )
                } else {
                    err
                };
                break;
            }
        };
        let plaintext = match read_session.open(&frame) {
            Ok(pt) => pt,
            Err(err) => {
                disconnect_reason = format!("giải mã phiên thất bại: {err}");
                break;
            }
        };
        let packet = match AgentPacket::decode(&plaintext) {
            Ok(pkt) => {
                // Any authenticated, decryptable packet proves liveness;
                // thumbnails/acks must not let a live agent be evicted
                // merely because its background heartbeat thread is busy.
                last_heartbeat = Instant::now();
                pkt
            }
            Err(err) => {
                disconnect_reason = format!("gói tin phiên không hợp lệ: {err}");
                break;
            }
        };

        match packet {
            AgentPacket::Hello { .. } | AgentPacket::PairingClaim { .. } => {
                // Identity is fixed at handshake; a second Hello changes
                // nothing, and pairing claims are only valid as the very
                // first handshake packet (handled before the session).
            }
            AgentPacket::Heartbeat {
                active_app,
                window_title,
                cpu_pct,
                ram_pct,
                locked,
                running_apps,
            } => {
                last_heartbeat = Instant::now();
                let mut app_events: Vec<(&'static str, String)> = Vec::new();
                let mut log_identity = (String::new(), String::new());
                {
                    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(st) = guard.get_mut(&machine_id) {
                        if st.conn_id == conn_id {
                            let new_active = clean_display_text(&active_app, 128);
                            let new_title = clean_display_text(&window_title, 512);
                            let new_apps: Vec<String> = running_apps
                                .iter()
                                .take(128)
                                .map(|a| clean_display_text(a, 128))
                                .filter(|a| !a.is_empty())
                                .collect();
                            app_events = app_activity_events(
                                &st.running_apps,
                                &st.window_title,
                                &st.active_app,
                                &new_apps,
                                &new_title,
                                &new_active,
                            );
                            log_identity = (st.machine_number.clone(), st.student_name.clone());
                            st.active_app = new_active;
                            st.window_title = new_title;
                            st.cpu_pct = cpu_pct.min(100);
                            st.ram_pct = ram_pct.min(100);
                            st.locked = locked;
                            st.running_apps = new_apps;
                            st.last_seen_unix = Some(
                                std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_secs() as i64)
                                    .unwrap_or(0),
                            );
                        }
                    }
                }
                for (kind, detail) in app_events {
                    log_activity(
                        &shared,
                        &room.name,
                        &machine_id,
                        &log_identity.0,
                        &log_identity.1,
                        kind,
                        detail,
                    );
                }
            }
            AgentPacket::ScreenThumb {
                width,
                height,
                format,
                image_bytes,
            } => {
                let fmt = clean_display_text(&format, 16).to_ascii_lowercase();
                let fmt = if fmt.is_empty() {
                    "bmp".to_string()
                } else {
                    fmt
                };
                let is_jpeg = fmt == "jpeg";
                let entry = Arc::new((fmt, image_bytes));
                let mut updated = false;
                {
                    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(st) = guard.get_mut(&machine_id) {
                        if st.conn_id == conn_id {
                            st.latest_thumb = Some(Arc::clone(&entry));
                            st.thumb_seq = st.thumb_seq.saturating_add(1);
                            updated = true;
                        }
                    }
                }
                if updated && is_jpeg {
                    shared
                        .broadcast
                        .on_student_jpeg_frame(&machine_id, width, height, entry);
                }
            }
            AgentPacket::FileCollected {
                request_id,
                relative_path,
                data,
            } => {
                if let Err(err) = handle_file_collected(
                    &shared,
                    &machine_id,
                    conn_id,
                    &room,
                    request_id,
                    &relative_path,
                    &data,
                ) {
                    // Đánh dấu phiên thu có lỗi lưu: chế độ kiểm tra tuyệt
                    // đối không xóa bài trên máy học sinh trong trường hợp này.
                    {
                        let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(st) = guard.get_mut(&machine_id) {
                            if st.conn_id == conn_id {
                                if let Some(session) = st.collect_sessions.get_mut(&request_id) {
                                    session.save_error = true;
                                }
                            }
                        }
                    }
                    let detail = format!(
                        "Thu bài lỗi: tệp '{relative_path}' bị từ chối hoặc không lưu được: {err}"
                    );
                    push_classroom_log(
                        &shared,
                        room.generation,
                        &machine_id,
                        request_id,
                        false,
                        detail.clone(),
                    );
                    let (number, name) = station_log_identity(&shared, &room.name, &machine_id);
                    log_activity(
                        &shared,
                        &room.name,
                        &machine_id,
                        &number,
                        &name,
                        "collect-error",
                        detail,
                    );
                }
            }
            AgentPacket::ActionAck {
                request_id,
                ok,
                summary,
            } => {
                let summary = clean_display_text(&summary, 512);
                // Ack BroadcastH264Start (id riêng): máy báo lỗi giải mã
                // H.264 được chuyển sang JPEG dự phòng ngay khung sau.
                shared
                    .broadcast
                    .note_h264_ack(&machine_id, request_id, ok, &summary);
                if summary.starts_with("Đã xóa ")
                    && summary.contains("file thực hành")
                    && exam_packet_in_room(&shared, &room.name)
                {
                    let finished = shared
                        .exam
                        .mark_practical_deleted(&machine_id, ok, &summary);
                    if finished {
                        send_exam_unlock_to_all_finished(&shared);
                    } else if shared.exam.session_state().as_deref() == Some("closing")
                        && shared
                            .exam
                            .machine_fully_collected_in_room(Some(&room.name), &machine_id)
                    {
                        if let Some((_, session_id, _)) = shared
                            .exam
                            .control_targets_for_room(Some(&room.name))
                            .into_iter()
                            .find(|target| target.0 == machine_id)
                        {
                            send_exam_unlock_to_machine(
                                &shared,
                                &room.name,
                                &machine_id,
                                &session_id,
                            );
                        }
                    }
                }
                // A CollectFiles ack gets an enriched summary (file count,
                // bytes, destination folder; a clear warning on 0 files).
                let mut log_entry: Option<(bool, String)> = None;
                // Pha 2 chế độ kiểm tra: gói xóa chỉ được tạo khi quyết
                // định kiểm chứng đạt; gửi sau khi thả khóa stations.
                let mut pending_exam_delete: Option<TeacherPacket> = None;
                // Trong khóa stations chỉ ghi last_ack và lấy phiên thu
                // ra; kiểm chứng tệp đã lưu (I/O đĩa + SHA-256) chạy
                // ngoài khóa để không chặn mọi máy khác.
                let (collect_session, station_present) = {
                    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                    match guard.get_mut(&machine_id) {
                        Some(st) if st.conn_id == conn_id => {
                            st.last_ack = Some((request_id, ok, summary.clone()));
                            // Agent hoãn điểm danh vì máy đang thi lý
                            // thuyết (đua thời gian với chặn phía
                            // server): gỡ cờ chờ điểm danh, không để
                            // badge treo tới hết ca.
                            if !ok && summary.contains("hoãn điểm danh") {
                                st.checkin_pending = false;
                            }
                            (st.collect_sessions.remove(&request_id), true)
                        }
                        _ => (None, false),
                    }
                };
                match collect_session {
                    Some(session) => {
                        let (log_ok, mut enriched) = collect_ack_summary(ok, &summary, &session);
                        if session.exam {
                            match exam_delete_decision(ok, &summary, &session) {
                                Ok((relative_paths, checks)) => {
                                    enriched.push_str(&format!(
                                        "; chế độ kiểm tra: máy giáo viên đã kiểm chứng đủ {} tệp ({} bytes) đã lưu, đang xóa đúng các tệp đó trên máy học sinh",
                                        relative_paths.len(),
                                        session.total_bytes
                                    ));
                                    if agent_capabilities & AGENT_CAP_DELETE_COLLECTED_CHECKS == 0 {
                                        enriched.push_str(
                                            " (máy học sinh dùng agent cũ chưa hỗ trợ kiểm chứng nội dung khi xóa: lệnh xóa gửi dạng cũ theo đường dẫn, nên cập nhật agent)",
                                        );
                                    }
                                    pending_exam_delete =
                                        Some(TeacherPacket::DeleteCollectedFiles {
                                            // Id riêng, truy vết được về
                                            // request thu gốc.
                                            request_id: request_id | (1u64 << 63),
                                            source_dir: "NopBai".to_string(),
                                            relative_paths,
                                            // Song song relative_paths:
                                            // (size, sha256_hex) dữ liệu đã
                                            // nhận/lưu ở pha thu. Agent cũ
                                            // không quảng bá khả năng này thì
                                            // bỏ checks để khung là dạng cũ
                                            // agent cũ decode được (xóa theo
                                            // đường dẫn như trước), thay vì
                                            // byte thừa ngắt phiên.
                                            checks: if agent_capabilities
                                                & AGENT_CAP_DELETE_COLLECTED_CHECKS
                                                != 0
                                            {
                                                checks
                                            } else {
                                                Vec::new()
                                            },
                                        });
                                }
                                Err(reason) => {
                                    enriched.push_str(&format!(
                                        "; chế độ kiểm tra: KHÔNG xóa bài trên máy học sinh vì {reason}"
                                    ));
                                }
                            }
                        }
                        {
                            let mut guard =
                                shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                            if let Some(st) = guard.get_mut(&machine_id) {
                                if st.conn_id == conn_id && st.room_generation == room.generation {
                                    if let Some(dir) = &session.dir {
                                        st.collected_dir = dir.to_string_lossy().into_owned();
                                    }
                                    st.last_collect_summary = enriched.clone();
                                }
                            }
                        }
                        log_entry = Some((log_ok, enriched));
                    }
                    None if station_present => {
                        if let Some(count) = parse_collect_ack_count(&summary) {
                            // Ack without a registered session (e.g. the
                            // request predates this server run): still
                            // surface the 0-file warning clearly.
                            let (log_ok, enriched) = if ok && count == 0 {
                                (
                                    false,
                                    format!(
                                        "⚠ Thu được 0 tệp: thư mục nộp bài trống hoặc chưa có bài. ({summary})"
                                    ),
                                )
                            } else {
                                (ok, summary.clone())
                            };
                            {
                                let mut guard =
                                    shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                                if let Some(st) = guard.get_mut(&machine_id) {
                                    if st.conn_id == conn_id {
                                        st.last_collect_summary = enriched.clone();
                                    }
                                }
                            }
                            log_entry = Some((log_ok, enriched));
                        }
                    }
                    None => {}
                }
                match log_entry {
                    Some((log_ok, enriched)) => {
                        push_classroom_log(
                            &shared,
                            room.generation,
                            &machine_id,
                            request_id,
                            log_ok,
                            enriched.clone(),
                        );
                        let (number, name) = station_log_identity(&shared, &room.name, &machine_id);
                        log_activity(
                            &shared,
                            &room.name,
                            &machine_id,
                            &number,
                            &name,
                            if log_ok { "collect" } else { "collect-error" },
                            enriched,
                        );
                    }
                    None => {
                        // Folder-send acks: intermediate files stay out
                        // of both logs (one folder = one log line per
                        // machine, from the final file); failures and
                        // the final ack are enriched with the folder
                        // name/total so the teacher sees the outcome.
                        let folder_info = {
                            let mut guard = shared
                                .folder_ack_info
                                .lock()
                                .unwrap_or_else(|e| e.into_inner());
                            guard.retain(|_, info| {
                                info.created.elapsed() < Duration::from_secs(3600)
                            });
                            guard.get(&request_id).cloned()
                        };
                        if let Some(info) = folder_info {
                            if ok && !info.is_final {
                                // last_ack above still records it.
                            } else {
                                let enriched = format!(
                                    "Gửi thư mục '{}' ({} tệp): {}",
                                    info.folder_name, info.total_files, summary
                                );
                                push_classroom_log(
                                    &shared,
                                    room.generation,
                                    &machine_id,
                                    request_id,
                                    ok,
                                    enriched.clone(),
                                );
                                let (number, name) =
                                    station_log_identity(&shared, &room.name, &machine_id);
                                log_activity(
                                    &shared,
                                    &room.name,
                                    &machine_id,
                                    &number,
                                    &name,
                                    if ok { "send-folder" } else { "ack-error" },
                                    enriched,
                                );
                            }
                        } else {
                            // Classroom + activity logs: only meaningful
                            // events. Routine screenshot/stream/remote-input
                            // acks stay out (last_ack above still records
                            // them); failures always get through.
                            if !ack_is_routine_noise(ok, &summary) {
                                push_classroom_log(
                                    &shared,
                                    room.generation,
                                    &machine_id,
                                    request_id,
                                    ok,
                                    summary.clone(),
                                );
                            }
                            if let Some((kind, detail)) = ack_activity(ok, &summary) {
                                let (number, name) =
                                    station_log_identity(&shared, &room.name, &machine_id);
                                log_activity(
                                    &shared,
                                    &room.name,
                                    &machine_id,
                                    &number,
                                    &name,
                                    kind,
                                    detail,
                                );
                            }
                        }
                    }
                }
                if let Some(delete_packet) = pending_exam_delete {
                    let delete_request_id = match &delete_packet {
                        TeacherPacket::DeleteCollectedFiles { request_id, .. } => *request_id,
                        _ => 0,
                    };
                    let file_count = match &delete_packet {
                        TeacherPacket::DeleteCollectedFiles { relative_paths, .. } => {
                            relative_paths.len()
                        }
                        _ => 0,
                    };
                    match write_teacher_packet(&writer, &delete_packet) {
                        Ok(()) => {
                            let detail = format!(
                                "Chế độ kiểm tra: đã kiểm chứng bài thu và gửi lệnh xóa {file_count} tệp đã thu trong Desktop\\NopBai trên máy học sinh; chờ máy xác nhận đã xóa"
                            );
                            push_classroom_log(
                                &shared,
                                room.generation,
                                &machine_id,
                                delete_request_id,
                                true,
                                detail.clone(),
                            );
                            let (number, name) =
                                station_log_identity(&shared, &room.name, &machine_id);
                            log_activity(
                                &shared,
                                &room.name,
                                &machine_id,
                                &number,
                                &name,
                                "exam-delete-request",
                                detail,
                            );
                        }
                        Err(err) => {
                            let detail = format!(
                                "Chế độ kiểm tra: đã thu và kiểm chứng đủ bài nhưng không gửi được lệnh xóa bài trên máy học sinh: {err}; bài vẫn còn trong Desktop\\NopBai"
                            );
                            push_classroom_log(
                                &shared,
                                room.generation,
                                &machine_id,
                                delete_request_id,
                                false,
                                detail.clone(),
                            );
                            let (number, name) =
                                station_log_identity(&shared, &room.name, &machine_id);
                            log_activity(
                                &shared,
                                &room.name,
                                &machine_id,
                                &number,
                                &name,
                                "exam-delete-error",
                                detail,
                            );
                        }
                    }
                }
            }
            AgentPacket::ExamAnswer {
                session_id,
                seq,
                answers,
                submitted,
                focus_warnings,
            } => {
                let outcome = if !exam_packet_in_room(&shared, &room.name) {
                    Err("Gói bài làm từ máy ở phòng khác với ca kiểm tra, đã bỏ qua.".to_string())
                } else {
                    qlpm_common::exam::decode_answers(&answers).and_then(|decoded| {
                        shared.exam.record_answer(
                            &machine_id,
                            &session_id,
                            seq,
                            decoded,
                            submitted,
                            focus_warnings,
                        )
                    })
                };
                let (accepted, message) = match outcome {
                    Ok((ok, code)) => (ok, code),
                    Err(e) => (false, e),
                };
                let receipt = TeacherPacket::ExamReceipt {
                    session_id: session_id.clone(),
                    seq,
                    submitted: submitted && accepted,
                    message: if accepted {
                        shared
                            .exam
                            .receipt_message(&machine_id, submitted, &message)
                    } else {
                        message.clone()
                    },
                };
                let writer = {
                    let guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                    guard
                        .get(&machine_id)
                        .filter(|st| st.conn_id == conn_id)
                        .map(|st| Arc::clone(&st.writer))
                };
                if let Some(writer) = writer {
                    let _ = write_teacher_packet(&writer, &receipt);
                }
                if submitted && accepted {
                    if shared.exam.session_state().as_deref() == Some("finished") {
                        send_exam_unlock_to_all_finished(&shared);
                    } else if shared.exam.session_state().as_deref() == Some("closing")
                        && shared
                            .exam
                            .machine_fully_collected_in_room(Some(&room.name), &machine_id)
                    {
                        send_exam_unlock_to_machine(&shared, &room.name, &machine_id, &session_id);
                    }
                    push_classroom_log(
                        &shared,
                        room.generation,
                        &machine_id,
                        0,
                        true,
                        "Học sinh đã nộp bài kiểm tra, máy giáo viên đã nhận và chốt bài"
                            .to_string(),
                    );
                }
            }
            AgentPacket::ExamReadiness {
                probe_id,
                agent_version,
                exam_active,
                session_id,
                payload_images,
                payload_image_bytes,
                webview_ok,
                clock_unix,
                user_name,
                hostname,
                internet_locked,
                usb_locked,
                screen_locked,
            } => {
                // Báo cáo dò của máy phòng khác trùng mã không được
                // thành báo cáo sẵn sàng của học sinh trong ca này.
                if exam_packet_in_room(&shared, &room.name) {
                    shared.exam.record_probe(
                        &machine_id,
                        crate::exam::ProbeReport {
                            probe_id,
                            agent_version,
                            exam_active,
                            session_id,
                            payload_images,
                            payload_image_bytes,
                            webview_ok,
                            clock_unix,
                            user_name,
                            hostname,
                            internet_locked,
                            usb_locked,
                            screen_locked,
                            received_unix: 0,
                        },
                    );
                }
                // Đồng bộ trạng thái khóa trên giao diện giáo viên
                // theo trạng thái thật agent báo về, tránh lệch khi
                // agent khởi động lại/khôi phục khóa ngoài lệnh vừa gửi.
                {
                    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(st) = guard.get_mut(&machine_id) {
                        if st.conn_id == conn_id {
                            st.internet_lock = internet_locked;
                            st.usb_locked = usb_locked;
                        }
                    }
                }
                snapshot_station_lock_state(&shared, &room.name, &machine_id);
            }
            AgentPacket::ExamViolation {
                session_id,
                kind_code,
                detail,
                active_app,
                window_title,
            } => {
                let detail = clean_display_text(&detail, 400);
                let active_app = clean_display_text(&active_app, 200);
                let window_title = clean_display_text(&window_title, 300);
                let violation_result = if exam_packet_in_room(&shared, &room.name) {
                    shared.exam.record_violation(
                        &machine_id,
                        &session_id,
                        kind_code,
                        &detail,
                        &active_app,
                        &window_title,
                    )
                } else {
                    Err(
                        "Sự kiện vi phạm từ máy ở phòng khác với ca kiểm tra, đã bỏ qua."
                            .to_string(),
                    )
                };
                match violation_result {
                    Ok(()) => {
                        push_classroom_log(
                            &shared,
                            room.generation,
                            &machine_id,
                            0,
                            false,
                            format!(
                                "Vi phạm kiểm tra: {detail}{}",
                                if active_app.is_empty() {
                                    String::new()
                                } else {
                                    format!(" (ứng dụng: {active_app})")
                                }
                            ),
                        );
                    }
                    Err(e) => {
                        eprintln!("[exam] Bỏ qua vi phạm từ {machine_id}: {e}");
                    }
                }
            }
            AgentPacket::UpdateStatus {
                state,
                percent,
                message,
                ..
            } => {
                super::update::note_update_status(&shared, &machine_id, state, percent, &message);
            }
            AgentPacket::UsbLockStatus { locked, error } => {
                let error = clean_display_text(&error, 512);
                let changed = {
                    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                    match guard.get_mut(&machine_id) {
                        Some(st) if st.conn_id == conn_id => {
                            let changed = st.usb_locked != locked || st.usb_lock_error != error;
                            st.usb_locked = locked;
                            st.usb_lock_error = error.clone();
                            changed
                        }
                        _ => false,
                    }
                };
                // Trạng thái USB thật agent kiểm chứng: nhớ dài hạn để
                // kết nối lại/lease trước ca không coi USB đang khóa
                // tay là đang mở.
                snapshot_station_lock_state(&shared, &room.name, &machine_id);
                if changed && (!error.is_empty() || locked) {
                    let detail = if error.is_empty() {
                        "USB lưu trữ đang khóa trên máy học sinh (agent đã kiểm chứng policy)"
                            .to_string()
                    } else if locked {
                        format!("USB lưu trữ đang khóa nhưng có cảnh báo: {error}")
                    } else {
                        format!("Khóa USB chưa đạt trên máy học sinh: {error}")
                    };
                    push_classroom_log(
                        &shared,
                        room.generation,
                        &machine_id,
                        0,
                        error.is_empty() || locked,
                        detail.clone(),
                    );
                    if !error.is_empty() {
                        let (number, name) = station_log_identity(&shared, &room.name, &machine_id);
                        log_activity(
                            &shared,
                            &room.name,
                            &machine_id,
                            &number,
                            &name,
                            "usb-lock-error",
                            detail,
                        );
                    }
                }
            }
            AgentPacket::SafetyViolation {
                category_code,
                matched_rule,
                detail,
                auto_locked,
            } => {
                let student_name = {
                    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(st) = guard.get_mut(&machine_id) {
                        if st.conn_id == conn_id {
                            st.violations_count += 1;
                            if auto_locked {
                                st.locked = true;
                            }
                            st.student_name.clone()
                        } else {
                            String::new()
                        }
                    } else {
                        String::new()
                    }
                };

                let event = SafetyViolationEvent {
                    timestamp_iso: utc_timestamp_iso(),
                    machine_id: machine_id.clone(),
                    student_name,
                    category: violation_category_from_code(category_code),
                    matched_rule: clean_display_text(&matched_rule, 256),
                    detail: clean_display_text(&detail, 1024),
                    auto_locked,
                    process_terminated: auto_locked,
                };
                // Dedupe: the same machine+category+rule within 60 s is
                // one meaningful log entry (count/lock state above still
                // update). Learning-app detections arrive warn-only
                // (auto_locked=false) from the agent and stay that way.
                let dedupe_key = format!("{}|{}|{}", machine_id, category_code, event.matched_rule);
                let is_duplicate = {
                    let mut seen = shared
                        .violation_dedupe
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    // Chỉ chống trùng trong cùng room generation: khóa
                    // còn sót của phòng cũ (gói ghi dở lúc chuyển phòng)
                    // không chặn cảnh báo đầu tiên của phòng mới.
                    let dup = seen
                        .get(&dedupe_key)
                        .map(|(gen, t)| {
                            *gen == room.generation && t.elapsed() < Duration::from_secs(60)
                        })
                        .unwrap_or(false);
                    if !dup {
                        seen.insert(dedupe_key, (room.generation, Instant::now()));
                    }
                    dup
                };
                if !is_duplicate {
                    {
                        let mut vlist = shared
                            .recent_violations
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        if vlist.len() >= MAX_RECENT_VIOLATIONS {
                            vlist.remove(0);
                        }
                        // Gắn generation của kết nối gửi gói: nếu giáo
                        // viên đã chuyển phòng trong lúc gói này đang
                        // xử lý, vi phạm của phòng cũ không hiện trong
                        // danh sách của phòng mới (recent_violations lọc
                        // theo generation đang phục vụ).
                        vlist.push((room.generation, event.clone()));
                    }
                    {
                        let _log_guard = shared.log_mutex.lock().unwrap_or_else(|e| e.into_inner());
                        // Tách tệp theo ngày địa phương của máy giáo
                        // viên (violations_YYYY-MM-DD.csv), không gộp
                        // mọi ngày vào một tệp "live" lớn dần mãi.
                        let _ = violation_log::append_violation_csv(
                            &shared.data_dir.join("logs"),
                            &LocalDateTime::now_local().date,
                            &event,
                        );
                    }
                    let (number, _) = station_log_identity(&shared, &room.name, &machine_id);
                    log_activity(
                        &shared,
                        &room.name,
                        &machine_id,
                        &number,
                        &event.student_name,
                        "violation",
                        format!(
                            "Vi phạm quy tắc: {} — quy tắc khớp '{}'. {}{}",
                            event.category.as_vi_label(),
                            event.matched_rule,
                            event.detail,
                            if event.auto_locked {
                                " (đã tự khóa máy)"
                            } else {
                                ""
                            }
                        ),
                    );
                }
            }
            AgentPacket::ExamPracticalFileChunk {
                session_id,
                transfer_id,
                relative_path,
                offset,
                total_size,
                sha256_hex,
                data,
            } => {
                let chunk_result = if exam_packet_in_room(&shared, &room.name) {
                    shared.exam.record_practical_chunk(
                        &machine_id,
                        &session_id,
                        &transfer_id,
                        &relative_path,
                        offset,
                        total_size,
                        &sha256_hex,
                        &data,
                    )
                } else {
                    Err(
                        "File thực hành từ máy ở phòng khác với ca kiểm tra, đã bỏ qua."
                            .to_string(),
                    )
                };
                if let Err(err) = chunk_result {
                    push_classroom_log(
                        &shared,
                        room.generation,
                        &machine_id,
                        0,
                        false,
                        format!("Nhận file thực hành lỗi ({relative_path}): {err}"),
                    );
                }
            }
            AgentPacket::ExamPracticalManifest {
                session_id,
                transfer_id,
                kind,
                complete,
                files_text,
                message,
            } => {
                let manifest_result = if exam_packet_in_room(&shared, &room.name) {
                    shared.exam.record_practical_manifest(
                        &machine_id,
                        &session_id,
                        &transfer_id,
                        kind,
                        complete,
                        &files_text,
                        &message,
                    )
                } else {
                    Err("Bài thực hành từ máy ở phòng khác với ca kiểm tra, đã bỏ qua; không xóa bản học sinh.".to_string())
                };
                match manifest_result {
                    Ok(outcome) => {
                        push_classroom_log(
                            &shared,
                            room.generation,
                            &machine_id,
                            0,
                            outcome.accepted && (kind == 1 || outcome.complete),
                            outcome.message.clone(),
                        );
                        let (number, name) = station_log_identity(&shared, &room.name, &machine_id);
                        log_activity(
                            &shared,
                            &room.name,
                            &machine_id,
                            &number,
                            &name,
                            "exam-practical",
                            outcome.message.clone(),
                        );
                        if let Some(delete_manifest) = outcome.delete_manifest {
                            let packet = TeacherPacket::ExamPracticalControl {
                                request_id: 0,
                                session_id: session_id.clone(),
                                action: 6,
                                remaining_secs: 0,
                                message: "Máy giáo viên đã kiểm chứng đủ file thực hành."
                                    .to_string(),
                                payload: delete_manifest,
                            };
                            if write_teacher_packet(&writer, &packet).is_err() {
                                push_classroom_log(
                                    &shared,
                                    room.generation,
                                    &machine_id,
                                    0,
                                    false,
                                    "Đã kiểm chứng đủ file thực hành nhưng chưa gửi được lệnh xóa bản học sinh; bản học sinh vẫn được giữ.".to_string(),
                                );
                            }
                        }
                        if outcome.session_finished {
                            send_exam_unlock_to_all_finished(&shared);
                        } else if outcome.unlock_machine {
                            send_exam_unlock_to_machine(
                                &shared,
                                &room.name,
                                &machine_id,
                                &session_id,
                            );
                        }
                    }
                    Err(err) => {
                        push_classroom_log(
                            &shared,
                            room.generation,
                            &machine_id,
                            0,
                            false,
                            format!("Thu thực hành lỗi, không xóa bản học sinh: {err}"),
                        );
                    }
                }
            }
            AgentPacket::ExamLobbyClaim {
                session_id,
                student_id,
            } => {
                // Phòng chờ kiểu B: máy giáo viên quyết định khóa
                // trùng tên/máy, vắng/miễn thi; kết quả gửi riêng cho
                // máy vừa chọn (xác nhận hoặc từ chối kèm danh sách
                // mới), rồi phát trạng thái mới cho mọi máy để tên
                // vừa khóa hiện mờ ngay, không chọn trùng được nữa.
                let infos = lobby_station_infos(&shared);
                let outcome = shared.exam.claim_identity(
                    &room.name,
                    &machine_id,
                    &session_id,
                    &student_id,
                    &infos,
                );
                let action = if outcome.accepted {
                    qlpm_common::wire::EXAM_LOBBY_CONFIRMED
                } else {
                    qlpm_common::wire::EXAM_LOBBY_REJECTED
                };
                send_exam_lobby_to_machine(
                    &shared,
                    &room.name,
                    &machine_id,
                    action,
                    &outcome.message,
                );
                broadcast_exam_lobby_except(
                    &shared,
                    &room.name,
                    qlpm_common::wire::EXAM_LOBBY_OPEN,
                    "",
                    Some(&machine_id),
                );
                let (number, _name) = station_log_identity(&shared, &room.name, &machine_id);
                log_activity(
                    &shared,
                    &room.name,
                    &machine_id,
                    &number,
                    &outcome.student_name,
                    if outcome.accepted {
                        "exam-lobby-claim"
                    } else {
                        "exam-lobby-rejected"
                    },
                    outcome.message.clone(),
                );
            }
            AgentPacket::StudentCheckIn {
                student_name,
                class_name,
            } => {
                // Any StudentCheckIn answer ends the pending state, even
                // if the name itself turns out unusable.
                set_checkin_pending(&shared, &[machine_id.clone()], false);
                let (Some(student_name), Some(class_name)) = (
                    sanitize_limited_text(&student_name, 128),
                    sanitize_limited_text(&class_name, 128),
                ) else {
                    continue;
                };
                let checkin_display = if class_name.is_empty() {
                    student_name.clone()
                } else {
                    format!("{student_name} ({class_name})")
                };
                if !student_name.is_empty() {
                    display_name = checkin_display.clone();
                    let online_identity = {
                        let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                        match guard.get_mut(&machine_id) {
                            Some(st) if st.conn_id == conn_id => {
                                st.student_name = checkin_display.clone();
                                Some((st.machine_number.clone(), st.user_name.clone()))
                            }
                            _ => None,
                        }
                    };
                    let (machine_number, user_name) = online_identity.unwrap_or_else(|| {
                        (
                            machine_number_for(&shared, &room.name, &machine_id),
                            String::new(),
                        )
                    });
                    // Persist the attendance row (same machine+room+date
                    // updates in place) and the activity-log entry.
                    let now = LocalDateTime::now_local();
                    let saved = {
                        let _guard = shared
                            .records_mutex
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        shared.records.record_checkin(
                            &room.name,
                            &machine_id,
                            &machine_number,
                            &user_name,
                            &student_name,
                            &class_name,
                            &now,
                        )
                    };
                    match saved {
                        Ok(entry) => {
                            push_classroom_log(
                                &shared,
                                room.generation,
                                &machine_id,
                                0,
                                true,
                                format!("Điểm danh: {checkin_display}"),
                            );
                            log_activity(
                                &shared,
                                &room.name,
                                &machine_id,
                                &machine_number,
                                &checkin_display,
                                "checkin",
                                format!(
                                    "Điểm danh: {checkin_display}{}",
                                    if entry.period.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" — {}", entry.period)
                                    }
                                ),
                            );
                        }
                        Err(err) => {
                            push_classroom_log(
                                &shared,
                                room.generation,
                                &machine_id,
                                0,
                                false,
                                format!(
                                    "Điểm danh: {checkin_display} (chưa lưu được danh sách điểm danh: {err})"
                                ),
                            );
                        }
                    }
                }
                // Vừa điểm danh xong mà phòng chờ đang mở: gửi lại
                // màn chọn tên kèm gợi ý đúng tên vừa điểm danh.
                send_exam_lobby_to_machine(
                    &shared,
                    &room.name,
                    &machine_id,
                    qlpm_common::wire::EXAM_LOBBY_OPEN,
                    "",
                );
            }
            AgentPacket::StudentEvent { kind, text } => {
                let text = clean_display_text(&text, 500);
                let log_line = {
                    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                    match guard.get_mut(&machine_id) {
                        Some(st) if st.conn_id == conn_id => apply_student_event(st, kind, &text),
                        _ => None,
                    }
                };
                if let Some((log_ok, line, kind)) = log_line {
                    push_classroom_log(
                        &shared,
                        room.generation,
                        &machine_id,
                        0,
                        log_ok,
                        line.clone(),
                    );
                    let (number, name) = station_log_identity(&shared, &room.name, &machine_id);
                    log_activity(&shared, &room.name, &machine_id, &number, &name, kind, line);
                }
            }
        }
    }

    // Chụp trạng thái khóa lần cuối trước khi station bị xóa: agent
    // vẫn giữ khóa khi ngắt kết nối, lần vào lại phải gieo đúng trạng
    // thái này (kể cả khi đường đổi khóa nào đó chưa chụp).
    snapshot_station_lock_state(&shared, &room.name, &machine_id);
    // Remove station only if this connection is still the active one.
    // Disconnect also ends any pending check-in for this station.
    let online_identity = {
        let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        let identity = match guard.get(&machine_id) {
            Some(st) if st.conn_id == conn_id => {
                Some((st.machine_number.clone(), st.student_name.clone()))
            }
            _ => None,
        };
        if let Some(st) = guard.get_mut(&machine_id) {
            if st.conn_id == conn_id {
                st.checkin_pending = false;
                guard.remove(&machine_id);
            }
        }
        identity
    };
    // Room switch already removed the station; fall back to the
    // persisted number and the last known display name. Đọc số máy đã
    // lưu ngoài khóa stations.
    let is_active_disconnect = online_identity.is_some();
    let (disconnect_number, disconnect_name) = online_identity.unwrap_or_else(|| {
        (
            machine_number_for(&shared, &room.name, &machine_id),
            display_name.clone(),
        )
    });
    if is_active_disconnect && shared.broadcast.is_exhibit_source(&machine_id) {
        let _ = stop_broadcast_internal(&shared, 0);
        log_activity(
            &shared,
            &room.name,
            &machine_id,
            &disconnect_number,
            &disconnect_name,
            "broadcast-stop",
            "Đã dừng chiếu bài mẫu vì máy nguồn vừa ngắt kết nối.".to_string(),
        );
    }
    eprintln!(
        "[QLPM-AI] Máy học sinh '{machine_id}' ({peer_addr}) đã ngắt kết nối: {disconnect_reason}."
    );
    record_connection_event_kind(
        &shared,
        &peer_addr,
        &machine_id,
        "disconnected",
        &format!("Máy đã ngắt kết nối: {disconnect_reason}."),
    );
    log_activity(
        &shared,
        &room.name,
        &machine_id,
        &disconnect_number,
        &disconnect_name,
        "disconnected",
        format!("Máy đã ngắt kết nối: {disconnect_reason}."),
    );
    if let Ok(guard) = writer.lock() {
        let _ = guard.stream.shutdown(Shutdown::Both);
    };
}

pub(super) fn violation_category_from_code(code: u8) -> ViolationCategory {
    match code {
        1 => ViolationCategory::SensitiveAdultOrViolence,
        2 => ViolationCategory::GameEmulator,
        3 => ViolationCategory::BlockedGame,
        4 => ViolationCategory::CocCocBackgroundBypass,
        6 => ViolationCategory::TamperAttempt,
        _ => ViolationCategory::BlockedWebsite,
    }
}
