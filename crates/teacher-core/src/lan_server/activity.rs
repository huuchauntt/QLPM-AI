use super::*;

pub(super) fn ack_is_routine_noise(ok: bool, summary: &str) -> bool {
    crate::records::ack_is_routine_noise(ok, summary)
}

/// Append one row to the persistent activity log
/// (`data_dir/NhatKyHoatDong/<phòng>/<ngày>.tsv`). Best-effort: a disk
/// error is reported on stderr, never breaks the lesson flow, and the
/// room code/secret is never part of a row.
pub(super) fn log_activity(
    shared: &ServerShared,
    room: &str,
    machine_id: &str,
    machine_number: &str,
    student_name: &str,
    kind: &str,
    detail: String,
) {
    let entry = ActivityEntry {
        at: LocalDateTime::now_local().iso,
        room: room.to_string(),
        machine_id: machine_id.to_string(),
        machine_number: machine_number.to_string(),
        student_name: student_name.to_string(),
        kind: kind.to_string(),
        detail,
    };
    let _guard = shared
        .records_mutex
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Err(err) = shared.records.append_activity(&entry) {
        eprintln!("[QLPM-AI] Không ghi được nhật ký hoạt động: {err}");
    }
}

/// `(machine_number, student_name)` snapshot for activity rows; falls back
/// to the persisted machine number when the station just disconnected.
pub(super) fn station_log_identity(
    shared: &ServerShared,
    room: &str,
    machine_id: &str,
) -> (String, String) {
    // Không khóa machine_numbers trong lúc giữ khóa stations.
    let online = {
        let guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get(machine_id)
            .map(|st| (st.machine_number.clone(), st.student_name.clone()))
    };
    online.unwrap_or_else(|| (machine_number_for(shared, room, machine_id), String::new()))
}

/// Classify a teacher packet that was successfully sent, for the activity
/// log. `None` = routine noise that must not be recorded: screenshot
/// requests, stream mode, remote input, handshake packets, and bubble
/// state (chat open/close transitions are logged separately in
/// `apply_sent_packet_side_effects`, so machine-number pushes and the
/// on-connect bubble stay out).
pub(super) fn teacher_command_activity(packet: &TeacherPacket) -> Option<(&'static str, String)> {
    let on_off = |v: bool| if v { "bật" } else { "tắt" };
    match packet {
        TeacherPacket::LaunchApp { program, .. } => {
            Some(("teacher-command", format!("Giáo viên mở ứng dụng: {program}")))
        }
        TeacherPacket::CloseApp { process_name, .. } => {
            Some(("teacher-command", format!("Giáo viên đóng ứng dụng: {process_name}")))
        }
        TeacherPacket::CloseAllStudentApps { .. } => Some((
            "teacher-command",
            "Giáo viên đóng tất cả ứng dụng học sinh".to_string(),
        )),
        TeacherPacket::ClearDesktop { .. } => {
            Some(("teacher-command", "Giáo viên dọn màn hình Desktop".to_string()))
        }
        TeacherPacket::PushFile {
            dest_subdir,
            filename,
            data,
            open_mode,
            ..
        } => Some((
            "send-file",
            format!(
                "Giáo viên gửi tệp '{filename}' vào thư mục '{dest_subdir}' ({} bytes, {})",
                data.len(),
                match *open_mode {
                    qlpm_common::wire::PUSH_OPEN_FILE => "gửi + mở file",
                    qlpm_common::wire::PUSH_OPEN_FOLDER => "gửi + mở thư mục chứa",
                    _ => "chỉ gửi",
                }
            ),
        )),
        TeacherPacket::CollectFiles { source_dir, .. } => Some((
            "collect-request",
            format!("Giáo viên thu bài từ thư mục '{source_dir}'"),
        )),
        TeacherPacket::Power {
            mode, delay_secs, ..
        } => match mode {
            1 => Some((
                "power-shutdown",
                format!("Giáo viên tắt máy (sau {delay_secs} giây)"),
            )),
            2 => Some((
                "power-restart",
                format!("Giáo viên khởi động lại máy (sau {delay_secs} giây)"),
            )),
            _ => Some((
                "power-cancel",
                "Giáo viên hủy lệnh tắt/khởi động lại máy".to_string(),
            )),
        },
        TeacherPacket::SetHardInternetLock { enabled, .. } => Some((
            if *enabled { "internet-lock" } else { "internet-unlock" },
            if *enabled {
                "Giáo viên khóa Internet".to_string()
            } else {
                "Giáo viên mở khóa Internet".to_string()
            },
        )),
        TeacherPacket::SetScreenLock { locked, message, .. } => Some((
            if *locked { "lock" } else { "unlock" },
            if *locked {
                format!("Giáo viên khóa màn hình: {message}")
            } else {
                "Giáo viên mở khóa màn hình".to_string()
            },
        )),
        TeacherPacket::RequestCheckIn { .. } => Some((
            "checkin-request",
            "Giáo viên yêu cầu điểm danh".to_string(),
        )),
        TeacherPacket::CancelCheckIn { .. } => Some((
            "checkin-cancel",
            "Giáo viên hủy yêu cầu điểm danh".to_string(),
        )),
        TeacherPacket::ShowMessage { title, text, .. } => {
            if title == "Giáo viên đã ghi nhận" {
                Some((
                    "hand-clear",
                    "Giáo viên đã ghi nhận giơ tay/yêu cầu của học sinh".to_string(),
                ))
            } else {
                Some((
                    "teacher-message",
                    format!("Giáo viên gửi thông báo '{title}': {text}"),
                ))
            }
        }
        TeacherPacket::SetRules {
            internet_lock,
            app_lock,
            sensitive_keywords,
            coccoc_lock,
            ..
        } => Some((
            "rules",
            format!(
                "Giáo viên đặt quy tắc: khóa Internet {}, khóa phần mềm {}, từ khóa nhạy cảm {}, khóa Cốc Cốc {}",
                on_off(*internet_lock),
                on_off(*app_lock),
                on_off(*sensitive_keywords),
                on_off(*coccoc_lock)
            ),
        )),
        TeacherPacket::SetUsbLock { locked, .. } => Some((
            if *locked { "usb-lock" } else { "usb-unlock" },
            if *locked {
                "Giáo viên khóa USB lưu trữ".to_string()
            } else {
                "Giáo viên mở khóa USB lưu trữ".to_string()
            },
        )),
        TeacherPacket::DeleteCollectedFiles {
            relative_paths, ..
        } => Some((
            "exam-delete-request",
            format!(
                "Máy giáo viên đã kiểm chứng bài thu và gửi lệnh xóa {} tệp đã thu trên máy học sinh (chế độ kiểm tra)",
                relative_paths.len()
            ),
        )),
        // Không bao giờ ghi hash vào nhật ký; sự kiện đặt lại mật khẩu
        // đã được ghi một dòng tổng hợp ở pairing.rs.
        TeacherPacket::SetTeacherPasswordHash { .. } => Some((
            "teacher-password",
            "Giáo viên đẩy mật khẩu bảo vệ mới cho máy đang kết nối".to_string(),
        )),
        TeacherPacket::UpdateBegin { version, .. } => Some((
            "student-update",
            format!("Giáo viên cập nhật máy học sinh lên phiên bản {version}"),
        )),
        TeacherPacket::UpdateCancel { .. } => Some((
            "student-update",
            "Giáo viên hủy cập nhật máy học sinh".to_string(),
        )),
        TeacherPacket::ExamStart { student_name, .. } => Some((
            "exam-start",
            format!("Giáo viên phát bài kiểm tra cho {student_name}"),
        )),
        TeacherPacket::ExamControl { action, .. } => Some((
            "exam-control",
            format!("Giáo viên điều khiển ca kiểm tra (lệnh {action})"),
        )),
        TeacherPacket::ExamPracticalStart { folder_name, .. } => Some((
            "exam-practical-start",
            format!("Giáo viên phát phần thực hành, thư mục ca thi {folder_name}"),
        )),
        TeacherPacket::ExamPracticalControl { action, .. } => Some((
            "exam-practical-control",
            format!("Giáo viên điều khiển phần thực hành (lệnh {action})"),
        )),
        TeacherPacket::ExamPracticalFileChunk { .. } => None,
        TeacherPacket::ExamReceipt { .. }
        | TeacherPacket::ExamProbe { .. }
        | TeacherPacket::ExamLobby { .. } => None,
        TeacherPacket::UpdateChunk { .. } | TeacherPacket::UpdateCommit { .. } => None,
        TeacherPacket::Challenge { .. }
        | TeacherPacket::Welcome { .. }
        | TeacherPacket::PairingResult { .. }
        | TeacherPacket::RequestThumb { .. }
        | TeacherPacket::SetStreamMode { .. }
        | TeacherPacket::RemoteInput { .. }
        | TeacherPacket::SetBubble { .. }
        | TeacherPacket::BroadcastStart { .. }
        | TeacherPacket::BroadcastFrame { .. }
        | TeacherPacket::BroadcastStop { .. }
        | TeacherPacket::BroadcastAudioStart { .. }
        | TeacherPacket::BroadcastAudio { .. }
        | TeacherPacket::BroadcastAudioStop { .. }
        | TeacherPacket::BroadcastH264Start { .. }
        | TeacherPacket::BroadcastH264Frame { .. } => None,
    }
}

/// Record a successfully sent teacher command once per reached station.
pub(super) fn log_teacher_command(
    shared: &ServerShared,
    machine_ids: &[String],
    packet: &TeacherPacket,
) {
    let Some((kind, detail)) = teacher_command_activity(packet) else {
        return;
    };
    let room = active_room_snapshot(shared).name;
    for machine_id in machine_ids {
        let (machine_number, student_name) = station_log_identity(shared, &room, machine_id);
        log_activity(
            shared,
            &room,
            machine_id,
            &machine_number,
            &student_name,
            kind,
            detail.clone(),
        );
    }
}

/// Apply one StudentEvent (bubble) to the station state. Returns
/// `(log_ok, classroom-log line, activity kind)` for meaningful events
/// (hand raise/lower, help, done, message); clearing an already-clear
/// state and unknown kinds stay out of the log. Messages are only
/// accepted while chat_enabled; hand-raise is always accepted.

/// Sửa điểm danh có cập nhật tên đang hiện trên thẻ máy không: chỉ khi
/// dòng thuộc hôm nay, phòng đang phục vụ và đúng tiết hiện tại (suy từ
/// giờ như lúc điểm danh). Sửa dòng tiết cũ chỉ sửa danh sách đã lưu,
/// không ghi đè tên học sinh của tiết đang học.
pub(super) fn attendance_edit_updates_display(
    entry: &AttendanceEntry,
    now: &LocalDateTime,
    active_room_name: &str,
) -> bool {
    entry.date == now.date
        && entry.room == active_room_name
        && entry.period == period_for_time(now.hour, now.minute)
}

pub(super) fn utc_timestamp_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (year, m, d, hour, minute, second) = datetime_parts_from_unix(secs);
    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// (year, month, day, hour, minute, second) in UTC for a Unix timestamp.
pub(super) fn datetime_parts_from_unix(secs: u64) -> (i64, u64, u64, u64, u64, u64) {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    // Howard Hinnant's civil_from_days algorithm (UTC calendar date from days since 1970-01-01)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    (year, m, d, hour, minute, second)
}

/// Local ("YYYY-MM-DD", "HHmmss") for collection folder names, so the
/// teacher finds today's homework under today's local date. Windows uses
/// GetLocalTime; other platforms (tests/dev) fall back to UTC.
pub(super) fn local_date_time_strings() -> (String, String) {
    let now = LocalDateTime::now_local();
    (now.date, now.time.replace(':', ""))
}

/// Important app/tab changes derived from heartbeat diffs. Mouse/key
/// activity never reaches here. System shell/agent entries are ignored;
/// first sample after connect is baseline, not a flood of app-open rows.
pub(super) fn app_activity_events(
    prev_apps: &[String],
    prev_title: &str,
    prev_active: &str,
    new_apps: &[String],
    new_title: &str,
    new_active: &str,
) -> Vec<(&'static str, String)> {
    fn ignored(app: &str) -> bool {
        let a = app.to_ascii_lowercase();
        a.is_empty()
            || matches!(
                a.as_str(),
                "explorer.exe"
                    | "maytram.exe"
                    | "desktop sạch"
                    | "desktop sach"
                    | "shellexperiencehost.exe"
                    | "startmenuexperiencehost.exe"
                    | "searchhost.exe"
                    | "textinputhost.exe"
                    | "applicationframehost.exe"
                    | "systemsettings.exe"
            )
    }
    let mut out = Vec::new();
    if prev_apps.is_empty() && prev_active.is_empty() {
        return out;
    }
    for app in new_apps {
        if !ignored(app) && !prev_apps.iter().any(|p| p.eq_ignore_ascii_case(app)) {
            out.push(("app-open", format!("Mở ứng dụng: {app}")));
        }
    }
    for app in prev_apps {
        if !ignored(app) && !new_apps.iter().any(|p| p.eq_ignore_ascii_case(app)) {
            out.push(("app-close", format!("Tắt ứng dụng: {app}")));
        }
    }
    let browser = [
        "chrome.exe",
        "msedge.exe",
        "browser.exe",
        "firefox.exe",
        "brave.exe",
        "opera.exe",
        "vivaldi.exe",
    ];
    if browser.iter().any(|b| new_active.eq_ignore_ascii_case(b))
        && !new_title.trim().is_empty()
        && new_title != prev_title
        && !prev_title.is_empty()
    {
        out.push((
            "tab-open",
            format!(
                "Mở/đổi tab: {}",
                new_title.chars().take(160).collect::<String>()
            ),
        ));
    }
    out.truncate(12);
    out
}
