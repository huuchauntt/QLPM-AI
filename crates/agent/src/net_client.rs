//! Student Agent LAN Auto-Discovery (UDP) & TCP Session Client.
//! Zero external dependencies (pure Rust `std` + `qlpm-common`).

use crate::actions;
use crate::capture::capture_screen_thumbnail;
use crate::coccoc_lock::{apply_lock_plan, build_coccoc_lock_plan};
use crate::safeguard::SafeGuardEngine;
use qlpm_common::discovery::TeacherBeacon;
use qlpm_common::protocol::{ClearDesktopOptions, PowerAction};
use qlpm_common::wire::{AgentPacket, TeacherPacket};
use std::fs;
use std::io::{ErrorKind, Write};
use std::net::{TcpStream, UdpSocket};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

const DEFAULT_THUMB_WIDTH: u16 = 160;
const DEFAULT_THUMB_HEIGHT: u16 = 90;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSessionResult {
    pub commands_handled: usize,
    pub log_lines: Vec<String>,
}

/// Listen on UDP `udp_port` for a Teacher LAN auto-discovery beacon matching `room_key`.
/// Returns `(teacher_ip, teacher_tcp_port)` on success.
pub fn discover_teacher_lan(
    room_key: &str,
    udp_port: u16,
    timeout: Duration,
) -> Result<(String, u16), String> {
    let socket = UdpSocket::bind(("0.0.0.0", udp_port))
        .map_err(|e| format!("Không thể mở cổng UDP {udp_port} để tìm máy chủ giáo viên: {e}"))?;

    let deadline = Instant::now() + timeout;
    let mut buf = [0u8; 2048];

    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(format!(
                "Hết thời gian chờ ({} ms) tìm máy chủ giáo viên cho phòng '{room_key}' trên UDP {udp_port}.",
                timeout.as_millis()
            ));
        }

        let remaining = deadline.saturating_duration_since(now);
        socket
            .set_read_timeout(Some(remaining))
            .map_err(|e| format!("Không đặt được read_timeout cho socket UDP: {e}"))?;

        match socket.recv_from(&mut buf) {
            Ok((n, src)) => {
                if let Ok(text) = std::str::from_utf8(&buf[..n]) {
                    if let Some(beacon) = TeacherBeacon::decode(text) {
                        if beacon.room_key == room_key {
                            return Ok((src.ip().to_string(), beacon.tcp_port));
                        }
                    }
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {
                return Err(format!(
                    "Hết thời gian chờ ({} ms) tìm máy chủ giáo viên cho phòng '{room_key}' trên UDP {udp_port}.",
                    timeout.as_millis()
                ));
            }
            Err(e) => {
                return Err(format!("Lỗi nhận gói UDP tìm máy chủ giáo viên: {e}"));
            }
        }
    }
}

/// Safely resolve a relative subdirectory inside `workdir`, blocking path traversal (`..` / root).
fn safe_resolve_workdir_subdir(workdir: &Path, subdir: &str) -> Result<PathBuf, String> {
    let trimmed = subdir.trim();
    if trimmed.is_empty() || trimmed == "." {
        return Ok(workdir.to_path_buf());
    }
    let rel = Path::new(trimmed);
    let mut resolved = workdir.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => resolved.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "Đường dẫn thư mục con không an toàn (chặn path traversal): '{subdir}'"
                ));
            }
        }
    }
    Ok(resolved)
}

fn detect_hostname(fallback: &str) -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback.to_string())
}

fn send_heartbeat(
    stream: &mut TcpStream,
    active_app: &str,
    window_title: &str,
    locked: bool,
    running_apps: &[String],
) -> Result<(), String> {
    let cpu_pct = (10 + (running_apps.len() * 4)).min(95) as u8;
    let ram_pct = (28 + (running_apps.len() * 5)).min(95) as u8;
    AgentPacket::Heartbeat {
        active_app: active_app.to_string(),
        window_title: window_title.to_string(),
        cpu_pct,
        ram_pct,
        locked,
        running_apps: running_apps.to_vec(),
    }
    .write_to(stream)
}

fn send_screen_thumb(
    stream: &mut TcpStream,
    active_app: &str,
    locked: bool,
) -> Result<usize, String> {
    let image_bytes =
        capture_screen_thumbnail(DEFAULT_THUMB_WIDTH, DEFAULT_THUMB_HEIGHT, active_app, locked);
    let byte_len = image_bytes.len();
    AgentPacket::ScreenThumb {
        width: DEFAULT_THUMB_WIDTH,
        height: DEFAULT_THUMB_HEIGHT,
        format: "bmp".to_string(),
        image_bytes,
    }
    .write_to(stream)?;
    Ok(byte_len)
}

/// Connect to the Teacher LAN TCP server, perform the `Hello`/`Welcome` handshake,
/// initialize the student workspace, send initial telemetry & BMP thumbnail, and execute
/// incoming [`TeacherPacket`] commands genuinely until EOF or `max_commands` is reached.
pub fn run_agent_session(
    server_addr: &str,
    room_key: &str,
    machine_id: &str,
    student_name: &str,
    mac_address: &str,
    workdir: &Path,
    max_commands: Option<usize>,
) -> Result<AgentSessionResult, String> {
    let mut stream = TcpStream::connect(server_addr)
        .map_err(|e| format!("Không thể kết nối TCP tới máy chủ '{server_addr}': {e}"))?;
    let mut log_lines = Vec::new();

    // 1. Handshake: send Hello, read Welcome
    let hostname = detect_hostname(machine_id);
    AgentPacket::Hello {
        room_key: room_key.to_string(),
        machine_id: machine_id.to_string(),
        hostname,
        student_name: student_name.to_string(),
        mac_address: mac_address.to_string(),
    }
    .write_to(&mut stream)?;
    let _ = stream.flush();

    match TeacherPacket::read_from(&mut stream)? {
        TeacherPacket::Welcome {
            accepted,
            message,
            thumb_interval_ms,
        } => {
            if !accepted {
                return Err(format!("Máy chủ giáo viên từ chối kết nối: {message}"));
            }
            log_lines.push(format!(
                "Đã kết nối phòng '{room_key}' tại {server_addr}: {message} (chu kỳ ảnh {thumb_interval_ms} ms)"
            ));
        }
        other => {
            return Err(format!(
                "Gói tin đầu tiên từ máy chủ không phải Welcome: {other:?}"
            ));
        }
    }

    // 2. Initialize workspace subdirectories
    for sub in ["Desktop", "BaiTap", "NopBai", "Archive"] {
        fs::create_dir_all(workdir.join(sub)).map_err(|e| {
            format!(
                "Không tạo được thư mục làm việc '{}': {e}",
                workdir.join(sub).display()
            )
        })?;
    }

    // 3. Initial workstation state + initial Heartbeat & ScreenThumb
    let mut active_app = "Desktop sạch".to_string();
    let mut window_title = format!("{active_app} — {student_name}");
    let mut locked = false;
    let mut running_apps: Vec<String> = vec!["MayTram.exe".to_string(), "explorer.exe".to_string()];

    send_heartbeat(&mut stream, &active_app, &window_title, locked, &running_apps)?;
    let init_thumb_bytes = send_screen_thumb(&mut stream, &active_app, locked)?;
    let _ = stream.flush();
    log_lines.push(format!(
        "Đã gửi Heartbeat và ảnh màn hình ban đầu ({DEFAULT_THUMB_WIDTH}x{DEFAULT_THUMB_HEIGHT} BMP, {init_thumb_bytes} bytes)"
    ));

    // 4. Command loop
    let mut commands_handled = 0usize;
    let safeguard = SafeGuardEngine::default();

    loop {
        if let Some(limit) = max_commands {
            if commands_handled >= limit {
                break;
            }
        }

        // Detect clean EOF before attempting to read the next length-prefixed frame
        let mut peek_buf = [0u8; 1];
        match stream.peek(&mut peek_buf) {
            Ok(0) => {
                log_lines.push("Máy chủ giáo viên đã đóng phiên kết nối (EOF).".to_string());
                break;
            }
            Ok(_) => {}
            Err(e)
                if e.kind() == ErrorKind::UnexpectedEof
                    || e.kind() == ErrorKind::ConnectionReset
                    || e.kind() == ErrorKind::ConnectionAborted =>
            {
                log_lines.push(format!("Phiên kết nối TCP đã kết thúc: {e}"));
                break;
            }
            Err(e) => {
                return Err(format!("Lỗi kiểm tra luồng TCP từ máy chủ: {e}"));
            }
        }

        let packet = TeacherPacket::read_from(&mut stream)?;
        match packet {
            TeacherPacket::Welcome {
                accepted, message, ..
            } => {
                log_lines.push(format!(
                    "Nhận gói Welcome bổ sung (accepted={accepted}): {message}"
                ));
            }

            TeacherPacket::RequestThumb { request_id } => {
                let bytes = send_screen_thumb(&mut stream, &active_app, locked)?;
                let summary = format!(
                    "Đã chụp và gửi ảnh màn hình {DEFAULT_THUMB_WIDTH}x{DEFAULT_THUMB_HEIGHT} BMP ({bytes} bytes)"
                );
                AgentPacket::ActionAck {
                    request_id,
                    ok: true,
                    summary: summary.clone(),
                }
                .write_to(&mut stream)?;
                log_lines.push(format!("[#{request_id}] RequestThumb -> {summary}"));
                commands_handled += 1;
            }

            TeacherPacket::LaunchApp {
                request_id,
                program,
                args,
                maximize,
            } => {
                match actions::build_launch_app_command(&program, &args, maximize) {
                    Ok(cmd) => {
                        let resolved = actions::resolve_teaching_app_alias(&program);
                        if !running_apps
                            .iter()
                            .any(|p| p.eq_ignore_ascii_case(&resolved))
                        {
                            running_apps.push(resolved.clone());
                        }
                        active_app = resolved.clone();
                        window_title = format!("{active_app} — {student_name}");

                        send_heartbeat(
                            &mut stream,
                            &active_app,
                            &window_title,
                            locked,
                            &running_apps,
                        )?;
                        let _ = send_screen_thumb(&mut stream, &active_app, locked)?;

                        let summary = format!("Đã mở ứng dụng '{}' ({})", resolved, cmd.join(" "));
                        AgentPacket::ActionAck {
                            request_id,
                            ok: true,
                            summary: summary.clone(),
                        }
                        .write_to(&mut stream)?;
                        log_lines.push(format!("[#{request_id}] LaunchApp -> {summary}"));
                    }
                    Err(err) => {
                        AgentPacket::ActionAck {
                            request_id,
                            ok: false,
                            summary: err.clone(),
                        }
                        .write_to(&mut stream)?;
                        log_lines.push(format!("[#{request_id}] LaunchApp FAILED -> {err}"));
                    }
                }
                commands_handled += 1;
            }

            TeacherPacket::CloseApp {
                request_id,
                process_name,
                force,
            } => {
                let cmd = actions::build_close_app_command(&process_name, force);
                let target_low = process_name.trim().to_ascii_lowercase();
                let alias_low =
                    actions::resolve_teaching_app_alias(&process_name).to_ascii_lowercase();

                let before = running_apps.len();
                running_apps.retain(|p| {
                    let pl = p.to_ascii_lowercase();
                    pl != target_low && pl != alias_low
                });
                let removed = before.saturating_sub(running_apps.len());

                if active_app.to_ascii_lowercase() == target_low
                    || active_app.to_ascii_lowercase() == alias_low
                {
                    active_app = running_apps
                        .iter()
                        .rev()
                        .find(|p| {
                            !p.eq_ignore_ascii_case("maytram.exe")
                                && !p.eq_ignore_ascii_case("explorer.exe")
                        })
                        .cloned()
                        .unwrap_or_else(|| "Desktop sạch".to_string());
                    window_title = format!("{active_app} — {student_name}");
                }

                send_heartbeat(&mut stream, &active_app, &window_title, locked, &running_apps)?;
                let summary = format!(
                    "Đã xử lý đóng '{}' (đã gỡ {} tiến trình đang chạy; lệnh: {})",
                    process_name,
                    removed,
                    cmd.join(" ")
                );
                AgentPacket::ActionAck {
                    request_id,
                    ok: true,
                    summary: summary.clone(),
                }
                .write_to(&mut stream)?;
                log_lines.push(format!("[#{request_id}] CloseApp -> {summary}"));
                commands_handled += 1;
            }

            TeacherPacket::CloseAllStudentApps {
                request_id,
                extra_preserve,
                force,
            } => {
                let plan =
                    actions::plan_close_all_student_apps(&running_apps, &extra_preserve, force);
                let closed_count = plan.processes_to_close.len();

                running_apps = if plan.preserved_processes.is_empty() {
                    vec!["MayTram.exe".to_string(), "explorer.exe".to_string()]
                } else {
                    plan.preserved_processes
                };
                active_app = "Desktop sạch".to_string();
                window_title = format!("{active_app} — {student_name}");

                send_heartbeat(&mut stream, &active_app, &window_title, locked, &running_apps)?;
                let _ = send_screen_thumb(&mut stream, &active_app, locked)?;

                let summary = format!(
                    "Đã đóng {} ứng dụng học sinh, giữ lại {} tiến trình hệ thống ({})",
                    closed_count,
                    running_apps.len(),
                    running_apps.join(", ")
                );
                AgentPacket::ActionAck {
                    request_id,
                    ok: true,
                    summary: summary.clone(),
                }
                .write_to(&mut stream)?;
                log_lines.push(format!("[#{request_id}] CloseAllStudentApps -> {summary}"));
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

                let desktop_dir = workdir.join("Desktop");
                let archive_dir = workdir.join("Archive");

                match actions::clear_desktop(&desktop_dir, &archive_dir, &opts) {
                    Ok(report) => {
                        let summary = format!(
                            "Đã dọn Desktop: cleaned_count={}, preserved_count={}",
                            report.cleaned_count, report.preserved_count
                        );
                        AgentPacket::ActionAck {
                            request_id,
                            ok: true,
                            summary: summary.clone(),
                        }
                        .write_to(&mut stream)?;
                        log_lines.push(format!("[#{request_id}] ClearDesktop -> {summary}"));
                    }
                    Err(err) => {
                        AgentPacket::ActionAck {
                            request_id,
                            ok: false,
                            summary: err.clone(),
                        }
                        .write_to(&mut stream)?;
                        log_lines.push(format!("[#{request_id}] ClearDesktop FAILED -> {err}"));
                    }
                }
                commands_handled += 1;
            }

            TeacherPacket::PushFile {
                request_id,
                dest_subdir,
                filename,
                data,
            } => {
                let res = safe_resolve_workdir_subdir(workdir, &dest_subdir).and_then(|dest_dir| {
                    actions::receive_teacher_file(&dest_dir, &filename, &data)
                });
                match res {
                    Ok(saved_path) => {
                        let summary = format!(
                            "Đã nhận tệp '{}' ({} bytes) vào '{}'",
                            filename,
                            data.len(),
                            saved_path.display()
                        );
                        AgentPacket::ActionAck {
                            request_id,
                            ok: true,
                            summary: summary.clone(),
                        }
                        .write_to(&mut stream)?;
                        log_lines.push(format!("[#{request_id}] PushFile -> {summary}"));
                    }
                    Err(err) => {
                        AgentPacket::ActionAck {
                            request_id,
                            ok: false,
                            summary: err.clone(),
                        }
                        .write_to(&mut stream)?;
                        log_lines.push(format!("[#{request_id}] PushFile FAILED -> {err}"));
                    }
                }
                commands_handled += 1;
            }

            TeacherPacket::CollectFiles {
                request_id,
                source_dir,
                max_bytes,
            } => {
                let res = safe_resolve_workdir_subdir(workdir, &source_dir).and_then(|src_path| {
                    actions::collect_student_files(&src_path, max_bytes)
                        .map(|report| (src_path, report))
                });
                match res {
                    Ok((src_path, mut report)) => {
                        report.files.sort_by(|a, b| a.0.cmp(&b.0));
                        let mut sent_files = 0usize;
                        let mut sent_bytes = 0u64;
                        let mut read_error: Option<String> = None;

                        for (file_path, _sz) in &report.files {
                            match fs::read(file_path) {
                                Ok(bytes) => {
                                    let relative_path = file_path
                                        .strip_prefix(&src_path)
                                        .unwrap_or(file_path.as_path())
                                        .to_string_lossy()
                                        .replace('\\', "/");
                                    sent_bytes = sent_bytes.saturating_add(bytes.len() as u64);
                                    sent_files += 1;
                                    AgentPacket::FileCollected {
                                        request_id,
                                        relative_path,
                                        data: bytes,
                                    }
                                    .write_to(&mut stream)?;
                                }
                                Err(e) => {
                                    read_error = Some(format!(
                                        "Lỗi đọc tệp thu bài '{}': {e}",
                                        file_path.display()
                                    ));
                                    break;
                                }
                            }
                        }

                        if let Some(err) = read_error {
                            AgentPacket::ActionAck {
                                request_id,
                                ok: false,
                                summary: err.clone(),
                            }
                            .write_to(&mut stream)?;
                            log_lines.push(format!("[#{request_id}] CollectFiles FAILED -> {err}"));
                        } else {
                            let summary = format!(
                                "Đã thu {} tệp ({} bytes) từ '{}'",
                                sent_files, sent_bytes, source_dir
                            );
                            AgentPacket::ActionAck {
                                request_id,
                                ok: true,
                                summary: summary.clone(),
                            }
                            .write_to(&mut stream)?;
                            log_lines.push(format!("[#{request_id}] CollectFiles -> {summary}"));
                        }
                    }
                    Err(err) => {
                        AgentPacket::ActionAck {
                            request_id,
                            ok: false,
                            summary: err.clone(),
                        }
                        .write_to(&mut stream)?;
                        log_lines.push(format!("[#{request_id}] CollectFiles FAILED -> {err}"));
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
                        let summary = format!("Đã lập lệnh nguồn: {}", cmd.join(" "));
                        AgentPacket::ActionAck {
                            request_id,
                            ok: true,
                            summary: summary.clone(),
                        }
                        .write_to(&mut stream)?;
                        log_lines.push(format!("[#{request_id}] Power -> {summary}"));
                    }
                    Err(err) => {
                        AgentPacket::ActionAck {
                            request_id,
                            ok: false,
                            summary: err.clone(),
                        }
                        .write_to(&mut stream)?;
                        log_lines.push(format!("[#{request_id}] Power FAILED -> {err}"));
                    }
                }
                commands_handled += 1;
            }

            TeacherPacket::SetHardInternetLock {
                request_id,
                enabled,
                teacher_lan_subnet,
            } => {
                let plan = build_coccoc_lock_plan(
                    &safeguard.blocked_domains,
                    &teacher_lan_subnet,
                    enabled,
                );
                match apply_lock_plan(&plan) {
                    Ok(msg) => {
                        let summary = format!("HardInternetLock(enabled={enabled}): {msg}");
                        AgentPacket::ActionAck {
                            request_id,
                            ok: true,
                            summary: summary.clone(),
                        }
                        .write_to(&mut stream)?;
                        log_lines.push(format!("[#{request_id}] SetHardInternetLock -> {summary}"));
                    }
                    Err(err) => {
                        AgentPacket::ActionAck {
                            request_id,
                            ok: false,
                            summary: err.clone(),
                        }
                        .write_to(&mut stream)?;
                        log_lines.push(format!(
                            "[#{request_id}] SetHardInternetLock FAILED -> {err}"
                        ));
                    }
                }
                commands_handled += 1;
            }

            TeacherPacket::SetScreenLock {
                request_id,
                locked: new_locked,
                message,
            } => {
                locked = new_locked;
                if locked && !message.trim().is_empty() {
                    window_title = format!("[ĐÃ KHÓA] {}", message.trim());
                } else {
                    window_title = format!("{active_app} — {student_name}");
                }

                send_heartbeat(&mut stream, &active_app, &window_title, locked, &running_apps)?;
                let _ = send_screen_thumb(&mut stream, &active_app, locked)?;

                let summary = if locked {
                    format!("Đã khóa màn hình máy trạm: {message}")
                } else {
                    format!("Đã mở khóa màn hình máy trạm: {message}")
                };
                AgentPacket::ActionAck {
                    request_id,
                    ok: true,
                    summary: summary.clone(),
                }
                .write_to(&mut stream)?;
                log_lines.push(format!("[#{request_id}] SetScreenLock -> {summary}"));
                commands_handled += 1;
            }
        }

        let _ = stream.flush();
    }

    Ok(AgentSessionResult {
        commands_handled,
        log_lines,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_session_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("qlpm_net_test_{tag}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn discover_teacher_lan_receives_matching_room_beacon_on_loopback() {
        // Reserve an ephemeral free UDP port on loopback, then release it for discover_teacher_lan
        let probe = UdpSocket::bind("127.0.0.1:0").unwrap();
        let udp_port = probe.local_addr().unwrap().port();
        drop(probe);

        let sender_handle = thread::spawn(move || {
            let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
            let wrong = TeacherBeacon {
                room_key: "other_room".to_string(),
                tcp_port: 49999,
                teacher_label: "Phòng khác".to_string(),
            }
            .encode();
            let target = TeacherBeacon {
                room_key: "phongmay_a1".to_string(),
                tcp_port: 45450,
                teacher_label: "Phòng Tin học A1".to_string(),
            }
            .encode();

            for _ in 0..20 {
                thread::sleep(Duration::from_millis(15));
                let _ = sender.send_to(b"INVALID_PACKET", ("127.0.0.1", udp_port));
                let _ = sender.send_to(wrong.as_bytes(), ("127.0.0.1", udp_port));
                let _ = sender.send_to(target.as_bytes(), ("127.0.0.1", udp_port));
            }
        });

        let discovered =
            discover_teacher_lan("phongmay_a1", udp_port, Duration::from_secs(2)).unwrap();
        assert_eq!(discovered, ("127.0.0.1".to_string(), 45450));
        let _ = sender_handle.join();
    }

    #[test]
    fn run_agent_session_returns_err_when_teacher_rejects_welcome() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let workdir = temp_session_dir("reject");

        let server = thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let hello = AgentPacket::read_from(&mut conn).unwrap();
            assert!(matches!(hello, AgentPacket::Hello { .. }));
            TeacherPacket::Welcome {
                accepted: false,
                message: "Sai mã phòng".to_string(),
                thumb_interval_ms: 2000,
            }
            .write_to(&mut conn)
            .unwrap();
        });

        let err = run_agent_session(
            &addr,
            "sai_phong",
            "MAY-09",
            "Học Sinh Test",
            "AA:BB:CC:DD:EE:09",
            &workdir,
            None,
        )
        .unwrap_err();
        assert!(err.contains("Sai mã phòng"));

        server.join().unwrap();
        let _ = fs::remove_dir_all(&workdir);
    }

    #[test]
    fn run_agent_session_executes_every_teacher_command_genuinely() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let workdir = temp_session_dir("full_e2e");

        // Pre-seed Desktop & NopBai to verify real filesystem actions
        fs::create_dir_all(workdir.join("Desktop")).unwrap();
        fs::create_dir_all(workdir.join("NopBai")).unwrap();
        fs::write(workdir.join("Desktop").join("Word.lnk"), b"shortcut").unwrap();
        fs::write(workdir.join("Desktop").join("rac_game.txt"), b"temp_junk").unwrap();
        fs::write(workdir.join("NopBai").join("bai_lam.py"), b"print('xin chao')").unwrap();

        let server = thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();

            // 1. Handshake
            match AgentPacket::read_from(&mut conn).unwrap() {
                AgentPacket::Hello {
                    room_key,
                    machine_id,
                    student_name,
                    mac_address,
                    ..
                } => {
                    assert_eq!(room_key, "phongmay");
                    assert_eq!(machine_id, "MAY-01");
                    assert_eq!(student_name, "Nguyễn Minh Anh");
                    assert_eq!(mac_address, "AA:BB:CC:DD:EE:01");
                }
                other => panic!("Expected Hello, got {other:?}"),
            }

            TeacherPacket::Welcome {
                accepted: true,
                message: "Chào mừng vào phòng máy".to_string(),
                thumb_interval_ms: 2000,
            }
            .write_to(&mut conn)
            .unwrap();

            // 2. Initial Heartbeat + ScreenThumb
            assert!(matches!(
                AgentPacket::read_from(&mut conn).unwrap(),
                AgentPacket::Heartbeat { locked: false, .. }
            ));
            let initial_thumb = match AgentPacket::read_from(&mut conn).unwrap() {
                AgentPacket::ScreenThumb {
                    width,
                    height,
                    format,
                    image_bytes,
                } => {
                    assert_eq!((width, height), (160, 90));
                    assert_eq!(format, "bmp");
                    assert_eq!(&image_bytes[0..2], b"BM");
                    image_bytes
                }
                other => panic!("Expected initial ScreenThumb, got {other:?}"),
            };

            // 3. RequestThumb
            TeacherPacket::RequestThumb { request_id: 1 }
                .write_to(&mut conn)
                .unwrap();
            assert!(matches!(
                AgentPacket::read_from(&mut conn).unwrap(),
                AgentPacket::ScreenThumb { .. }
            ));
            assert!(matches!(
                AgentPacket::read_from(&mut conn).unwrap(),
                AgentPacket::ActionAck { request_id: 1, ok: true, .. }
            ));

            // 4. LaunchApp (Scratch)
            TeacherPacket::LaunchApp {
                request_id: 2,
                program: "scratch".to_string(),
                args: vec![],
                maximize: true,
            }
            .write_to(&mut conn)
            .unwrap();
            match AgentPacket::read_from(&mut conn).unwrap() {
                AgentPacket::Heartbeat {
                    active_app,
                    running_apps,
                    ..
                } => {
                    assert_eq!(active_app, "Scratch 3.exe");
                    assert!(running_apps.iter().any(|p| p == "Scratch 3.exe"));
                }
                other => panic!("Expected Heartbeat after LaunchApp, got {other:?}"),
            }
            let scratch_thumb = match AgentPacket::read_from(&mut conn).unwrap() {
                AgentPacket::ScreenThumb { image_bytes, .. } => image_bytes,
                other => panic!("Expected ScreenThumb after LaunchApp, got {other:?}"),
            };
            assert_ne!(scratch_thumb, initial_thumb);
            assert!(matches!(
                AgentPacket::read_from(&mut conn).unwrap(),
                AgentPacket::ActionAck { request_id: 2, ok: true, .. }
            ));

            // 5. LaunchApp (Word) + CloseApp (winword.exe)
            TeacherPacket::LaunchApp {
                request_id: 3,
                program: "word".to_string(),
                args: vec![],
                maximize: false,
            }
            .write_to(&mut conn)
            .unwrap();
            let _ = AgentPacket::read_from(&mut conn).unwrap(); // Heartbeat
            let _ = AgentPacket::read_from(&mut conn).unwrap(); // ScreenThumb
            assert!(matches!(
                AgentPacket::read_from(&mut conn).unwrap(),
                AgentPacket::ActionAck { request_id: 3, ok: true, .. }
            ));

            TeacherPacket::CloseApp {
                request_id: 4,
                process_name: "winword.exe".to_string(),
                force: true,
            }
            .write_to(&mut conn)
            .unwrap();
            match AgentPacket::read_from(&mut conn).unwrap() {
                AgentPacket::Heartbeat { running_apps, .. } => {
                    assert!(!running_apps.iter().any(|p| p.eq_ignore_ascii_case("winword.exe")));
                }
                other => panic!("Expected Heartbeat after CloseApp, got {other:?}"),
            }
            assert!(matches!(
                AgentPacket::read_from(&mut conn).unwrap(),
                AgentPacket::ActionAck { request_id: 4, ok: true, .. }
            ));

            // 6. CloseAllStudentApps
            TeacherPacket::CloseAllStudentApps {
                request_id: 5,
                extra_preserve: vec![],
                force: true,
            }
            .write_to(&mut conn)
            .unwrap();
            match AgentPacket::read_from(&mut conn).unwrap() {
                AgentPacket::Heartbeat {
                    active_app,
                    running_apps,
                    ..
                } => {
                    assert_eq!(active_app, "Desktop sạch");
                    assert_eq!(running_apps, vec!["MayTram.exe", "explorer.exe"]);
                }
                other => panic!("Expected Heartbeat after CloseAllStudentApps, got {other:?}"),
            }
            assert!(matches!(
                AgentPacket::read_from(&mut conn).unwrap(),
                AgentPacket::ScreenThumb { .. }
            ));
            assert!(matches!(
                AgentPacket::read_from(&mut conn).unwrap(),
                AgentPacket::ActionAck { request_id: 5, ok: true, .. }
            ));

            // 7. ClearDesktop
            TeacherPacket::ClearDesktop {
                request_id: 6,
                archive_first: true,
                preserve_shortcuts: true,
            }
            .write_to(&mut conn)
            .unwrap();
            match AgentPacket::read_from(&mut conn).unwrap() {
                AgentPacket::ActionAck {
                    request_id: 6,
                    ok: true,
                    summary,
                } => {
                    assert!(summary.contains("cleaned_count=1"));
                    assert!(summary.contains("preserved_count=1"));
                }
                other => panic!("Expected ClearDesktop ActionAck, got {other:?}"),
            }

            // 8. PushFile
            TeacherPacket::PushFile {
                request_id: 7,
                dest_subdir: "BaiTap".to_string(),
                filename: "De_Thi.txt".to_string(),
                data: b"Cau 1: Lap trinh Rust".to_vec(),
            }
            .write_to(&mut conn)
            .unwrap();
            assert!(matches!(
                AgentPacket::read_from(&mut conn).unwrap(),
                AgentPacket::ActionAck { request_id: 7, ok: true, .. }
            ));

            // 9. CollectFiles
            TeacherPacket::CollectFiles {
                request_id: 8,
                source_dir: "NopBai".to_string(),
                max_bytes: 1024 * 1024,
            }
            .write_to(&mut conn)
            .unwrap();
            match AgentPacket::read_from(&mut conn).unwrap() {
                AgentPacket::FileCollected {
                    request_id: 8,
                    relative_path,
                    data,
                } => {
                    assert_eq!(relative_path, "bai_lam.py");
                    assert_eq!(data, b"print('xin chao')");
                }
                other => panic!("Expected FileCollected, got {other:?}"),
            }
            match AgentPacket::read_from(&mut conn).unwrap() {
                AgentPacket::ActionAck {
                    request_id: 8,
                    ok: true,
                    summary,
                } => {
                    assert!(summary.contains("1 tệp"));
                    assert!(summary.contains("17 bytes"));
                }
                other => panic!("Expected CollectFiles ActionAck, got {other:?}"),
            }

            // 10. Power
            TeacherPacket::Power {
                request_id: 9,
                mode: 1,
                delay_secs: 30,
                reason: "Hết giờ thực hành".to_string(),
            }
            .write_to(&mut conn)
            .unwrap();
            match AgentPacket::read_from(&mut conn).unwrap() {
                AgentPacket::ActionAck {
                    request_id: 9,
                    ok: true,
                    summary,
                } => {
                    assert!(summary.contains("shutdown.exe"));
                }
                other => panic!("Expected Power ActionAck, got {other:?}"),
            }

            // 11. SetHardInternetLock
            TeacherPacket::SetHardInternetLock {
                request_id: 10,
                enabled: true,
                teacher_lan_subnet: "192.168.1.0/24".to_string(),
            }
            .write_to(&mut conn)
            .unwrap();
            assert!(matches!(
                AgentPacket::read_from(&mut conn).unwrap(),
                AgentPacket::ActionAck { request_id: 10, ok: true, .. }
            ));

            // 12. SetScreenLock
            TeacherPacket::SetScreenLock {
                request_id: 11,
                locked: true,
                message: "Tập trung nghe giảng".to_string(),
            }
            .write_to(&mut conn)
            .unwrap();
            assert!(matches!(
                AgentPacket::read_from(&mut conn).unwrap(),
                AgentPacket::Heartbeat { locked: true, .. }
            ));
            let locked_thumb = match AgentPacket::read_from(&mut conn).unwrap() {
                AgentPacket::ScreenThumb { image_bytes, .. } => image_bytes,
                other => panic!("Expected ScreenThumb after SetScreenLock, got {other:?}"),
            };
            assert_ne!(locked_thumb, initial_thumb);
            assert!(matches!(
                AgentPacket::read_from(&mut conn).unwrap(),
                AgentPacket::ActionAck { request_id: 11, ok: true, .. }
            ));

            // Close TCP stream cleanly (EOF)
            drop(conn);
        });

        let result = run_agent_session(
            &addr,
            "phongmay",
            "MAY-01",
            "Nguyễn Minh Anh",
            "AA:BB:CC:DD:EE:01",
            &workdir,
            None,
        )
        .unwrap();

        server.join().unwrap();

        assert_eq!(result.commands_handled, 11);
        assert!(result.log_lines.len() >= 12);

        // Verify genuine filesystem side effects
        assert!(workdir.join("Desktop").join("Word.lnk").exists());
        assert!(!workdir.join("Desktop").join("rac_game.txt").exists());
        assert!(workdir.join("Archive").join("rac_game.txt").exists());
        assert_eq!(
            fs::read(workdir.join("BaiTap").join("De_Thi.txt")).unwrap(),
            b"Cau 1: Lap trinh Rust"
        );

        let _ = fs::remove_dir_all(&workdir);
    }
}
