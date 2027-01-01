use super::*;

pub(super) fn push_log(log_lines: &mut Vec<String>, line: String) {
    if log_lines.len() >= MAX_LOG_LINES {
        log_lines.remove(0);
    }
    log_lines.push(line);
}

/// Connect with a bounded timeout to the first resolvable address (C12).
pub(super) fn connect_with_timeout(server_addr: &str) -> Result<TcpStream, String> {
    let addrs: Vec<std::net::SocketAddr> = server_addr
        .to_socket_addrs()
        .map_err(|e| format!("Không phân giải được địa chỉ máy chủ '{server_addr}': {e}"))?
        .collect();
    if addrs.is_empty() {
        return Err(format!(
            "Không phân giải được địa chỉ máy chủ '{server_addr}'."
        ));
    }
    let mut last_err = String::new();
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(e) => last_err = format!("{addr}: {e}"),
        }
    }
    Err(format!(
        "Không thể kết nối TCP tới máy chủ '{server_addr}' trong {} giây: {last_err}",
        CONNECT_TIMEOUT.as_secs()
    ))
}

/// Connect to the Teacher LAN TCP server and run the authenticated handshake
/// (Challenge -> Hello+proof -> Welcome+teacher proof, C1). Works identically
/// for a discovered teacher and a fixed `server_ip`. After Welcome, every
/// frame is sealed/opened with [`SecureSession`].
pub fn run_agent_session_with_options(
    server_addr: &str,
    room_secret: &str,
    machine_id: &str,
    student_name: &str,
    mac_address: &str,
    options: &AgentSessionOptions,
    max_commands: Option<usize>,
) -> Result<AgentSessionResult, String> {
    let mut read_stream = connect_with_timeout(server_addr)?;
    let _ = read_stream.set_nodelay(true);
    // Tổng hạn bắt tay 30 giây tính từ lúc nối TCP xong, khớp hạn
    // máy giáo viên chờ Hello (qlpm_common::timeouts). Trước đây mỗi
    // gói chờ riêng 10 giây nên máy giáo viên bận trả lời chậm là
    // máy trạm bỏ cuộc trước và báo lỗi lệch nguyên nhân.
    let handshake_deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    read_stream
        .set_write_timeout(qlpm_common::timeouts::handshake_write_timeout(
            handshake_deadline,
        ))
        .map_err(|e| format!("Không đặt được write timeout: {e}"))?;
    // Note: std TcpStream exposes no TCP keepalive switch; the session read
    // deadline below is the liveness mechanism (C12).
    let peer_ip = read_stream
        .peer_addr()
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| server_addr.to_string());
    let derived_subnet = derive_lan_subnet_from_ip(&peer_ip);
    let mut log_lines = Vec::new();

    // 1a. Teacher challenge first: proves nothing yet, binds our proof to a
    //     fresh server nonce.
    let challenge_frame = qlpm_common::timeouts::read_frame_before_deadline(
        &mut read_stream,
        handshake_deadline,
    )
    .map_err(|e| {
        if qlpm_common::timeouts::is_timeout_error(&e) {
            format!(
                "Quá {} giây chờ máy giáo viên gửi thử thách xác thực (Challenge) sau khi đã nối TCP: máy giáo viên có thể đang bận hoặc treo. Máy trạm sẽ tự thử kết nối lại.",
                HANDSHAKE_TIMEOUT.as_secs()
            )
        } else {
            format!("Không đọc được thử thách xác thực (Challenge) từ máy giáo viên: {e}")
        }
    })?;
    let server_nonce = match TeacherPacket::decode(&challenge_frame)
        .map_err(|e| format!("Thử thách xác thực (Challenge) không hợp lệ: {e}"))?
    {
        TeacherPacket::Challenge { server_nonce } => {
            if server_nonce.trim().is_empty() || server_nonce.len() > 256 {
                return Err("Máy chủ gửi Challenge không hợp lệ.".to_string());
            }
            server_nonce
        }
        other => {
            return Err(format!(
                "Gói tin đầu tiên từ máy chủ không phải Challenge: {other:?}"
            ));
        }
    };

    // 1b. Hello with our proof of the room secret (the secret itself is
    //     never sent).
    let agent_nonce = hex_encode(&random_bytes(16));
    let hostname = win_os::detect_machine_id();
    let hello_student_name = student_name.chars().take(128).collect::<String>();
    let mac_address = if !mac_address.is_empty()
        && mac_address.len() <= 32
        && mac_address
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'-' | b'.'))
    {
        mac_address.to_string()
    } else {
        "00:00:00:00:00:00".to_string()
    };
    let hello = AgentPacket::Hello {
        machine_id: machine_id.to_string(),
        hostname,
        student_name: hello_student_name,
        mac_address,
        proof: agent_proof(room_secret, &agent_nonce, &server_nonce, machine_id),
        agent_nonce: agent_nonce.clone(),
    };
    // Quảng bá khả năng (hiểu checks của DeleteCollectedFiles, chiếu
    // H.264 khi có bộ giải mã Media Foundation thật) để teacher mới
    // gửi đúng dạng gói; teacher cũ bỏ qua 4 byte cuối, proof giữ
    // nguyên công thức cũ.
    let hello_frame = qlpm_common::wire::encode_hello_with_device_version(
        &hello,
        advertised_capabilities(),
        &options.device_token,
        env!("CARGO_PKG_VERSION"),
    )
    .ok_or_else(|| "Không mã hóa được gói Hello kèm cờ khả năng".to_string())?;
    // Ghi Hello cũng nằm trong tổng hạn 30 giây: hết hạn thì báo rõ
    // thay vì ghi vào phiên máy giáo viên đã bỏ.
    let Some(write_timeout) = qlpm_common::timeouts::handshake_write_timeout(handshake_deadline)
    else {
        return Err(format!(
            "Quá {} giây bắt tay trước khi gửi được Hello xác thực. Máy trạm sẽ tự thử kết nối lại.",
            HANDSHAKE_TIMEOUT.as_secs()
        ));
    };
    let _ = read_stream.set_write_timeout(Some(write_timeout));
    write_frame(&mut read_stream, &hello_frame)
        .map_err(|e| format!("Lỗi gửi Hello xác thực tới máy giáo viên: {e}"))?;
    read_stream
        .flush()
        .map_err(|e| format!("Lỗi gửi Hello: {e}"))?;

    // 1c. Welcome: verify the teacher proof BEFORE trusting anything in it.
    let welcome_frame = qlpm_common::timeouts::read_frame_before_deadline(
        &mut read_stream,
        handshake_deadline,
    )
    .map_err(|e| {
        if qlpm_common::timeouts::is_timeout_error(&e) {
            format!(
                "Đã gửi Hello nhưng quá {} giây (tổng hạn bắt tay) chưa nhận được Welcome từ máy giáo viên: máy giáo viên có thể đang bận xử lí nhiều máy cùng vào. Máy trạm sẽ tự thử kết nối lại.",
                HANDSHAKE_TIMEOUT.as_secs()
            )
        } else {
            format!("Không đọc được Welcome xác thực từ máy giáo viên: {e}")
        }
    })?;
    let server_thumb_interval_ms = match TeacherPacket::decode(&welcome_frame)
        .map_err(|e| format!("Welcome xác thực không hợp lệ: {e}"))?
    {
        TeacherPacket::Welcome {
            accepted,
            message,
            thumb_interval_ms,
            server_nonce: welcome_nonce,
            proof,
        } => {
            let expected = teacher_proof(room_secret, &agent_nonce, &welcome_nonce, machine_id);
            if welcome_nonce != server_nonce || !ct_eq(proof.as_bytes(), expected.as_bytes()) {
                return Err(
                    "Xác thực máy giáo viên thất bại (teacher proof không đúng) — ngắt kết nối."
                        .to_string(),
                );
            }
            if !accepted {
                return Err(format!("Máy chủ giáo viên từ chối kết nối: {message}"));
            }
            push_log(
                &mut log_lines,
                format!(
                    "Đã kết nối và xác thực máy giáo viên tại {server_addr}: {message} (chu kỳ ảnh {thumb_interval_ms} ms)"
                ),
            );
            crate::self_update::promote_pending_on_start(options.workdir_override.as_deref());
            crate::self_update::write_health(options.workdir_override.as_deref());
            if let Some(callback) = &options.on_authenticated {
                callback(server_addr);
            }
            thumb_interval_ms.clamp(1000, 10_000)
        }
        other => {
            return Err(format!(
                "Gói tin bắt tay từ máy chủ không phải Welcome: {other:?}"
            ));
        }
    };

    // 1d. Encrypted session from here on; writer thread + read deadline.
    // Đặt lại hạn ghi phiên 10 giây (socket đang mang phần còn lại
    // của tổng hạn bắt tay, có thể rất ngắn).
    let _ = read_stream.set_write_timeout(Some(WRITE_TIMEOUT));
    let session = SecureSession::new(room_secret, &agent_nonce, &server_nonce, false);
    let mut recv_session = session.clone();
    let write_stream = read_stream
        .try_clone()
        .map_err(|e| format!("Không sao chép được socket TCP: {e}"))?;
    let mut cleanup_guard = SessionCleanupGuard::new(options.execute_os_actions);
    cleanup_guard.read_stream = read_stream.try_clone().ok();
    let (writer, writer_handle) = spawn_writer(write_stream, session);
    cleanup_guard.writer = Some(Arc::clone(&writer));
    cleanup_guard.writer_handle = Some(writer_handle);
    read_stream
        .set_read_timeout(Some(SESSION_READ_DEADLINE))
        .map_err(|e| format!("Không đặt được read timeout phiên: {e}"))?;

    // 2. Initialize real student paths (`Desktop`, `Desktop\BaiTap`, `Desktop\NopBai`, `Archive`).
    let paths = StudentPaths::resolve(options.workdir_override.as_deref());
    for dir in [&paths.desktop, &paths.baitap, &paths.nopbai, &paths.archive] {
        let _ = fs::create_dir_all(dir);
    }

    // Khóa USB đã lưu bền vững: áp lại ngay khi kết nối (agent khởi động
    // lại/học sinh khác đăng nhập có HKCU khác). Trạng thái thật được gửi
    // về máy giáo viên sau Heartbeat/ảnh đầu tiên ở dưới.
    let usb_state_path = usb_lock::usb_state_path(options.workdir_override.as_deref());
    if let Some(outcome) =
        usb_lock::reapply_saved_usb_lock(&usb_state_path, options.execute_os_actions)
    {
        push_log(
            &mut log_lines,
            format!(
                "Áp lại khóa USB đã lưu{}: {}",
                if outcome.ok { "" } else { " LỖI" },
                outcome.summary
            ),
        );
    }

    // 3. Report watchdog tamper restart immediately if applicable.
    if options.initial_tamper_count > 0 {
        write_packet(
            &writer,
            &AgentPacket::SafetyViolation {
                category_code: violation_code(&ViolationCategory::TamperAttempt),
                matched_rule: "watchdog_restart".to_string(),
                detail: format!(
                    "MayTram bị tắt trái phép — Watchdog đã tự khởi động lại (lần {})",
                    options.initial_tamper_count
                ),
                auto_locked: false,
            },
        )?;
        push_log(
            &mut log_lines,
            format!(
                "Đã gửi cảnh báo TamperAttempt (lần {}) về máy chủ giáo viên.",
                options.initial_tamper_count
            ),
        );
    }

    // 4. Shared state & the ONE process-wide ScreenLock controller (C6):
    //    the same overlay/hook survives reconnects, so unlock always works
    //    and the first heartbeat of a new session reports the real state.
    let screen_lock = match &options.screen_lock {
        Some(ctrl) => {
            ctrl.configure(&options.password_hash, options.execute_os_actions);
            Arc::clone(ctrl)
        }
        None => shared_controller(&options.password_hash, options.execute_os_actions),
    };
    screen_lock.sync_to_ui();
    cleanup_guard.screen_lock = Some(Arc::clone(&screen_lock));
    // Process-wide rules state (default locks ON): desired/applied rules,
    // SafeGuard scanner, forgiven bookkeeping (C7) and queued violations
    // all survive reconnects; the worker also starts enforcement from
    // this same state before any teacher connection exists.
    let shared_rules = options
        .shared_rules
        .clone()
        .unwrap_or_else(SharedRulesState::new);
    shared_rules.set_student_name(student_name);
    if !options.always_on_safeguard {
        push_log(
            &mut log_lines,
            "always_on_safeguard=false trong cấu hình cũ bị bỏ qua: khóa mặc định luôn bật, chỉ giáo viên tắt được qua SetRules."
                .to_string(),
        );
    }
    // Default locks apply immediately on connect, without waiting for a
    // teacher SetRules packet and without asking the student: SafeGuard
    // scanner (real OS mode) + desired browser lock policy/firewall for
    // the now-known teacher subnet. The automatic path never kills an
    // already-open browser (unsaved work); see reconcile_browser_lock.
    let background_scanner_running = if options.execute_os_actions {
        start_always_on_safeguard(
            &shared_rules,
            Arc::clone(&screen_lock),
            machine_id.to_string(),
            options.auto_lock_on_violation,
        )
    } else {
        shared_rules.safeguard_running()
    };
    {
        let desired = shared_rules.desired_rules();
        let (ok, detail) = shared_rules.reconcile_desired_browser_lock(
            &derived_subnet,
            options.execute_os_actions,
            false,
        );
        push_log(
            &mut log_lines,
            format!(
                "Khóa mặc định khi kết nối{}: internet_lock={}, app_lock={}, sensitive_keywords={}, coccoc_lock={} (mong muốn); scanner SafeGuard chạy={}; trình duyệt: {detail}",
                if ok { "" } else { " LỖI" },
                on_off(desired.internet_lock),
                on_off(desired.app_lock),
                on_off(desired.sensitive_keywords),
                on_off(desired.coccoc_lock),
                background_scanner_running,
            ),
        );
    }
    let forgive_recent: Arc<dyn Fn() + Send + Sync> = {
        let shared_rules = Arc::clone(&shared_rules);
        Arc::new(move || shared_rules.forgive_recent())
    };
    let init_cfg = StreamConfig {
        hd: false,
        width: DEFAULT_THUMB_WIDTH,
        height: DEFAULT_THUMB_HEIGHT,
        interval_ms: if options.enable_background_loop {
            server_thumb_interval_ms.max(DEFAULT_THUMB_INTERVAL_MS)
        } else {
            DEFAULT_THUMB_INTERVAL_MS
        },
        quality: DEFAULT_THUMB_QUALITY,
    };
    let shared = Arc::new(Mutex::new(SharedSessionState {
        active_app: "Desktop sạch".to_string(),
        window_title: format!("Desktop sạch — {student_name}"),
        student_name: student_name.to_string(),
        running_apps: vec!["MayTram.exe".to_string(), "explorer.exe".to_string()],
        stream_cfg: init_cfg.clone(),
    }));

    // Notify server immediately if teacher unlocks locally via Ctrl+Alt+Shift+U.
    {
        let writer_cb = Arc::clone(&writer);
        let shared_cb = Arc::clone(&shared);
        let forgive_cb = Arc::clone(&forgive_recent);
        let use_real = options.execute_os_actions;
        screen_lock.set_on_emergency_unlock(move || {
            forgive_cb();
            let (app, title, apps, cfg) = if let Ok(st) = shared_cb.lock() {
                (
                    st.active_app.clone(),
                    format!("{} — {}", st.active_app, st.student_name),
                    st.running_apps.clone(),
                    st.stream_cfg.clone(),
                )
            } else {
                return;
            };
            let _ = send_heartbeat(&writer_cb, &app, &title, false, &apps, use_real);
            let _ = send_screen_jpeg(&writer_cb, &app, false, &cfg, use_real);
            let _ = write_packet(
                &writer_cb,
                &AgentPacket::ActionAck {
                    request_id: 0,
                    ok: true,
                    summary: "Đã mở khóa khẩn cấp tại chỗ bằng mật khẩu giáo viên".to_string(),
                },
            );
        });
    }

    // 5. Initial Heartbeat & JPEG thumbnail
    send_heartbeat(
        &writer,
        "Desktop sạch",
        &format!("Desktop sạch — {student_name}"),
        screen_lock.is_locked(),
        &["MayTram.exe".to_string(), "explorer.exe".to_string()],
        options.execute_os_actions,
    )?;
    let init_bytes = send_screen_jpeg(
        &writer,
        "Desktop sạch",
        screen_lock.is_locked(),
        &init_cfg,
        options.execute_os_actions,
    )?;
    push_log(
        &mut log_lines,
        format!(
            "Đã gửi Heartbeat và ảnh màn hình JPEG ban đầu ({}x{}, {} bytes)",
            init_cfg.width, init_cfg.height, init_bytes
        ),
    );
    // Trạng thái khóa USB thật (đọc lại registry trên Windows) để lưới máy
    // giáo viên hiện đúng ngay khi máy kết nối, không chờ lệnh khóa/mở.
    {
        let (usb_locked, usb_error) =
            usb_lock::current_status(&usb_state_path, options.execute_os_actions);
        write_packet(
            &writer,
            &AgentPacket::UsbLockStatus {
                locked: usb_locked,
                error: usb_error,
            },
        )?;
    }
    // Report SafeGuard findings queued while no teacher was connected.
    for violation in shared_rules.drain_queued_violations() {
        write_packet(
            &writer,
            &AgentPacket::SafetyViolation {
                category_code: violation.category_code,
                matched_rule: violation.matched_rule,
                detail: violation.detail,
                auto_locked: violation.auto_locked,
            },
        )?;
    }

    // 6. Optional background streaming thread. SafeGuard itself is NOT
    // here anymore: the process-wide Always-On scanner (started at agent
    // startup / above on connect) enforces app_lock + sensitive_keywords
    // independently of this session; this thread only refreshes the
    // visible-app list, forwards queued violations and streams.
    let stop_bg = Arc::new(AtomicBool::new(false));
    let bg_handle = if options.enable_background_loop && max_commands.is_none() {
        let stop_flag = Arc::clone(&stop_bg);
        let bg_writer = Arc::clone(&writer);
        let bg_shared = Arc::clone(&shared);
        let bg_rules = Arc::clone(&shared_rules);
        let bg_lock = Arc::clone(&screen_lock);
        let execute_os = options.execute_os_actions;

        thread::Builder::new()
            .name("qlpm-agent-bg".to_string())
            .spawn(move || {
                let mut last_refresh = Instant::now() - Duration::from_secs(5);
                let mut last_stream = Instant::now();

                while !stop_flag.load(Ordering::SeqCst) {
                    let stream_interval_ms = bg_shared
                        .lock()
                        .map(|st| st.stream_cfg.interval_ms)
                        .unwrap_or(DEFAULT_THUMB_INTERVAL_MS);
                    let next_stream_in = Duration::from_millis(u64::from(stream_interval_ms))
                        .saturating_sub(last_stream.elapsed());
                    let next_refresh_in =
                        Duration::from_millis(1200).saturating_sub(last_refresh.elapsed());
                    let sleep_for = next_stream_in
                        .min(next_refresh_in)
                        .min(Duration::from_millis(100))
                        .max(Duration::from_millis(20));
                    thread::sleep(sleep_for);
                    if stop_flag.load(Ordering::SeqCst) {
                        break;
                    }

                    if execute_os && last_refresh.elapsed() >= Duration::from_millis(1200) {
                        last_refresh = Instant::now();
                        let sample = global_process_sampler().latest_or_sample(
                            Duration::from_secs(3),
                            || {
                                let procs = win_os::enumerate_live_processes();
                                let fg = win_os::get_foreground_info();
                                let visible = if procs.is_empty() {
                                    Vec::new()
                                } else {
                                    extract_visible_app_names(&procs)
                                };
                                (fg, visible)
                            },
                        );
                        if !sample.visible_apps.is_empty() || !sample.active_app.is_empty() {
                            if let Ok(mut st) = bg_shared.lock() {
                                if !sample.visible_apps.is_empty() {
                                    st.running_apps = sample.visible_apps;
                                }
                                if !sample.active_app.is_empty() {
                                    st.active_app = sample.active_app;
                                    st.window_title = sample.window_title;
                                }
                            }
                        }
                        // Forward SafeGuard findings as they are queued.
                        // Hàng đợi ghi đầy (đang thu >64 tệp) thì đưa
                        // cảnh báo chưa gửi trở lại hàng đợi, không mất
                        // và không giết luồng nền.
                        let mut pending = bg_rules.drain_queued_violations().into_iter();
                        while let Some(violation) = pending.next() {
                            match bg_writer.write_packet_classified(&AgentPacket::SafetyViolation {
                                category_code: violation.category_code,
                                matched_rule: violation.matched_rule.clone(),
                                detail: violation.detail.clone(),
                                auto_locked: violation.auto_locked,
                            }) {
                                Ok(()) => {}
                                Err(WriteQueueError::Full) => {
                                    let mut rest = vec![violation];
                                    rest.extend(pending);
                                    bg_rules.requeue_violations(rest);
                                    break;
                                }
                                Err(WriteQueueError::Closed(_)) => break,
                            }
                        }
                    }

                    // Periodic JPEG screen stream + Heartbeat
                    let (interval_ms, cfg, app, title, apps) = if let Ok(st) = bg_shared.lock() {
                        (
                            st.stream_cfg.interval_ms,
                            st.stream_cfg.clone(),
                            st.active_app.clone(),
                            st.window_title.clone(),
                            st.running_apps.clone(),
                        )
                    } else {
                        continue;
                    };

                    if last_stream.elapsed() >= Duration::from_millis(u64::from(interval_ms)) {
                        last_stream = Instant::now();
                        let locked_now = bg_lock.is_locked();
                        // Hàng đợi đầy tạm thời (thu >64 tệp đang chiếm
                        // 64 khung): bỏ qua nhịp này, nhịp sau gửi tiếp
                        // heartbeat/ảnh. Chỉ dừng luồng nền khi hàng đợi
                        // đã đóng thật (phiên mất).
                        match send_heartbeat_classified(
                            &bg_writer, &app, &title, locked_now, &apps, execute_os,
                        ) {
                            Ok(()) => {}
                            Err(WriteQueueError::Full) => continue,
                            Err(WriteQueueError::Closed(_)) => break,
                        }
                        match send_screen_jpeg_classified(
                            &bg_writer, &app, locked_now, &cfg, execute_os,
                        ) {
                            Ok(_) | Err(WriteQueueError::Full) => {}
                            Err(WriteQueueError::Closed(_)) => break,
                        }
                    }
                }
            })
            .ok()
    } else {
        None
    };

    cleanup_guard.stop_bg = Some(Arc::clone(&stop_bg));
    cleanup_guard.bg_handle = bg_handle;

    let commands_handled = run_command_loop(
        &mut read_stream,
        &mut recv_session,
        &writer,
        &shared,
        &shared_rules,
        &screen_lock,
        options,
        &derived_subnet,
        &usb_state_path,
        &paths,
        &mut log_lines,
        max_commands,
    )?;

    drop(writer);
    drop(cleanup_guard);

    Ok(AgentSessionResult {
        commands_handled,
        log_lines,
    })
}
