use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn run_command_loop(
    read_stream: &mut TcpStream,
    recv_session: &mut SecureSession,
    writer: &Arc<SessionWriter>,
    shared: &Arc<Mutex<SharedSessionState>>,
    shared_rules: &Arc<SharedRulesState>,
    screen_lock: &Arc<ScreenLockController>,
    options: &AgentSessionOptions,
    derived_subnet: &str,
    usb_state_path: &Path,
    paths: &StudentPaths,
    log_lines: &mut Vec<String>,
    max_commands: Option<usize>,
) -> Result<usize, String> {
    // 7. Command loop: every frame is opened (authenticated + decrypted);
    //    a 30 s silence, EOF, or an unauthentic frame ends the session and
    //    the worker returns to discovery with backoff (C12).
    let mut commands_handled = 0usize;
    // Desired + applied rules live in the process-wide shared state; the
    // default browser lock was already reconciled above on connect, so a
    // teacher packet only performs a real OS transition when it actually
    // changes the effective scope (or retries a failed default apply).
    let mut browser_lock_subnet = derived_subnet.to_string();
    let mut pending_update: Option<crate::self_update::PendingUpdate> = None;

    // Agent (MayTram) khởi động/kết nối lại giữa ca thực hành: khôi
    // phục trạng thái tạm dừng/đã nộp/kết thúc + danh sách ứng dụng
    // đóng băng từ đĩa ngay khi có phiên giáo viên, trước mọi gói
    // lệnh, để giám sát/đóng băng chạy lại đúng trạng thái ca.
    {
        let send_writer = Arc::clone(writer);
        let send: crate::exam_practical::PacketFn =
            Arc::new(move |packet| write_packet_blocking(&send_writer, &packet));
        let violation_writer = Arc::clone(writer);
        let violation_shared = Arc::clone(shared);
        let violation: crate::exam_practical::ViolationFn =
            Arc::new(move |kind_code: u8, detail: String| {
                let Some(session_id) = crate::exam_practical::current_session_id() else {
                    return;
                };
                let (active_app, window_title) = violation_shared
                    .lock()
                    .map(|st| (st.active_app.clone(), st.window_title.clone()))
                    .unwrap_or_default();
                let _ = write_packet(
                    &violation_writer,
                    &AgentPacket::ExamViolation {
                        session_id,
                        kind_code,
                        detail,
                        active_app,
                        window_title,
                    },
                );
            });
        if let Some(session_id) = crate::exam_practical::restore_persisted(
            &paths.desktop,
            paths.archive.join("exam-practical-state.txt"),
            options.execute_os_actions,
            send,
            violation,
        ) {
            push_log(
                log_lines,
                format!(
                    "Đã khôi phục trạng thái thực hành của ca {session_id} sau khi kết nối lại."
                ),
            );
        }
    }

    'command_loop: loop {
        if let Some(limit) = max_commands {
            if commands_handled >= limit {
                break;
            }
        }
        // Forward SafeGuard findings queued since the last packet (the
        // background thread also drains these in live sessions).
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

        let packet = match read_frame(read_stream) {
            Ok(sealed) => match recv_session.open(&sealed) {
                Ok(plaintext) => match TeacherPacket::decode(&plaintext) {
                    Ok(p) => p,
                    Err(e) => {
                        push_log(
                            log_lines,
                            format!("Dừng phiên do gói tin không hợp lệ: {e}"),
                        );
                        break 'command_loop;
                    }
                },
                Err(e) => {
                    push_log(
                        log_lines,
                        format!("Dừng phiên do khung không xác thực được: {e}"),
                    );
                    break 'command_loop;
                }
            },
            Err(e) => {
                push_log(
                    log_lines,
                    format!(
                        "Phiên kết nối đã kết thúc hoặc quá {} giây không nhận khung nào: {e}",
                        SESSION_READ_DEADLINE.as_secs()
                    ),
                );
                break 'command_loop;
            }
        };

        match packet {
            TeacherPacket::UpdateBegin {
                request_id,
                version,
                total_size,
                sha256_hex,
                signature,
                mode,
                apply_after_unix,
            } => {
                let dir = crate::self_update::update_dir(options.workdir_override.as_deref());
                let (state, percent, message) = match crate::self_update::PendingUpdate::begin(
                    dir,
                    Some(options.update_public_key.as_str()),
                    request_id,
                    version.clone(),
                    total_size,
                    sha256_hex,
                    signature,
                    mode,
                    apply_after_unix,
                ) {
                    Ok(p) => {
                        pending_update = Some(p);
                        (
                            qlpm_common::update::UPDATE_STATE_DOWNLOADING,
                            0,
                            format!("Bắt đầu tải bản {version}"),
                        )
                    }
                    Err(e) => (qlpm_common::update::UPDATE_STATE_FAILED, 0, e),
                };
                write_packet(
                    &writer,
                    &AgentPacket::UpdateStatus {
                        request_id,
                        state,
                        percent,
                        version,
                        message: message.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!("[#{request_id}] UpdateBegin -> {message}"),
                );
                commands_handled += 1;
            }
            TeacherPacket::UpdateChunk {
                request_id,
                offset,
                data,
            } => {
                if let Some(p) = pending_update
                    .as_mut()
                    .filter(|p| p.request_id == request_id)
                {
                    match p.chunk(offset, &data) {
                        Ok(percent) => {
                            let version = p.version.clone();
                            write_packet(
                                &writer,
                                &AgentPacket::UpdateStatus {
                                    request_id,
                                    state: qlpm_common::update::UPDATE_STATE_DOWNLOADING,
                                    percent,
                                    version,
                                    message: format!("Đang tải {percent}%"),
                                },
                            )?;
                        }
                        Err(e) => {
                            let version = p.version.clone();
                            write_packet(
                                &writer,
                                &AgentPacket::UpdateStatus {
                                    request_id,
                                    state: qlpm_common::update::UPDATE_STATE_FAILED,
                                    percent: 0,
                                    version,
                                    message: e,
                                },
                            )?;
                            pending_update = None;
                        }
                    }
                }
                commands_handled += 1;
            }
            TeacherPacket::UpdateCommit { request_id } => {
                let (state, percent, version, message) =
                    match pending_update.take().filter(|p| p.request_id == request_id) {
                        Some(p) => {
                            let version = p.version.clone();
                            match p.commit() {
                                Ok(msg) => {
                                    (qlpm_common::update::UPDATE_STATE_STAGED, 100, version, msg)
                                }
                                Err(e) => (qlpm_common::update::UPDATE_STATE_FAILED, 0, version, e),
                            }
                        }
                        None => (
                            qlpm_common::update::UPDATE_STATE_FAILED,
                            0,
                            String::new(),
                            "Không có gói cập nhật đang tải".into(),
                        ),
                    };
                write_packet(
                    &writer,
                    &AgentPacket::UpdateStatus {
                        request_id,
                        state,
                        percent,
                        version,
                        message: message.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!("[#{request_id}] UpdateCommit -> {message}"),
                );
                commands_handled += 1;
            }
            TeacherPacket::UpdateCancel { request_id } => {
                if let Some(p) = pending_update.take().filter(|p| p.request_id == request_id) {
                    p.cancel();
                }
                write_packet(
                    &writer,
                    &AgentPacket::UpdateStatus {
                        request_id,
                        state: qlpm_common::update::UPDATE_STATE_CANCELLED,
                        percent: 0,
                        version: String::new(),
                        message: "Đã hủy cập nhật".into(),
                    },
                )?;
                commands_handled += 1;
            }
            TeacherPacket::ExamStart {
                request_id,
                session_id,
                student_name,
                class_name,
                remaining_secs,
                show_score,
                payload,
            } => {
                // Bài niêm phong chưa gửi của đúng ca này đi trước, để
                // máy giáo viên chốt bản mới nhất khi mất mạng/khởi động lại.
                let seq_counter = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(1),
                ));
                if let Some((sealed_session, answers, submitted, focus)) =
                    crate::exam_ui::pending_sealed()
                {
                    if sealed_session == session_id && !answers.is_empty() {
                        let seq = seq_counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        // Bài niêm phong là gói quan trọng: hàng đợi đầy
                        // thì chờ có hạn, không rớt bài lý thuyết.
                        let _ = write_packet_blocking(
                            &writer,
                            &AgentPacket::ExamAnswer {
                                session_id: session_id.clone(),
                                seq,
                                answers,
                                submitted,
                                focus_warnings: focus,
                            },
                        );
                    }
                }
                let send_writer = Arc::clone(&writer);
                let send_session = session_id.clone();
                let send_seq = Arc::clone(&seq_counter);
                let send: Arc<dyn Fn(String, bool, u32) + Send + Sync> =
                    Arc::new(move |answers: String, submitted: bool, focus: u32| {
                        let seq = send_seq.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let _ = write_packet_blocking(
                            &send_writer,
                            &AgentPacket::ExamAnswer {
                                session_id: send_session.clone(),
                                seq,
                                answers,
                                submitted,
                                focus_warnings: focus,
                            },
                        );
                    });
                let violation_writer = Arc::clone(&writer);
                let violation_session = session_id.clone();
                let violation_shared = Arc::clone(shared);
                let violation_send: crate::exam_ui::ViolationFn =
                    Arc::new(move |kind_code: u8, detail: String| {
                        // Bằng chứng kèm theo: ứng dụng/cửa sổ đang mở
                        // trên máy học sinh tại thời điểm vi phạm.
                        let (active_app, window_title) = violation_shared
                            .lock()
                            .map(|st| (st.active_app.clone(), st.window_title.clone()))
                            .unwrap_or_default();
                        let _ = write_packet(
                            &violation_writer,
                            &AgentPacket::ExamViolation {
                                session_id: violation_session.clone(),
                                kind_code,
                                detail,
                                active_app,
                                window_title,
                            },
                        );
                    });
                if options.execute_os_actions {
                    crate::exam_ui::start_exam(
                        session_id,
                        student_name,
                        class_name,
                        remaining_secs,
                        show_score,
                        payload,
                        send,
                        violation_send,
                    );
                }
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok: true,
                        summary: "Đã mở bài kiểm tra trên máy học sinh".to_string(),
                    },
                )?;
                commands_handled += 1;
            }
            TeacherPacket::ExamControl {
                request_id,
                session_id,
                action,
                remaining_secs,
                message,
            } => {
                // Ánh xạ lệnh máy giáo viên sang hằng giao diện học sinh:
                // 1 gia hạn, 2 thu bài, 3 kết thúc/đóng, 4 tạm dừng ca,
                // 5 tiếp tục ca, 6 đóng để chuyển máy, 7 mở lại bài.
                let ui_action = match action {
                    1 => crate::exam_ui::ACTION_EXTEND_TIME,
                    2 => crate::exam_ui::ACTION_FORCE_SUBMIT,
                    3 | 6 => crate::exam_ui::ACTION_CLOSE,
                    4 => crate::exam_ui::ACTION_PAUSE,
                    5 => crate::exam_ui::ACTION_RESUME,
                    7 => crate::exam_ui::ACTION_REOPEN,
                    other => other,
                };
                if options.execute_os_actions {
                    crate::exam_ui::control_exam(ui_action, remaining_secs, message);
                }
                // Đồng bộ phần thực hành theo cùng lệnh ca, kể cả khi
                // giáo viên chỉ gửi lệnh lý thuyết (kết nối lại lúc ca
                // đang tạm dừng, thu bài, mở lại bài): tạm dừng đóng
                // băng, tiếp tục/mở lại giữ đúng trạng thái đã nộp/tạm
                // dừng trong exam_practical. Lệnh thực hành riêng gửi
                // kèm sau đó là idempotent.
                match action {
                    2 => crate::exam_practical::freeze_for_submit(&session_id),
                    4 => {
                        let _ = crate::exam_practical::control_for_session(&session_id, 3, "");
                    }
                    5 => {
                        let _ = crate::exam_practical::control_for_session(&session_id, 4, "");
                    }
                    7 => {
                        let _ = crate::exam_practical::control_for_session(&session_id, 5, "");
                    }
                    _ => {}
                }
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok: true,
                        summary: "Đã áp dụng lệnh điều khiển ca kiểm tra".to_string(),
                    },
                )?;
                commands_handled += 1;
            }
            TeacherPacket::ExamReceipt {
                seq,
                submitted,
                message,
                ..
            } => {
                crate::exam_ui::receipt(seq, submitted, message);
                if submitted {
                    crate::exam_ui::clear_sealed();
                }
                commands_handled += 1;
            }
            TeacherPacket::ExamLobby {
                request_id,
                session_id,
                action,
                payload,
                message,
            } => {
                // Phòng chờ kiểu B: hiện danh sách lớp chọn tên/xác
                // nhận danh tính; học sinh bấm xác nhận thì gửi
                // ExamLobbyClaim, máy giáo viên khóa trùng và trả
                // xác nhận/từ chối qua gói ExamLobby tiếp theo.
                let claim_writer = Arc::clone(&writer);
                let claim_session = session_id.clone();
                let claim_send: crate::exam_ui::LobbyClaimFn =
                    Arc::new(move |student_id: String| {
                        let _ = write_packet_blocking(
                            &claim_writer,
                            &AgentPacket::ExamLobbyClaim {
                                session_id: claim_session.clone(),
                                student_id,
                            },
                        );
                    });
                if options.execute_os_actions {
                    crate::exam_ui::lobby_exam(
                        action,
                        session_id,
                        payload,
                        message,
                        claim_send,
                    );
                }
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok: true,
                        summary: "Đã cập nhật phòng chờ ca kiểm tra".to_string(),
                    },
                )?;
                commands_handled += 1;
            }
            TeacherPacket::ExamProbe { probe_id, .. } => {
                // Dò sẵn sàng đợt 2: báo phiên bản, đề/ảnh đang giữ,
                // WebView2, đồng hồ máy, danh tính và trạng thái khóa.
                let (exam_active, session_id, payload_images, payload_image_bytes, webview_ok) =
                    crate::exam_ui::probe_info();
                let (usb_locked, _usb_error) =
                    usb_lock::current_status(usb_state_path, options.execute_os_actions);
                write_packet(
                    &writer,
                    &AgentPacket::ExamReadiness {
                        probe_id,
                        agent_version: env!("CARGO_PKG_VERSION").to_string(),
                        exam_active,
                        session_id,
                        payload_images,
                        payload_image_bytes,
                        webview_ok,
                        clock_unix: std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_secs() as i64)
                            .unwrap_or(0),
                        user_name: win_os::detect_student_name(),
                        hostname: win_os::detect_machine_id(),
                        internet_locked: shared_rules.desired_rules().internet_lock,
                        usb_locked,
                        screen_locked: screen_lock.is_locked(),
                    },
                )?;
                commands_handled += 1;
            }
            TeacherPacket::ExamPracticalStart {
                request_id,
                session_id,
                config_text,
                folder_name,
                ..
            } => {
                let send_writer = Arc::clone(&writer);
                let send: crate::exam_practical::PacketFn =
                    Arc::new(move |packet| write_packet_blocking(&send_writer, &packet));
                let violation_writer = Arc::clone(&writer);
                let violation_session = session_id.clone();
                let violation_shared = Arc::clone(shared);
                let violation: crate::exam_practical::ViolationFn =
                    Arc::new(move |kind_code: u8, detail: String| {
                        let (active_app, window_title) = violation_shared
                            .lock()
                            .map(|st| (st.active_app.clone(), st.window_title.clone()))
                            .unwrap_or_default();
                        let _ = write_packet(
                            &violation_writer,
                            &AgentPacket::ExamViolation {
                                session_id: violation_session.clone(),
                                kind_code,
                                detail,
                                active_app,
                                window_title,
                            },
                        );
                    });
                let state_path = paths.archive.join("exam-practical-state.txt");
                let start_session = session_id.clone();
                let (ok, summary) = match crate::exam_practical::start(
                    &paths.desktop,
                    state_path,
                    session_id,
                    config_text,
                    folder_name,
                    options.execute_os_actions,
                    send,
                    violation,
                ) {
                    Ok(summary) => {
                        // Áp dụng khóa Internet/USB theo cấu hình ca ngay
                        // trên máy học sinh, không chỉ chờ gói khóa riêng.
                        // Ca đã kết thúc (gói bắt đầu gửi lại khi kết nối
                        // lại) thì không khóa lại: hoàn nguyên thuộc về
                        // lệnh của giáo viên theo lease.
                        let mut notes = vec![summary];
                        if crate::exam_practical::is_active_for(&start_session) {
                            if let Some(config) = crate::exam_practical::config() {
                                if config.lock_internet {
                                    shared_rules.set_desired_internet_lock(true);
                                    let (lock_ok, detail) = shared_rules
                                        .reconcile_desired_browser_lock(
                                            &browser_lock_subnet,
                                            options.execute_os_actions,
                                            true,
                                        );
                                    notes.push(format!(
                                        "Khóa Internet: {} ({detail})",
                                        if lock_ok {
                                            "đã áp dụng"
                                        } else {
                                            "chưa đạt"
                                        }
                                    ));
                                }
                                if config.lock_usb {
                                    let outcome = usb_lock::apply_usb_lock(
                                        &usb_state_path,
                                        true,
                                        options.execute_os_actions,
                                    );
                                    let _ = write_packet(
                                        &writer,
                                        &AgentPacket::UsbLockStatus {
                                            locked: outcome.locked,
                                            error: outcome.error.clone(),
                                        },
                                    );
                                    notes.push(format!(
                                        "Khóa USB: {} ({})",
                                        if outcome.ok {
                                            "đã áp dụng"
                                        } else {
                                            "chưa đạt"
                                        },
                                        outcome.summary
                                    ));
                                }
                            }
                        }
                        (true, notes.join("; "))
                    }
                    Err(e) => (false, e),
                };
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok,
                        summary,
                    },
                )?;
                commands_handled += 1;
            }
            TeacherPacket::ExamPracticalFileChunk {
                request_id,
                session_id,
                transfer_id,
                relative_path,
                offset,
                total_size,
                sha256_hex,
                data,
            } => {
                match crate::exam_practical::receive_chunk(
                    &session_id,
                    &transfer_id,
                    &relative_path,
                    offset,
                    total_size,
                    &sha256_hex,
                    &data,
                ) {
                    Ok(Some(summary)) => {
                        write_packet(
                            &writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: true,
                                summary,
                            },
                        )?;
                    }
                    Ok(None) => {}
                    Err(e) => {
                        write_packet(
                            &writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: false,
                                summary: e,
                            },
                        )?;
                    }
                }
                commands_handled += 1;
            }
            TeacherPacket::ExamPracticalControl {
                request_id,
                session_id,
                action,
                payload,
                ..
            } => {
                let result =
                    crate::exam_practical::control_for_session(&session_id, action, &payload);
                let (ok, mut summary) = match result {
                    Ok(summary) => (true, summary),
                    Err(e) => (false, e),
                };
                // Kết thúc ca KHÔNG tự mở khóa Internet/USB tại agent:
                // giáo viên giữ lease chụp trước ca và gửi lệnh hoàn
                // nguyên (SetRules/SetUsbLock) ngay sau lệnh kết thúc,
                // chỉ hoàn nguyên phần ca thi đã áp dụng và giao diện
                // giáo viên cập nhật theo chính lệnh đó. Agent tự mở
                // khóa ở đây sẽ làm lệch trạng thái giáo viên đang hiện
                // và có thể mở khóa đã có từ trước ca.
                if action == 2 && ok {
                    summary.push_str(
                        "; khóa Internet/USB/ứng dụng chờ lệnh hoàn nguyên của giáo viên theo trạng thái trước ca",
                    );
                }
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok,
                        summary,
                    },
                )?;
                commands_handled += 1;
            }
            TeacherPacket::Challenge { .. }
            | TeacherPacket::Welcome { .. }
            | TeacherPacket::PairingResult { .. } => {
                push_log(
                    log_lines,
                    "Bỏ qua gói Challenge/Welcome/PairingResult bất ngờ giữa phiên.".to_string(),
                );
            }

            TeacherPacket::SetTeacherPasswordHash {
                request_id,
                password_hash,
            } => {
                // Giáo viên vừa đặt lại mật khẩu: áp dụng hash mới ngay
                // cho mở khóa khẩn cấp/chiếu màn hình trong bộ nhớ. Agent
                // chạy bằng tài khoản học sinh, agent_secret.conf chỉ đọc
                // nên không ghi đè bền vững được (ghi vào thư mục học
                // sinh sửa được sẽ thành lỗ hổng tự đổi mật khẩu); sau
                // khởi động lại/gỡ cài đặt vẫn là hash cũ cho tới khi
                // ghép nối/cài lại. Wire decode đã chặn hash yếu/rác,
                // kiểm tra lại tại đây cho chắc (fail-closed).
                let (ok, summary) =
                    if qlpm_common::password::is_current_password_hash(&password_hash) {
                        screen_lock.configure(&password_hash, options.execute_os_actions);
                        (
                            true,
                            "Đã áp dụng mật khẩu giáo viên mới cho mở khóa khẩn cấp trên máy này"
                                .to_string(),
                        )
                    } else {
                        (
                            false,
                            "Từ chối hash mật khẩu giáo viên không hợp lệ; giữ nguyên mật khẩu cũ"
                                .to_string(),
                        )
                    };
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!("[#{request_id}] SetTeacherPasswordHash -> {summary}"),
                );
                commands_handled += 1;
            }

            TeacherPacket::RequestThumb { request_id } => {
                let (app, cfg) = {
                    let st = shared.lock().unwrap_or_else(|e| e.into_inner());
                    (st.active_app.clone(), st.stream_cfg.clone())
                };
                let bytes = send_screen_jpeg(
                    &writer,
                    &app,
                    screen_lock.is_locked(),
                    &cfg,
                    options.execute_os_actions,
                )?;
                let summary = format!(
                    "Đã chụp và gửi ảnh màn hình {}x{} JPEG ({bytes} bytes)",
                    cfg.width, cfg.height
                );
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok: true,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!("[#{request_id}] RequestThumb -> {summary}"),
                );
                commands_handled += 1;
            }

            TeacherPacket::SetStreamMode {
                request_id,
                hd,
                width,
                height,
                interval_ms,
                quality,
            } => {
                let new_cfg = StreamConfig {
                    hd,
                    width: width.clamp(160, 1920),
                    height: height.clamp(90, 1080),
                    interval_ms: interval_ms.clamp(80, 10_000),
                    quality: quality.clamp(30, 95),
                };
                let app = {
                    let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                    st.stream_cfg = new_cfg.clone();
                    st.active_app.clone()
                };
                let bytes = send_screen_jpeg(
                    &writer,
                    &app,
                    screen_lock.is_locked(),
                    &new_cfg,
                    options.execute_os_actions,
                )?;
                let mode_label = if new_cfg.hd { "HD" } else { "Thumb" };
                let summary = format!(
                    "Đã chuyển chế độ ảnh sang {mode_label} {}x{} (q={}, {}ms, {bytes} bytes)",
                    new_cfg.width, new_cfg.height, new_cfg.quality, new_cfg.interval_ms
                );
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok: true,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!("[#{request_id}] SetStreamMode -> {summary}"),
                );
                commands_handled += 1;
            }

            TeacherPacket::RequestCheckIn { request_id, prompt } => {
                // Điểm danh native Win32 (classroom_ui), không PowerShell,
                // không chặn command loop. Giáo viên chủ động yêu cầu nên
                // cửa sổ hiện cả khi màn hình đang khóa (timer đưa lên trước).
                let (ok, summary) = match classroom_ui::request_checkin(
                    &prompt,
                    submit_checkin(&writer, &shared, &shared_rules),
                    event_sender(&writer),
                    options.execute_os_actions,
                ) {
                    Ok(summary) => (true, summary),
                    Err(err) => (false, err),
                };
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!("[#{request_id}] RequestCheckIn -> {summary}"),
                );
                commands_handled += 1;
            }

            TeacherPacket::CancelCheckIn { request_id } => {
                let (ok, summary) = match classroom_ui::cancel_checkin(options.execute_os_actions) {
                    Ok(summary) => (true, summary),
                    Err(err) => (false, err),
                };
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!("[#{request_id}] CancelCheckIn -> {summary}"),
                );
                commands_handled += 1;
            }

            TeacherPacket::RemoteInput {
                request_id,
                kind,
                x,
                y,
                button,
                wheel,
                key_code,
                modifiers,
                text,
            } => {
                // Move không ack (request_id=0) để tránh ngập; down/up/wheel/
                // key/text ack khi có request_id. Đang khóa màn hình: từ chối
                // mọi thao tác, ack nêu rõ lý do (move chỉ ghi log).
                let (ok, summary) = match remote_input::plan_remote_input(
                    kind, x, y, button, wheel, key_code, modifiers, &text,
                ) {
                    Err(err) => (false, err),
                    Ok(plan) => {
                        // Xét desired HOẶC actual, chụp một lần:
                        // SafeGuard/giáo viên vừa khóa (desired
                        // bật đồng bộ) mà overlay chưa kịp hiện
                        // (is_locked còn false) thì gói này vẫn
                        // phải bị từ chối, không chui qua
                        // SendInput xuống ứng dụng bên dưới.
                        let screen_locked = remote_input::screen_locked_for_remote(
                            screen_lock.desired_locked(),
                            screen_lock.is_locked(),
                        );
                        if screen_locked || options.execute_os_actions {
                            match remote_input::execute_remote_input_checked(&plan, || {
                                remote_input::screen_locked_for_remote(
                                    screen_lock.desired_locked(),
                                    screen_lock.is_locked(),
                                )
                            }) {
                                Ok(summary) => (true, summary),
                                Err(err) => (false, err),
                            }
                        } else {
                            (true, format!("{} (chế độ mô phỏng)", plan.summary()))
                        }
                    }
                };
                if remote_input::ack_needed(kind, request_id) {
                    write_packet(
                        &writer,
                        &AgentPacket::ActionAck {
                            request_id,
                            ok,
                            summary: summary.clone(),
                        },
                    )?;
                }
                push_log(
                    log_lines,
                    format!("[#{request_id}] RemoteInput kind={kind} ok={ok} -> {summary}"),
                );
                commands_handled += 1;
            }

            TeacherPacket::SetBubble {
                request_id,
                enabled,
                locked,
                machine_number,
                chat_enabled,
            } => {
                let (ok, summary) = match classroom_ui::set_bubble(
                    enabled,
                    locked,
                    &machine_number,
                    chat_enabled,
                    event_sender(&writer),
                    options.execute_os_actions,
                ) {
                    Ok(summary) => (true, summary),
                    Err(err) => (false, err),
                };
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok,
                        summary: summary.clone(),
                    },
                )?;
                push_log(log_lines, format!("[#{request_id}] SetBubble -> {summary}"));
                commands_handled += 1;
            }

            TeacherPacket::ShowMessage {
                request_id,
                title,
                text,
            } => {
                let (ok, summary) = match classroom_ui::show_message(
                    &title,
                    &text,
                    event_sender(&writer),
                    options.execute_os_actions,
                ) {
                    Ok(summary) => (true, summary),
                    Err(err) => (false, err),
                };
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!("[#{request_id}] ShowMessage -> {summary}"),
                );
                commands_handled += 1;
            }

            TeacherPacket::LaunchApp {
                request_id,
                program,
                args,
                maximize,
            } => {
                // C8: allowlist validation, absolute existing path, direct
                // ShellExecuteW — no cmd /C start, no shell anywhere.
                let launch_res = actions::validate_launch_request(&program, &args, maximize)
                    .and_then(|spec| {
                        if options.execute_os_actions {
                            let path = actions::resolve_launch_path(&spec)?;
                            win_os::launch_app_direct(&path, &spec.args, spec.maximize)?;
                            Ok((spec.exe_name.clone(), path.display().to_string()))
                        } else {
                            Ok((spec.exe_name.clone(), spec.exe_name.clone()))
                        }
                    });
                match launch_res {
                    Ok((resolved, launched)) => {
                        let (app, title, apps, cfg) = {
                            let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                            if !st
                                .running_apps
                                .iter()
                                .any(|p| p.eq_ignore_ascii_case(&resolved))
                            {
                                st.running_apps.push(resolved.clone());
                            }
                            st.active_app = resolved.clone();
                            st.window_title = format!("{} — {}", resolved, st.student_name);
                            (
                                st.active_app.clone(),
                                st.window_title.clone(),
                                st.running_apps.clone(),
                                st.stream_cfg.clone(),
                            )
                        };
                        send_heartbeat(
                            &writer,
                            &app,
                            &title,
                            screen_lock.is_locked(),
                            &apps,
                            options.execute_os_actions,
                        )?;
                        let _ = send_screen_jpeg(
                            &writer,
                            &app,
                            screen_lock.is_locked(),
                            &cfg,
                            options.execute_os_actions,
                        )?;
                        let summary = format!("Đã mở ứng dụng '{resolved}' ({launched})");
                        write_packet(
                            &writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: true,
                                summary: summary.clone(),
                            },
                        )?;
                        push_log(log_lines, format!("[#{request_id}] LaunchApp -> {summary}"));
                    }
                    Err(err) => {
                        write_packet(
                            &writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: false,
                                summary: err.clone(),
                            },
                        )?;
                        push_log(
                            log_lines,
                            format!("[#{request_id}] LaunchApp FAILED -> {err}"),
                        );
                    }
                }
                commands_handled += 1;
            }

            TeacherPacket::CloseApp {
                request_id,
                process_name,
                force,
            } => {
                // C8: alias or plain .exe name only; protected/MayTram refused;
                // taskkill exit code is checked and reported honestly.
                let alias_resolved = actions::resolve_teaching_app_alias(&process_name);
                if actions::is_explorer_close_target(&alias_resolved) {
                    // File Explorer: chỉ gửi WM_CLOSE tới các cửa sổ
                    // thư mục (CabinetWClass/ExploreWClass) của
                    // explorer.exe thật; TUYỆT ĐỐI không taskkill
                    // explorer.exe/shell (desktop/taskbar giữ nguyên),
                    // bất kể force. Đếm cửa sổ gửi/ còn lại thật.
                    let (ok, summary) = if options.execute_os_actions {
                        let report = win_os::close_explorer_file_windows();
                        (
                            report.remaining == 0,
                            format!(
                                "Đã đóng '{}': {}",
                                alias_resolved,
                                actions::explorer_close_summary(&report)
                            ),
                        )
                    } else {
                        (
                            true,
                            format!(
                                "[Dry-run] Đóng '{alias_resolved}': gửi WM_CLOSE tới các cửa sổ thư mục File Explorer (không đóng tiến trình explorer.exe/shell)"
                            ),
                        )
                    };
                    let (app, title, apps) = {
                        let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                        // explorer.exe (shell) vẫn đang chạy: giữ trong
                        // danh sách; chỉ active app rời File Explorer.
                        if actions::is_explorer_close_target(&st.active_app) {
                            st.active_app = st
                                .running_apps
                                .iter()
                                .rev()
                                .find(|p| {
                                    !p.eq_ignore_ascii_case("maytram.exe")
                                        && !actions::is_explorer_close_target(p)
                                })
                                .cloned()
                                .unwrap_or_else(|| "Desktop sạch".to_string());
                            st.window_title = format!("{} — {}", st.active_app, st.student_name);
                        }
                        (
                            st.active_app.clone(),
                            st.window_title.clone(),
                            st.running_apps.clone(),
                        )
                    };
                    send_heartbeat(
                        &writer,
                        &app,
                        &title,
                        screen_lock.is_locked(),
                        &apps,
                        options.execute_os_actions,
                    )?;
                    write_packet(
                        &writer,
                        &AgentPacket::ActionAck {
                            request_id,
                            ok,
                            summary: summary.clone(),
                        },
                    )?;
                    push_log(log_lines, format!("[#{request_id}] CloseApp -> {summary}"));
                    commands_handled += 1;
                    continue 'command_loop;
                }
                let close_res =
                    actions::build_close_app_command(&alias_resolved, force).and_then(|cmd| {
                        if options.execute_os_actions {
                            win_os::run_hidden_command(&cmd[0], &cmd[1..]).map(|_| cmd.join(" "))
                        } else {
                            Ok(cmd.join(" "))
                        }
                    });
                match close_res {
                    Ok(cmd_text) => {
                        let alias_low = alias_resolved.to_ascii_lowercase();
                        let (removed, app, title, apps) = {
                            let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                            let before = st.running_apps.len();
                            st.running_apps
                                .retain(|p| p.to_ascii_lowercase() != alias_low);
                            let removed = before.saturating_sub(st.running_apps.len());
                            if st.active_app.to_ascii_lowercase() == alias_low {
                                st.active_app = st
                                    .running_apps
                                    .iter()
                                    .rev()
                                    .find(|p| {
                                        !p.eq_ignore_ascii_case("maytram.exe")
                                            && !p.eq_ignore_ascii_case("explorer.exe")
                                    })
                                    .cloned()
                                    .unwrap_or_else(|| "Desktop sạch".to_string());
                                st.window_title =
                                    format!("{} — {}", st.active_app, st.student_name);
                            }
                            (
                                removed,
                                st.active_app.clone(),
                                st.window_title.clone(),
                                st.running_apps.clone(),
                            )
                        };
                        send_heartbeat(
                            &writer,
                            &app,
                            &title,
                            screen_lock.is_locked(),
                            &apps,
                            options.execute_os_actions,
                        )?;
                        let summary = format!(
                            "Đã đóng '{alias_resolved}' (gỡ {removed} mục đang chạy; lệnh: {cmd_text})"
                        );
                        write_packet(
                            &writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: true,
                                summary: summary.clone(),
                            },
                        )?;
                        push_log(log_lines, format!("[#{request_id}] CloseApp -> {summary}"));
                    }
                    Err(err) => {
                        write_packet(
                            &writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: false,
                                summary: err.clone(),
                            },
                        )?;
                        push_log(
                            log_lines,
                            format!("[#{request_id}] CloseApp FAILED -> {err}"),
                        );
                    }
                }
                commands_handled += 1;
            }

            TeacherPacket::CloseAllStudentApps {
                request_id,
                extra_preserve,
                force,
            } => {
                let candidates: Vec<actions::CloseCandidate> = if options.execute_os_actions {
                    let live = win_os::enumerate_live_processes();
                    if live.is_empty() {
                        shared
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .running_apps
                            .iter()
                            .map(|name| actions::CloseCandidate {
                                pid: None,
                                exe_name: name.clone(),
                                exe_path: String::new(),
                            })
                            .collect()
                    } else {
                        live.into_iter()
                            .filter(|p| !p.window_title.trim().is_empty())
                            .map(|p| actions::CloseCandidate {
                                pid: Some(p.pid),
                                exe_name: p.exe_name,
                                exe_path: p.exe_path,
                            })
                            .collect()
                    }
                } else {
                    shared
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .running_apps
                        .iter()
                        .map(|name| actions::CloseCandidate {
                            pid: None,
                            exe_name: name.clone(),
                            exe_path: String::new(),
                        })
                        .collect()
                };

                let plan =
                    actions::plan_close_all_student_apps_at(&candidates, &extra_preserve, force);
                let closed_count = plan.processes_to_close.len();

                let mut close_failures: Vec<String> = Vec::new();
                if options.execute_os_actions {
                    for cmd in &plan.commands {
                        // Phòng thủ tầng thực thi: không bao giờ chạy
                        // lệnh chạm own PID / tên exe đang chạy, kể cả
                        // khi kế hoạch có lỗi.
                        if actions::command_targets_own_process(
                            cmd,
                            Some(std::process::id()),
                            actions::own_exe_name().as_deref(),
                        ) {
                            close_failures.push(
                                "đã chặn một lệnh đóng chạm chính MayTram đang chạy".to_string(),
                            );
                            continue;
                        }
                        if let Err(e) = win_os::run_hidden_command(&cmd[0], &cmd[1..]) {
                            // taskkill 128 = process already gone: not a failure.
                            if !e.contains("128") {
                                close_failures.push(e);
                            }
                        }
                    }
                }

                // Cửa sổ thư mục File Explorer: explorer.exe (shell)
                // được giữ trong kế hoạch, nhưng cửa sổ thư mục học
                // sinh mở phải đóng bằng WM_CLOSE từng cửa sổ — trừ
                // khi giáo viên yêu cầu giữ File Explorer qua
                // extra_preserve. Không bao giờ giết shell.
                let explorer_report = if options.execute_os_actions
                    && !actions::explorer_preserved(&extra_preserve)
                {
                    Some(win_os::close_explorer_file_windows())
                } else {
                    None
                };

                let (app, title, apps, cfg) = {
                    let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                    st.running_apps = if plan.preserved_processes.is_empty() {
                        vec!["MayTram.exe".to_string(), "explorer.exe".to_string()]
                    } else {
                        plan.preserved_processes
                    };
                    st.active_app = "Desktop sạch".to_string();
                    st.window_title = format!("Desktop sạch — {}", st.student_name);
                    (
                        st.active_app.clone(),
                        st.window_title.clone(),
                        st.running_apps.clone(),
                        st.stream_cfg.clone(),
                    )
                };

                send_heartbeat(
                    &writer,
                    &app,
                    &title,
                    screen_lock.is_locked(),
                    &apps,
                    options.execute_os_actions,
                )?;
                let _ = send_screen_jpeg(
                    &writer,
                    &app,
                    screen_lock.is_locked(),
                    &cfg,
                    options.execute_os_actions,
                )?;

                let explorer_remaining = explorer_report.map_or(0, |report| report.remaining);
                let mut summary = if close_failures.is_empty() {
                    format!(
                        "Đã đóng {} ứng dụng học sinh, giữ lại {} tiến trình hệ thống ({})",
                        closed_count,
                        apps.len(),
                        apps.join(", ")
                    )
                } else {
                    format!(
                        "Đóng ứng dụng học sinh một phần: {} lệnh, {} lỗi: {}",
                        closed_count,
                        close_failures.len(),
                        close_failures.join("; ")
                    )
                };
                if let Some(report) = &explorer_report {
                    summary.push_str("; ");
                    summary.push_str(&actions::explorer_close_summary(report));
                }
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok: close_failures.is_empty() && explorer_remaining == 0,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!("[#{request_id}] CloseAllStudentApps -> {summary}"),
                );
                commands_handled += 1;
            }

            TeacherPacket::ClearDesktop {
                request_id,
                archive_first,
                preserve_shortcuts,
            } => {
                let mut opts = ClearDesktopOptions::default();
                opts.archive_first = archive_first;
                opts.preserve_shortcuts = preserve_shortcuts;

                let archive_dir = if paths.is_override {
                    paths.archive.clone()
                } else {
                    paths
                        .archive
                        .join(format!("clear_{}", win_os::current_unix_secs()))
                };

                match actions::clear_desktop(&paths.desktop, &archive_dir, &opts) {
                    Ok(report) => {
                        let summary = format!(
                            "Đã dọn Desktop: cleaned_count={}, preserved_count={}",
                            report.cleaned_count, report.preserved_count
                        );
                        write_packet(
                            &writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: true,
                                summary: summary.clone(),
                            },
                        )?;
                        push_log(
                            log_lines,
                            format!("[#{request_id}] ClearDesktop -> {summary}"),
                        );
                    }
                    Err(err) => {
                        write_packet(
                            &writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: false,
                                summary: err.clone(),
                            },
                        )?;
                        push_log(
                            log_lines,
                            format!("[#{request_id}] ClearDesktop FAILED -> {err}"),
                        );
                    }
                }
                commands_handled += 1;
            }

            TeacherPacket::PushFile {
                request_id,
                dest_subdir,
                filename,
                data,
                open_mode,
                open_subdir,
            } => {
                // Bảo đảm Desktop\BaiTap + Desktop\NopBai tồn tại, kiểm
                // tra thư mục đích không thoát gốc cho phép qua
                // symlink/junction, rồi lưu tệp (thư mục con lồng nhau
                // khi gửi cả thư mục). Sau khi lưu, theo open_mode của
                // giáo viên: none = chỉ lưu lặng lẽ; folder = mở thư mục
                // chứa chọn sẵn tệp (gói cuối của gửi thư mục mở thư mục
                // gốc trong open_subdir); file = mở chính tệp bằng ứng
                // dụng mặc định. Lỗi mở ghi vào ack, không coi gửi thất
                // bại khi tệp đã lưu. Ack ghi đường dẫn đầy đủ.
                let res = win_os::ensure_student_folders(&paths).and_then(|()| {
                    let dest_dir = resolve_student_folder(&paths, &dest_subdir)?;
                    let root = student_folder_root(&paths, &dest_subdir);
                    actions::ensure_dir_under(&root, &dest_dir)?;
                    actions::receive_teacher_file(&dest_dir, &filename, &data)
                });
                match res {
                    Ok(saved_path) => {
                        let mut notes: Vec<String> = Vec::new();
                        // Gói cuối của một lần gửi cả thư mục: open_subdir
                        // trỏ thư mục gốc đã gửi, khác thư mục chứa tệp cuối.
                        let folder_root = if open_subdir.trim().is_empty() {
                            None
                        } else {
                            Some(open_subdir.trim().to_string())
                        };
                        if options.execute_os_actions {
                            win_os::notify_explorer_changed(&paths.desktop);
                            win_os::notify_explorer_changed(&paths.baitap);
                            win_os::notify_explorer_changed(&paths.nopbai);
                            win_os::notify_explorer_changed(&saved_path);
                            if open_mode == PUSH_OPEN_NONE {
                                notes.push("chỉ lưu, không mở".to_string());
                            } else if screen_lock.is_locked() {
                                notes.push(
                                    "màn hình đang khóa nên chưa mở thư mục/tệp và chưa hiện thông báo"
                                        .to_string(),
                                );
                            } else {
                                let mut opened_file = false;
                                match open_mode {
                                    PUSH_OPEN_FILE => {
                                        match win_os::open_file_default(&saved_path) {
                                            Ok(msg) => {
                                                opened_file = true;
                                                notes.push(msg);
                                            }
                                            Err(err) => notes.push(err),
                                        }
                                    }
                                    PUSH_OPEN_FOLDER => {
                                        let open_res = match &folder_root {
                                            Some(sub) => resolve_student_folder(&paths, sub)
                                                .and_then(|dir| {
                                                    let root = student_folder_root(&paths, sub);
                                                    actions::ensure_dir_under(&root, &dir)?;
                                                    win_os::open_folder(&dir)
                                                }),
                                            None => win_os::open_folder_select_file(&saved_path),
                                        };
                                        match open_res {
                                            Ok(msg) => notes.push(msg),
                                            Err(err) => notes.push(err),
                                        }
                                    }
                                    _ => {}
                                }
                                // Thông báo cho học sinh, trừ khi tệp đã mở
                                // thẳng bằng ứng dụng mặc định (hộp thông
                                // báo sẽ che ứng dụng vừa mở). Mở tệp lỗi
                                // thì vẫn thông báo để học sinh biết tệp
                                // đã tới.
                                if !opened_file {
                                    let notice = match &folder_root {
                                        Some(sub) => {
                                            let root_name = sub
                                                .rsplit('/')
                                                .next()
                                                .unwrap_or(sub.as_str());
                                            format!(
                                                "Giáo viên vừa gửi thư mục '{}' vào Desktop\\BaiTap\\{}. Em mở thư mục để làm bài, làm xong đặt file vào Desktop\\NopBai ({}) để giáo viên thu bài.",
                                                root_name,
                                                root_name,
                                                paths.nopbai.display()
                                            )
                                        }
                                        None => format!(
                                            "Giáo viên vừa gửi tệp '{}' vào {}. Em mở tệp để làm bài, làm xong đặt file vào Desktop\\NopBai ({}) để giáo viên thu bài.",
                                            filename,
                                            saved_path.display(),
                                            paths.nopbai.display()
                                        ),
                                    };
                                    if let Err(err) = classroom_ui::show_message(
                                        "Bài tập mới từ giáo viên",
                                        &notice,
                                        event_sender(&writer),
                                        true,
                                    ) {
                                        notes.push(format!("chưa hiện được thông báo: {err}"));
                                    }
                                }
                            }
                        } else if open_mode == PUSH_OPEN_NONE {
                            notes.push("chỉ lưu, không mở".to_string());
                        }
                        let summary = format!(
                            "Đã nhận tệp '{}' ({} bytes) vào '{}'{}",
                            filename,
                            data.len(),
                            saved_path.display(),
                            if notes.is_empty() {
                                String::new()
                            } else {
                                format!("; {}", notes.join("; "))
                            }
                        );
                        write_packet(
                            &writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: true,
                                summary: summary.clone(),
                            },
                        )?;
                        push_log(log_lines, format!("[#{request_id}] PushFile -> {summary}"));
                    }
                    Err(err) => {
                        write_packet(
                            &writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: false,
                                summary: err.clone(),
                            },
                        )?;
                        push_log(
                            log_lines,
                            format!("[#{request_id}] PushFile FAILED -> {err}"),
                        );
                    }
                }
                commands_handled += 1;
            }

            TeacherPacket::CollectFiles {
                request_id,
                source_dir,
                max_bytes,
            } => {
                // Bảo đảm Desktop\NopBai (và BaiTap) tồn tại trước khi thu.
                let res = win_os::ensure_student_folders(&paths).and_then(|()| {
                    resolve_student_folder(&paths, &source_dir).and_then(|src_path| {
                        actions::collect_student_files(&src_path, max_bytes)
                            .map(|report| (src_path, report))
                    })
                });
                match res {
                    Ok((src_path, report)) if report.files.is_empty() => {
                        // 0 tệp: ack ok=false cảnh báo rõ, đồng thời nhắc học
                        // sinh đặt file vào Desktop\NopBai.
                        let is_nopbai = src_path == paths.nopbai;
                        // Chỉ còn file khóa: chưa có file chính để thu,
                        // cảnh báo rõ ứng dụng đang mở thay vì chỉ nói
                        // thư mục trống.
                        let lock_warning = office_lock_warning(&report.lock_files);
                        let mut summary = if is_nopbai {
                            format!(
                                "Học sinh chưa đặt file vào Desktop\\NopBai (thư mục '{}' đang trống) — chưa thu được tệp nào",
                                src_path.display()
                            )
                        } else {
                            format!(
                                "Thư mục thu bài '{}' đang trống — chưa thu được tệp nào",
                                src_path.display()
                            )
                        };
                        if let Some(warning) = &lock_warning {
                            summary.push_str(&format!(". {warning}"));
                        }
                        if options.execute_os_actions && !screen_lock.is_locked() {
                            win_os::notify_explorer_changed(&paths.nopbai);
                            let mut notice = if is_nopbai {
                                format!(
                                    "Giáo viên đang thu bài nhưng thư mục Desktop\\NopBai ({}) đang trống.                                      Em đặt file bài làm vào thư mục đó rồi báo giáo viên thu lại nhé.",
                                    paths.nopbai.display()
                                )
                            } else {
                                format!(
                                    "Giáo viên đang thu bài nhưng thư mục {} đang trống.                                      Em đặt file bài làm vào đó rồi báo giáo viên thu lại nhé.",
                                    src_path.display()
                                )
                            };
                            if lock_warning.is_some() {
                                notice.push_str(" Nếu em đang mở Word/Excel/PowerPoint/LibreOffice, hãy lưu file và đóng ứng dụng rồi báo giáo viên thu lại nhé.");
                            }
                            let _ = classroom_ui::show_message(
                                "Giáo viên đang thu bài",
                                &notice,
                                event_sender(&writer),
                                true,
                            );
                        }
                        write_packet(
                            &writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: false,
                                summary: summary.clone(),
                            },
                        )?;
                        push_log(
                            log_lines,
                            format!("[#{request_id}] CollectFiles EMPTY -> {summary}"),
                        );
                    }
                    Ok((src_path, mut report)) => {
                        report.files.sort_by(|a, b| a.0.cmp(&b.0));
                        let mut sent_files = 0usize;
                        let mut sent_bytes = 0u64;
                        let mut problems: Vec<String> = Vec::new();
                        if report.skipped_link_count > 0 {
                            problems.push(format!(
                                "bỏ qua {} liên kết/junction trong thư mục thu bài (không thu theo liên kết)",
                                report.skipped_link_count
                            ));
                        }

                        // Fail-closed: không canonicalize được gốc
                        // thu bài thì không gửi tệp nào, ack báo rõ.
                        let canon_src = match fs::canonicalize(&src_path) {
                            Ok(canon) => Some(canon),
                            Err(e) => {
                                problems.push(format!(
                                    "không xác định được thư mục thu bài '{}' nên không thu tệp nào (fail-closed): {e}",
                                    src_path.display()
                                ));
                                None
                            }
                        };
                        let mut send_failed = false;
                        for (file_path, sz) in &report.files {
                            let relative_path = file_path
                                .strip_prefix(&src_path)
                                .unwrap_or(file_path.as_path())
                                .to_string_lossy()
                                .replace('\\', "/");
                            // Tệp quá lớn cho một khung TCP: bỏ qua tệp đó,
                            // báo rõ trong ack, phiên vẫn sống để thu các
                            // tệp còn lại (trước đây writer chết, đứt socket).
                            if *sz > MAX_COLLECT_FILE_BYTES {
                                problems.push(format!(
                                    "tệp '{relative_path}' quá lớn ({sz} bytes, giới hạn gửi {MAX_COLLECT_FILE_BYTES} bytes/tệp) nên chưa thu được"
                                ));
                                continue;
                            }
                            // Đọc có kiểm chứng: canonicalize/identity
                            // lỗi, tệp tráo thành liên kết ra ngoài
                            // giữa quét và đọc đều là fail-closed,
                            // không gửi tệp đó.
                            let read_res = match &canon_src {
                                Some(canon_root) => {
                                    actions::read_collected_file_under_root(
                                        canon_root,
                                        file_path,
                                        MAX_COLLECT_FILE_BYTES,
                                    )
                                }
                                None => Err(
                                    "không xác định được thư mục thu bài nên không thu (fail-closed)"
                                        .to_string(),
                                ),
                            };
                            match read_res {
                                Ok(bytes) => {
                                    if bytes.len() as u64 > MAX_COLLECT_FILE_BYTES {
                                        problems.push(format!(
                                            "tệp '{relative_path}' quá lớn ({} bytes, giới hạn gửi {MAX_COLLECT_FILE_BYTES} bytes/tệp) nên chưa thu được",
                                            bytes.len()
                                        ));
                                        continue;
                                    }
                                    let byte_len = bytes.len() as u64;
                                    // Backpressure: >64 tệp chờ hàng đợi
                                    // thay vì try_send lỗi làm rớt phiên.
                                    // Chỉ đếm sau khi gói đã vào hàng đợi;
                                    // gửi lỗi thì dừng thu, báo trong ack
                                    // thay vì `?` giết cả phiên.
                                    match write_packet_blocking(
                                        &writer,
                                        &AgentPacket::FileCollected {
                                            request_id,
                                            relative_path: relative_path.clone(),
                                            data: bytes,
                                        },
                                    ) {
                                        Ok(()) => {
                                            sent_bytes = sent_bytes.saturating_add(byte_len);
                                            sent_files += 1;
                                        }
                                        Err(e) => {
                                            problems.push(format!(
                                                "không gửi được tệp thu bài '{relative_path}': {e}"
                                            ));
                                            send_failed = true;
                                            break;
                                        }
                                    }
                                }
                                Err(e) => {
                                    problems
                                        .push(format!("chưa thu được tệp '{relative_path}': {e}"));
                                }
                            }
                        }

                        let collect_ok = !report.truncated_by_500mb_cap && problems.is_empty();
                        let mut summary = format!(
                            "Đã thu {} tệp ({} bytes) từ '{}'{}",
                            sent_files,
                            sent_bytes,
                            src_path.display(),
                            if report.truncated_by_500mb_cap {
                                " (một số tệp bị bỏ qua do vượt giới hạn dung lượng thu bài)"
                            } else {
                                ""
                            }
                        );
                        if !problems.is_empty() {
                            summary.push_str(&format!(
                                "; chưa thu đủ: {}",
                                problems
                                    .iter()
                                    .take(5)
                                    .cloned()
                                    .collect::<Vec<_>>()
                                    .join("; ")
                            ));
                            if problems.len() > 5 {
                                summary
                                    .push_str(&format!("; và {} vấn đề nữa", problems.len() - 5));
                            }
                        }
                        // Cảnh báo file khóa tách khỏi lỗi: file chính đã
                        // thu vẫn trọn, ack vẫn ok nếu không có lỗi thật.
                        if let Some(warning) = office_lock_warning(&report.lock_files) {
                            summary.push_str(&format!(". {warning}"));
                        }
                        // Thu thiếu (vượt giới hạn/tệp quá lớn/lỗi đọc) là
                        // thất bại một phần (ok=false): máy giáo viên
                        // không được coi là đã nhận đủ bài, nhất là
                        // không xóa bài trên máy học sinh ở chế độ kiểm tra.
                        if send_failed {
                            // Hàng đợi vừa đầy/đóng: ack thử một lần,
                            // không chờ thêm COLLECT_SEND_TIMEOUT nữa.
                            let _ = write_packet(
                                &writer,
                                &AgentPacket::ActionAck {
                                    request_id,
                                    ok: collect_ok,
                                    summary: summary.clone(),
                                },
                            );
                        } else {
                            write_packet_blocking(
                                &writer,
                                &AgentPacket::ActionAck {
                                    request_id,
                                    ok: collect_ok,
                                    summary: summary.clone(),
                                },
                            )?;
                        }
                        push_log(
                            log_lines,
                            format!(
                                "[#{request_id}] CollectFiles{} -> {summary}",
                                if collect_ok { "" } else { " PARTIAL" }
                            ),
                        );
                    }
                    Err(err) => {
                        write_packet(
                            &writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: false,
                                summary: err.clone(),
                            },
                        )?;
                        push_log(
                            log_lines,
                            format!("[#{request_id}] CollectFiles FAILED -> {err}"),
                        );
                    }
                }
                commands_handled += 1;
            }

            TeacherPacket::Power {
                request_id,
                mode,
                delay_secs,
                reason,
            } => {
                let action_res = match mode {
                    1 => Ok(PowerAction::Shutdown { delay_secs, reason }),
                    2 => Ok(PowerAction::Restart { delay_secs, reason }),
                    3 => Ok(PowerAction::CancelPending),
                    other => Err(format!("Mã lệnh nguồn không hợp lệ: {other}")),
                };
                match action_res {
                    Ok(action) => {
                        let cmd = actions::build_power_command(&action);
                        let exec_res = if options.execute_os_actions {
                            win_os::run_hidden_command(&cmd[0], &cmd[1..]).map(|_| ())
                        } else {
                            Ok(())
                        };
                        match exec_res {
                            Ok(()) => {
                                let summary = format!("Đã lập lệnh nguồn: {}", cmd.join(" "));
                                write_packet(
                                    &writer,
                                    &AgentPacket::ActionAck {
                                        request_id,
                                        ok: true,
                                        summary: summary.clone(),
                                    },
                                )?;
                                push_log(log_lines, format!("[#{request_id}] Power -> {summary}"));
                            }
                            Err(err) => {
                                write_packet(
                                    &writer,
                                    &AgentPacket::ActionAck {
                                        request_id,
                                        ok: false,
                                        summary: err.clone(),
                                    },
                                )?;
                                push_log(
                                    log_lines,
                                    format!("[#{request_id}] Power FAILED -> {err}"),
                                );
                            }
                        }
                    }
                    Err(err) => {
                        write_packet(
                            &writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: false,
                                summary: err.clone(),
                            },
                        )?;
                        push_log(log_lines, format!("[#{request_id}] Power FAILED -> {err}"));
                    }
                }
                commands_handled += 1;
            }

            TeacherPacket::SetHardInternetLock {
                request_id,
                enabled,
                teacher_lan_subnet,
            } => {
                let subnet = if teacher_lan_subnet.trim().is_empty()
                    || teacher_lan_subnet.trim().eq_ignore_ascii_case("AUTO")
                {
                    derived_subnet.to_string()
                } else {
                    teacher_lan_subnet
                };
                browser_lock_subnet = subnet.clone();
                // Legacy packet only changes Internet lock. Preserve the
                // desired Cốc Cốc state (default ON, or whatever the
                // teacher last set via SetRules), so disabling Internet
                // downgrades to Cốc Cốc-only instead of silently removing
                // it, and a failed default Cốc Cốc apply is retried here.
                // Desired state is stored before reconciling so a failure
                // is retried by the next packet; the ACK reports it for real.
                let preserve_coccoc = shared_rules.desired_rules().coccoc_lock;
                shared_rules.set_desired_internet_lock(enabled);
                let (ok, detail) = shared_rules.reconcile_desired_browser_lock(
                    &subnet,
                    options.execute_os_actions,
                    true,
                );
                let summary = if ok {
                    format!(
                        "HardInternetLock(enabled={enabled}, subnet={subnet}): {detail} coccoc_lock đã áp dụng={} (được giữ nguyên).",
                        on_off(preserve_coccoc)
                    )
                } else {
                    format!(
                        "HardInternetLock(enabled={enabled}, subnet={subnet}) thất bại: {detail} coccoc_lock mong muốn={}.",
                        on_off(preserve_coccoc)
                    )
                };
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!(
                        "[#{request_id}] SetHardInternetLock{} -> {summary}",
                        if ok { "" } else { " FAILED" }
                    ),
                );
                commands_handled += 1;
            }

            TeacherPacket::SetRules {
                request_id,
                internet_lock,
                app_lock,
                sensitive_keywords,
                coccoc_lock,
            } => {
                let rules = ClassroomRules {
                    internet_lock,
                    app_lock,
                    sensitive_keywords,
                    coccoc_lock,
                };
                // Store desired state first: the Always-On scanner picks
                // up app_lock/sensitive_keywords on its next scan even if
                // the browser firewall/policy transition below fails.
                // Turning a rule off here is the ONLY off-switch for the
                // default locks; turning it back on applies immediately
                // (explicit teacher transition closes the browser), with
                // no confirmation asked on the student machine.
                shared_rules.set_desired_rules(rules);
                let (browser_ok, browser_detail) = shared_rules.reconcile_desired_browser_lock(
                    &browser_lock_subnet,
                    options.execute_os_actions,
                    true,
                );
                let (ok, summary) = set_rules_ack_summary(
                    rules,
                    shared_rules.applied_browser_lock(),
                    &browser_detail,
                    browser_ok,
                    options.always_on_safeguard,
                    shared_rules.safeguard_running(),
                    options.execute_os_actions,
                );
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!(
                        "[#{request_id}] SetRules{} -> {summary}",
                        if ok { "" } else { " FAILED" }
                    ),
                );
                commands_handled += 1;
            }

            TeacherPacket::SetScreenLock {
                request_id,
                locked: new_locked,
                message,
            } => {
                if new_locked {
                    crate::broadcast_viewer::shared_viewer().stop();
                }
                // C12: locking without an emergency password hash is refused
                // with an error ACK. C7: a teacher unlock forgives recent
                // SafeGuard rule+title pairs for 10 minutes.
                let lock_res = screen_lock.set_locked(new_locked, &message);
                if lock_res.is_ok() && !new_locked {
                    shared_rules.forgive_recent();
                }
                let actual_locked = screen_lock.is_locked();
                let (app, title, apps, cfg) = {
                    let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                    st.window_title = if actual_locked && !message.trim().is_empty() {
                        format!("[ĐÃ KHÓA] {}", message.trim())
                    } else {
                        format!("{} — {}", st.active_app, st.student_name)
                    };
                    (
                        st.active_app.clone(),
                        st.window_title.clone(),
                        st.running_apps.clone(),
                        st.stream_cfg.clone(),
                    )
                };

                send_heartbeat(
                    &writer,
                    &app,
                    &title,
                    actual_locked,
                    &apps,
                    options.execute_os_actions,
                )?;
                let _ = send_screen_jpeg(
                    &writer,
                    &app,
                    actual_locked,
                    &cfg,
                    options.execute_os_actions,
                )?;

                let (ok, summary) = match lock_res {
                    Ok(()) => (
                        true,
                        if new_locked {
                            format!("Đã khóa màn hình máy trạm: {message}")
                        } else {
                            format!("Đã mở khóa màn hình máy trạm: {message}")
                        },
                    ),
                    Err(err) => (false, err),
                };
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!("[#{request_id}] SetScreenLock -> {summary}"),
                );
                commands_handled += 1;
            }

            TeacherPacket::SetUsbLock { request_id, locked } => {
                // Khóa/mở USB thật: ghi policy + sao lưu + đọc lại kiểm
                // chứng trong usb_lock; lỗi/thiếu quyền ack ok=false kèm
                // lý do thật, trạng thái gửi về là trạng thái đã kiểm chứng.
                let outcome =
                    usb_lock::apply_usb_lock(&usb_state_path, locked, options.execute_os_actions);
                write_packet(
                    &writer,
                    &AgentPacket::UsbLockStatus {
                        locked: outcome.locked,
                        error: outcome.error.clone(),
                    },
                )?;
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok: outcome.ok,
                        summary: outcome.summary.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!(
                        "[#{request_id}] SetUsbLock(locked={locked}){} -> {}",
                        if outcome.ok { "" } else { " FAILED" },
                        outcome.summary
                    ),
                );
                commands_handled += 1;
            }

            TeacherPacket::DeleteCollectedFiles {
                request_id,
                source_dir,
                relative_paths,
                checks,
            } => {
                // Pha 2 chế độ kiểm tra: máy giáo viên chỉ gửi gói này sau
                // khi đã lưu + kiểm chứng đủ bài thu. Agent vẫn tự chặn:
                // chỉ xóa trong Desktop\NopBai, đúng danh sách đã liệt kê.
                let (ok, summary) = if !source_dir.trim().eq_ignore_ascii_case("NopBai") {
                    (
                        false,
                        format!(
                            "Chế độ kiểm tra: từ chối xóa vì thư mục nguồn '{source_dir}' không phải Desktop\\NopBai; chưa xóa tệp nào"
                        ),
                    )
                } else {
                    match win_os::ensure_student_folders(&paths) {
                        Ok(()) => {
                            let report = actions::delete_collected_files(
                                &paths.nopbai,
                                &relative_paths,
                                &checks,
                            );
                            let total = relative_paths.len();
                            let mut summary = format!(
                                "Chế độ kiểm tra: đã xóa {}/{} tệp đã thu trong Desktop\\NopBai ('{}')",
                                report.deleted.len(),
                                total,
                                paths.nopbai.display()
                            );
                            if !report.failed.is_empty() {
                                let details: Vec<String> = report
                                    .failed
                                    .iter()
                                    .filter(|(_, why)| !report.warnings.contains(why))
                                    .take(5)
                                    .map(|(p, why)| format!("'{p}': {why}"))
                                    .collect();
                                summary.push_str(&format!(
                                    "; chưa xóa được {} tệp{}",
                                    report.failed.len(),
                                    if details.is_empty() {
                                        String::new()
                                    } else {
                                        format!(": {}", details.join("; "))
                                    }
                                ));
                            }
                            if !report.warnings.is_empty() {
                                summary.push_str(&format!(
                                    "; {}",
                                    report.warnings.join("; ")
                                ));
                            }
                            (report.failed.is_empty(), summary)
                        }
                        Err(err) => (
                            false,
                            format!(
                                "Chế độ kiểm tra: không mở được Desktop\\NopBai để xóa bài đã thu: {err}; chưa xóa tệp nào"
                            ),
                        ),
                    }
                };
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!(
                        "[#{request_id}] DeleteCollectedFiles{} -> {summary}",
                        if ok { "" } else { " FAILED" }
                    ),
                );
                commands_handled += 1;
            }

            TeacherPacket::BroadcastStart {
                request_id,
                mode,
                label,
                fps,
            } => {
                let viewer = crate::broadcast_viewer::shared_viewer();
                viewer.configure(options.execute_os_actions);
                let cb_writer = Arc::clone(&writer);
                let cb: crate::broadcast_viewer::EmergencyStopCallback = Arc::new(move || {
                    let _ = write_packet(
                        &cb_writer,
                        &AgentPacket::ActionAck {
                            request_id: 0,
                            ok: true,
                            summary:
                                "Giáo viên đã dừng chiếu khẩn cấp trên máy trạm (Ctrl+Alt+Shift+U)"
                                    .to_string(),
                        },
                    );
                });
                let (ok, summary) = match viewer.start(mode, &label, fps, Some(cb)) {
                    Ok(()) => (
                        true,
                        format!(
                            "Đã bắt đầu nhận chiếu ({}, {} fps): {label}",
                            if mode == qlpm_common::wire::BROADCAST_MODE_LOCKED {
                                "toàn màn hình khóa chuột/phím"
                            } else {
                                "cửa sổ thu phóng"
                            },
                            fps
                        ),
                    ),
                    Err(e) => (false, format!("Không mở được cửa sổ chiếu: {e}")),
                };
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!("[#{request_id}] BroadcastStart -> {summary}"),
                );
                commands_handled += 1;
            }

            TeacherPacket::BroadcastFrame {
                seq,
                width,
                height,
                jpeg_bytes,
            } => {
                // High-frequency streaming frame: never emit ActionAck.
                crate::broadcast_viewer::shared_viewer().push_frame(seq, width, height, jpeg_bytes);
            }

            TeacherPacket::BroadcastStop { request_id } => {
                // viewer.stop() dừng cả âm thanh chiếu kèm theo.
                crate::broadcast_viewer::shared_viewer().stop();
                let summary = "Đã dừng chiếu màn hình và âm thanh".to_string();
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok: true,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!("[#{request_id}] BroadcastStop -> {summary}"),
                );
                commands_handled += 1;
            }

            TeacherPacket::BroadcastAudioStart {
                request_id,
                sample_rate,
                channels,
            } => {
                // Mở thiết bị phát mặc định trên luồng riêng; máy không
                // có thiết bị âm thanh thì ack ok=false kèm lý do rõ,
                // chiếu hình vẫn chạy bình thường.
                let (ok, summary) = match crate::broadcast_audio::shared_player().start(
                    sample_rate,
                    channels,
                    options.execute_os_actions,
                ) {
                    Ok(summary) => (true, summary),
                    Err(err) => (false, err),
                };
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!(
                        "[#{request_id}] BroadcastAudioStart{} -> {summary}",
                        if ok { "" } else { " FAILED" }
                    ),
                );
                commands_handled += 1;
            }

            TeacherPacket::BroadcastAudio {
                seq,
                timestamp_ms,
                pcm_bytes,
            } => {
                // Chunk âm thanh tần suất cao: không ack, đẩy vào hàng
                // đợi jitter bounded non-blocking (đầy/quá cũ bỏ gói
                // cũ) để không làm chậm xử lý khung hình.
                crate::broadcast_audio::shared_player().push_chunk(seq, timestamp_ms, pcm_bytes);
            }

            TeacherPacket::BroadcastAudioStop { request_id } => {
                crate::broadcast_audio::shared_player().stop();
                let summary = "Đã dừng phát âm thanh chiếu".to_string();
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok: true,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!("[#{request_id}] BroadcastAudioStop -> {summary}"),
                );
                commands_handled += 1;
            }

            TeacherPacket::BroadcastH264Start {
                request_id,
                width,
                height,
                fps,
                bitrate_kbps,
                sequence_header,
            } => {
                // Ack trung thực theo kết quả mở bộ giải mã thật:
                // ok=false thì máy giáo viên chuyển máy này sang JPEG
                // dự phòng và hiện rõ trong trạng thái chiếu.
                let viewer = crate::broadcast_viewer::shared_viewer();
                viewer.configure(options.execute_os_actions);
                let cb_writer = Arc::clone(&writer);
                let on_error: crate::broadcast_viewer::H264ErrorCallback =
                    Arc::new(move |message: String| {
                        let _ = write_packet(
                            &cb_writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: false,
                                summary: message,
                            },
                        );
                    });
                let config = qlpm_common::h264::H264Config {
                    width,
                    height,
                    fps,
                    bitrate_kbps,
                };
                let (ok, summary) = match viewer.start_h264(config, sequence_header, Some(on_error))
                {
                    Ok(summary) => (true, summary),
                    Err(err) => (false, err),
                };
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    log_lines,
                    format!(
                        "[#{request_id}] BroadcastH264Start{} -> {summary}",
                        if ok { "" } else { " FAILED" }
                    ),
                );
                commands_handled += 1;
            }

            TeacherPacket::BroadcastH264Frame {
                seq,
                timestamp_ms,
                width,
                height,
                keyframe,
                data,
            } => {
                // Khung H.264 tần suất cao: không ack. Cổng khung khóa
                // trong viewer tự bỏ khung thường sau khi lỡ khung.
                crate::broadcast_viewer::shared_viewer().push_h264_frame(
                    seq,
                    timestamp_ms,
                    width,
                    height,
                    keyframe,
                    data,
                );
            }
        }
    }

    Ok(commands_handled)
}
