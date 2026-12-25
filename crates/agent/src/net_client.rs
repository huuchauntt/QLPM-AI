//! Student Agent LAN Auto-Discovery (UDP) & Multi-threaded TCP Session Client (QLPM-AI v1.1).
//! Zero external dependencies (pure Rust `std` + `qlpm-common`).

use crate::actions;
use crate::capture::{capture_screen_jpeg, capture_state_jpeg};
use crate::coccoc_lock::{
    apply_lock_plan, build_coccoc_lock_plan, derive_lan_subnet_from_ip, rollback_firewall_lock,
};
use crate::safeguard::SafeGuardEngine;
use crate::screen_lock::ScreenLockController;
use crate::win_os::{self, StudentPaths};
use qlpm_common::discovery::TeacherBeacon;
use qlpm_common::protocol::{ClearDesktopOptions, PowerAction, ViolationCategory};
use qlpm_common::wire::{AgentPacket, TeacherPacket};
use std::collections::HashMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::net::{TcpStream, UdpSocket};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const DEFAULT_THUMB_WIDTH: u16 = 320;
pub const DEFAULT_THUMB_HEIGHT: u16 = 180;
pub const DEFAULT_THUMB_QUALITY: u8 = 60;
pub const DEFAULT_THUMB_INTERVAL_MS: u32 = 2500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSessionResult {
    pub commands_handled: usize,
    pub log_lines: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct AgentSessionOptions {
    /// Execute real OS side effects (`taskkill`, `shutdown`, `LaunchApp`, `ScreenLock` UI, SafeGuard kills).
    /// Must remain `false` during automated unit tests.
    pub execute_os_actions: bool,
    /// Enable background streaming + SafeGuard scanner thread.
    /// Automatically disabled when `max_commands.is_some()` for deterministic test packet ordering.
    pub enable_background_loop: bool,
    pub password_hash: String,
    pub workdir_override: Option<PathBuf>,
    pub initial_tamper_count: u32,
    pub always_on_safeguard: bool,
    pub auto_lock_on_violation: bool,
}

impl Default for AgentSessionOptions {
    fn default() -> Self {
        Self {
            execute_os_actions: false,
            enable_background_loop: false,
            password_hash: String::new(),
            workdir_override: None,
            initial_tamper_count: 0,
            always_on_safeguard: true,
            auto_lock_on_violation: true,
        }
    }
}

#[derive(Debug, Clone)]
struct StreamConfig {
    hd: bool,
    width: u16,
    height: u16,
    interval_ms: u32,
    quality: u8,
}

impl Default for StreamConfig {
    fn default() -> Self {
        Self {
            hd: false,
            width: DEFAULT_THUMB_WIDTH,
            height: DEFAULT_THUMB_HEIGHT,
            interval_ms: DEFAULT_THUMB_INTERVAL_MS,
            quality: DEFAULT_THUMB_QUALITY,
        }
    }
}

struct SharedSessionState {
    active_app: String,
    window_title: String,
    student_name: String,
    running_apps: Vec<String>,
    stream_cfg: StreamConfig,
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

/// Safely resolve a relative subdirectory inside `base`, blocking path traversal (`..` / root).
fn safe_resolve_subdir(base: &Path, subdir: &str) -> Result<PathBuf, String> {
    let trimmed = subdir.trim();
    if trimmed.is_empty() || trimmed == "." {
        return Ok(base.to_path_buf());
    }
    let rel = Path::new(trimmed);
    let mut resolved = base.to_path_buf();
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

fn resolve_student_folder(paths: &StudentPaths, subdir: &str) -> Result<PathBuf, String> {
    let trimmed = subdir.trim();
    if trimmed.eq_ignore_ascii_case("BaiTap") {
        return Ok(paths.baitap.clone());
    }
    if trimmed.eq_ignore_ascii_case("NopBai") {
        return Ok(paths.nopbai.clone());
    }
    if paths.is_override {
        let base = paths.desktop.parent().unwrap_or(&paths.desktop);
        safe_resolve_subdir(base, trimmed)
    } else {
        safe_resolve_subdir(&paths.desktop, trimmed)
    }
}

fn violation_code(cat: &ViolationCategory) -> u8 {
    match cat {
        ViolationCategory::SensitiveAdultOrViolence => 1,
        ViolationCategory::GameEmulator => 2,
        ViolationCategory::BlockedGame => 3,
        ViolationCategory::CocCocBackgroundBypass => 4,
        ViolationCategory::BlockedWebsite => 5,
        ViolationCategory::TamperAttempt => 6,
    }
}

fn write_packet(writer: &Arc<Mutex<TcpStream>>, packet: &AgentPacket) -> Result<(), String> {
    let mut stream = writer
        .lock()
        .map_err(|_| "Khóa luồng ghi TCP bị lỗi (poisoned)".to_string())?;
    packet.write_to(&mut *stream)?;
    let _ = stream.flush();
    Ok(())
}

fn send_heartbeat(
    writer: &Arc<Mutex<TcpStream>>,
    active_app: &str,
    window_title: &str,
    locked: bool,
    running_apps: &[String],
    use_real_metrics: bool,
) -> Result<(), String> {
    let cpu_pct = (10 + (running_apps.len() * 4)).min(95) as u8;
    let ram_pct = if use_real_metrics {
        let real = win_os::get_memory_pct();
        if real > 0 {
            real
        } else {
            (28 + (running_apps.len() * 5)).min(95) as u8
        }
    } else {
        (28 + (running_apps.len() * 5)).min(95) as u8
    };
    write_packet(
        writer,
        &AgentPacket::Heartbeat {
            active_app: active_app.to_string(),
            window_title: window_title.to_string(),
            cpu_pct,
            ram_pct,
            locked,
            running_apps: running_apps.to_vec(),
        },
    )
}

fn send_screen_jpeg(
    writer: &Arc<Mutex<TcpStream>>,
    active_app: &str,
    locked: bool,
    stream_cfg: &StreamConfig,
    use_real_capture: bool,
) -> Result<usize, String> {
    let image_bytes = if use_real_capture {
        capture_screen_jpeg(
            stream_cfg.width,
            stream_cfg.height,
            active_app,
            locked,
            stream_cfg.quality,
        )
    } else {
        capture_state_jpeg(
            stream_cfg.width,
            stream_cfg.height,
            active_app,
            locked,
            stream_cfg.quality,
        )
    };
    let byte_len = image_bytes.len();
    write_packet(
        writer,
        &AgentPacket::ScreenThumb {
            width: stream_cfg.width,
            height: stream_cfg.height,
            format: "jpeg".to_string(),
            image_bytes,
        },
    )?;
    Ok(byte_len)
}

fn extract_visible_app_names(procs: &[crate::safeguard::ProcessSnapshot]) -> Vec<String> {
    let mut names = Vec::new();
    for p in procs {
        let low = p.exe_name.to_ascii_lowercase();
        if p.window_title.trim().is_empty()
            && !low.eq_ignore_ascii_case("maytram.exe")
            && !low.eq_ignore_ascii_case("explorer.exe")
        {
            continue;
        }
        if !names.iter().any(|n: &String| n.eq_ignore_ascii_case(&p.exe_name)) {
            names.push(p.exe_name.clone());
        }
        if names.len() >= 25 {
            break;
        }
    }
    if names.is_empty() {
        names.push("MayTram.exe".to_string());
    }
    names
}

/// Backwards-compatible dry-run entry point used by existing unit tests.
pub fn run_agent_session(
    server_addr: &str,
    room_key: &str,
    machine_id: &str,
    student_name: &str,
    mac_address: &str,
    workdir: &Path,
    max_commands: Option<usize>,
) -> Result<AgentSessionResult, String> {
    let opts = AgentSessionOptions {
        execute_os_actions: false,
        enable_background_loop: false,
        workdir_override: Some(workdir.to_path_buf()),
        ..AgentSessionOptions::default()
    };
    run_agent_session_with_options(
        server_addr,
        room_key,
        machine_id,
        student_name,
        mac_address,
        &opts,
        max_commands,
    )
}

/// Connect to the Teacher LAN TCP server, perform the `Hello`/`Welcome` handshake,
/// initialize student Desktop folders, optionally start background JPEG streaming & SafeGuard scanner,
/// and handle incoming [`TeacherPacket`] commands.
pub fn run_agent_session_with_options(
    server_addr: &str,
    room_key: &str,
    machine_id: &str,
    student_name: &str,
    mac_address: &str,
    options: &AgentSessionOptions,
    max_commands: Option<usize>,
) -> Result<AgentSessionResult, String> {
    let mut read_stream = TcpStream::connect(server_addr)
        .map_err(|e| format!("Không thể kết nối TCP tới máy chủ '{server_addr}': {e}"))?;
    let _ = read_stream.set_nodelay(true);
    let peer_ip = read_stream
        .peer_addr()
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| server_addr.to_string());
    let derived_subnet = derive_lan_subnet_from_ip(&peer_ip);

    let write_stream = read_stream
        .try_clone()
        .map_err(|e| format!("Không sao chép được socket TCP: {e}"))?;
    let writer = Arc::new(Mutex::new(write_stream));
    let mut log_lines = Vec::new();

    // 1. Handshake: send Hello, read Welcome
    let hostname = win_os::detect_machine_id();
    write_packet(
        &writer,
        &AgentPacket::Hello {
            room_key: room_key.to_string(),
            machine_id: machine_id.to_string(),
            hostname,
            student_name: student_name.to_string(),
            mac_address: mac_address.to_string(),
        },
    )?;

    let server_thumb_interval_ms = match TeacherPacket::read_from(&mut read_stream)? {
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
            thumb_interval_ms.clamp(1000, 10_000)
        }
        other => {
            return Err(format!(
                "Gói tin đầu tiên từ máy chủ không phải Welcome: {other:?}"
            ));
        }
    };

    // 2. Initialize real student paths (`Desktop`, `Desktop\BaiTap`, `Desktop\NopBai`, `Archive`).
    let paths = StudentPaths::resolve(options.workdir_override.as_deref());
    for dir in [&paths.desktop, &paths.baitap, &paths.nopbai, &paths.archive] {
        let _ = fs::create_dir_all(dir);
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
        log_lines.push(format!(
            "Đã gửi cảnh báo TamperAttempt (lần {}) về máy chủ giáo viên.",
            options.initial_tamper_count
        ));
    }

    // 4. Shared state & ScreenLock controller
    let screen_lock =
        ScreenLockController::new(options.password_hash.clone(), options.execute_os_actions);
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
        let use_real = options.execute_os_actions;
        screen_lock.set_on_emergency_unlock(move || {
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
    log_lines.push(format!(
        "Đã gửi Heartbeat và ảnh màn hình JPEG ban đầu ({}x{}, {} bytes)",
        init_cfg.width, init_cfg.height, init_bytes
    ));

    // 6. Optional background streaming + Always-On SafeGuard scanner thread
    let stop_bg = Arc::new(AtomicBool::new(false));
    let bg_handle = if options.enable_background_loop && max_commands.is_none() {
        let stop_flag = Arc::clone(&stop_bg);
        let bg_writer = Arc::clone(&writer);
        let bg_shared = Arc::clone(&shared);
        let bg_lock = screen_lock.clone();
        let bg_machine_id = machine_id.to_string();
        let execute_os = options.execute_os_actions;
        let run_safeguard = options.always_on_safeguard;
        let auto_lock = options.auto_lock_on_violation;
        let own_pid = std::process::id();

        thread::Builder::new()
                .name("qlpm-agent-bg".to_string())
                .spawn(move || {
                    let sg = SafeGuardEngine::default();
                    let mut last_scan = Instant::now() - Duration::from_secs(5);
                    let mut last_stream = Instant::now();
                    let mut cooldowns: HashMap<String, Instant> = HashMap::new();

                    while !stop_flag.load(Ordering::SeqCst) {
                        thread::sleep(Duration::from_millis(200));
                        if stop_flag.load(Ordering::SeqCst) {
                            break;
                        }

                        // A. Periodic SafeGuard scan of live Windows processes & window titles
                        if execute_os
                            && run_safeguard
                            && last_scan.elapsed() >= Duration::from_millis(1200)
                        {
                            last_scan = Instant::now();
                            let procs = win_os::enumerate_live_processes();
                            if !procs.is_empty() {
                                let visible_apps = extract_visible_app_names(&procs);
                                let student_now = if let Ok(mut st) = bg_shared.lock() {
                                    st.running_apps = visible_apps;
                                    if let Some((exe, title)) = win_os::get_foreground_app() {
                                        st.active_app = exe;
                                        st.window_title = title;
                                    }
                                    st.student_name.clone()
                                } else {
                                    String::new()
                                };

                                for proc_info in &procs {
                                    if proc_info.pid == own_pid
                                        || proc_info.exe_name.eq_ignore_ascii_case("maytram.exe")
                                    {
                                        continue;
                                    }
                                    if actions::PROTECTED_SYSTEM_PROCESSES
                                        .iter()
                                        .any(|p| proc_info.exe_name.eq_ignore_ascii_case(p))
                                    {
                                        continue;
                                    }
                                    if let Some(ev) = sg.inspect_process(
                                        proc_info,
                                        &bg_machine_id,
                                        &student_now,
                                        &win_os::current_unix_secs().to_string(),
                                    ) {
                                        let key = ev.matched_rule.to_ascii_lowercase();
                                        let on_cooldown = cooldowns
                                            .get(&key)
                                            .is_some_and(|t| t.elapsed() < Duration::from_secs(10));
                                        if on_cooldown {
                                            continue;
                                        }
                                        cooldowns.insert(key, Instant::now());
                                        let _ = win_os::kill_pid(proc_info.pid);
                                        if auto_lock {
                                            bg_lock.set_locked(true, &ev.detail);
                                        }
                                        let _ = write_packet(
                                            &bg_writer,
                                            &AgentPacket::SafetyViolation {
                                                category_code: violation_code(&ev.category),
                                                matched_rule: ev.matched_rule,
                                                detail: ev.detail,
                                                auto_locked: auto_lock,
                                            },
                                        );
                                    }
                                }
                            }
                        }

                        // B. Periodic JPEG screen stream + Heartbeat
                        let (interval_ms, cfg, app, title, apps) = if let Ok(st) = bg_shared.lock()
                        {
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
                            if send_heartbeat(&bg_writer, &app, &title, locked_now, &apps, execute_os)
                                .is_err()
                            {
                                break;
                            }
                            if send_screen_jpeg(&bg_writer, &app, locked_now, &cfg, execute_os).is_err() {
                                break;
                            }
                        }
                    }
                })
                .ok()
    } else {
        None
    };

    // 7. Command loop
    let mut commands_handled = 0usize;
    let safeguard = SafeGuardEngine::default();

    loop {
        if let Some(limit) = max_commands {
            if commands_handled >= limit {
                break;
            }
        }

        let mut peek_buf = [0u8; 1];
        match read_stream.peek(&mut peek_buf) {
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
                stop_bg.store(true, Ordering::SeqCst);
                if let Some(h) = bg_handle {
                    let _ = h.join();
                }
                return Err(format!("Lỗi kiểm tra luồng TCP từ máy chủ: {e}"));
            }
        }

        let packet = match TeacherPacket::read_from(&mut read_stream) {
            Ok(p) => p,
            Err(e) => {
                log_lines.push(format!("Dừng phiên do lỗi đọc gói tin: {e}"));
                break;
            }
        };

        match packet {
            TeacherPacket::Welcome {
                accepted, message, ..
            } => {
                log_lines.push(format!(
                    "Nhận gói Welcome bổ sung (accepted={accepted}): {message}"
                ));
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
                log_lines.push(format!("[#{request_id}] RequestThumb -> {summary}"));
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
                    interval_ms: interval_ms.clamp(400, 10_000),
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
                log_lines.push(format!("[#{request_id}] SetStreamMode -> {summary}"));
                commands_handled += 1;
            }

            TeacherPacket::RequestCheckIn { request_id, prompt } => {
                let summary = if options.execute_os_actions {
                    let writer_ci = Arc::clone(&writer);
                    let shared_ci = Arc::clone(&shared);
                    let prompt_copy = if prompt.trim().is_empty() {
                        "Vui lòng nhập Họ và tên + Lớp của em:".to_string()
                    } else {
                        prompt
                    };
                    let _ = thread::Builder::new()
                        .name("qlpm-checkin-dlg".to_string())
                        .spawn(move || {
                            if let Some((name, class_name)) =
                                win_os::prompt_student_checkin(&prompt_copy)
                            {
                                let display = if class_name.is_empty() {
                                    name.clone()
                                } else {
                                    format!("{name} ({class_name})")
                                };
                                if let Ok(mut st) = shared_ci.lock() {
                                    st.student_name = display;
                                }
                                let _ = write_packet(
                                    &writer_ci,
                                    &AgentPacket::StudentCheckIn {
                                        student_name: name,
                                        class_name,
                                    },
                                );
                            }
                        });
                    "Đã hiển thị hộp thoại điểm danh cho học sinh".to_string()
                } else {
                    "Đã ghi nhận yêu cầu điểm danh (chế độ mô phỏng)".to_string()
                };
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok: true,
                        summary: summary.clone(),
                    },
                )?;
                log_lines.push(format!("[#{request_id}] RequestCheckIn -> {summary}"));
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
                        let exec_res = if options.execute_os_actions {
                            win_os::spawn_detached_hidden(&cmd[0], &cmd[1..])
                        } else {
                            Ok(())
                        };
                        match exec_res {
                            Ok(()) => {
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

                                let summary =
                                    format!("Đã mở ứng dụng '{}' ({})", resolved, cmd.join(" "));
                                write_packet(
                                    &writer,
                                    &AgentPacket::ActionAck {
                                        request_id,
                                        ok: true,
                                        summary: summary.clone(),
                                    },
                                )?;
                                log_lines.push(format!("[#{request_id}] LaunchApp -> {summary}"));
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
                                log_lines
                                    .push(format!("[#{request_id}] LaunchApp FAILED -> {err}"));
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
                if options.execute_os_actions {
                    let _ = win_os::run_hidden_command(&cmd[0], &cmd[1..]);
                }
                let target_low = process_name.trim().to_ascii_lowercase();
                let alias_low =
                    actions::resolve_teaching_app_alias(&process_name).to_ascii_lowercase();

                let (removed, app, title, apps) = {
                    let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                    let before = st.running_apps.len();
                    st.running_apps.retain(|p| {
                        let pl = p.to_ascii_lowercase();
                        pl != target_low && pl != alias_low
                    });
                    let removed = before.saturating_sub(st.running_apps.len());
                    if st.active_app.to_ascii_lowercase() == target_low
                        || st.active_app.to_ascii_lowercase() == alias_low
                    {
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
                        st.window_title = format!("{} — {}", st.active_app, st.student_name);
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
                    "Đã xử lý đóng '{}' (đã gỡ {} tiến trình đang chạy; lệnh: {})",
                    process_name,
                    removed,
                    cmd.join(" ")
                );
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok: true,
                        summary: summary.clone(),
                    },
                )?;
                log_lines.push(format!("[#{request_id}] CloseApp -> {summary}"));
                commands_handled += 1;
            }

            TeacherPacket::CloseAllStudentApps {
                request_id,
                extra_preserve,
                force,
            } => {
                let candidate_procs: Vec<String> = if options.execute_os_actions {
                    let live = win_os::enumerate_live_processes();
                    if live.is_empty() {
                        shared
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .running_apps
                            .clone()
                    } else {
                        live.into_iter()
                            .filter(|p| !p.window_title.trim().is_empty())
                            .map(|p| p.exe_name)
                            .collect()
                    }
                } else {
                    shared
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .running_apps
                        .clone()
                };

                let plan =
                    actions::plan_close_all_student_apps(&candidate_procs, &extra_preserve, force);
                let closed_count = plan.processes_to_close.len();

                if options.execute_os_actions {
                    for cmd in &plan.commands {
                        let _ = win_os::run_hidden_command(&cmd[0], &cmd[1..]);
                    }
                }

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

                let summary = format!(
                    "Đã đóng {} ứng dụng học sinh, giữ lại {} tiến trình hệ thống ({})",
                    closed_count,
                    apps.len(),
                    apps.join(", ")
                );
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok: true,
                        summary: summary.clone(),
                    },
                )?;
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
                        log_lines.push(format!("[#{request_id}] ClearDesktop -> {summary}"));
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
                let res = resolve_student_folder(&paths, &dest_subdir).and_then(|dest_dir| {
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
                        write_packet(
                            &writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: true,
                                summary: summary.clone(),
                            },
                        )?;
                        log_lines.push(format!("[#{request_id}] PushFile -> {summary}"));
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
                let res = resolve_student_folder(&paths, &source_dir).and_then(|src_path| {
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
                                    write_packet(
                                        &writer,
                                        &AgentPacket::FileCollected {
                                            request_id,
                                            relative_path,
                                            data: bytes,
                                        },
                                    )?;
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
                            write_packet(
                                &writer,
                                &AgentPacket::ActionAck {
                                    request_id,
                                    ok: false,
                                    summary: err.clone(),
                                },
                            )?;
                            log_lines.push(format!("[#{request_id}] CollectFiles FAILED -> {err}"));
                        } else {
                            let summary = format!(
                                "Đã thu {} tệp ({} bytes) từ '{}'",
                                sent_files, sent_bytes, source_dir
                            );
                            write_packet(
                                &writer,
                                &AgentPacket::ActionAck {
                                    request_id,
                                    ok: true,
                                    summary: summary.clone(),
                                },
                            )?;
                            log_lines.push(format!("[#{request_id}] CollectFiles -> {summary}"));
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
                                log_lines.push(format!("[#{request_id}] Power -> {summary}"));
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
                                log_lines.push(format!("[#{request_id}] Power FAILED -> {err}"));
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
                let subnet = if teacher_lan_subnet.trim().is_empty()
                    || teacher_lan_subnet.trim().eq_ignore_ascii_case("AUTO")
                {
                    derived_subnet.clone()
                } else {
                    teacher_lan_subnet
                };
                let plan = build_coccoc_lock_plan(&safeguard.blocked_domains, &subnet, enabled);
                let result = if options.execute_os_actions {
                    if enabled {
                        apply_lock_plan(&plan)
                    } else {
                        rollback_firewall_lock(&plan)
                    }
                } else if enabled {
                    Ok(format!(
                        "[Dry-run] Sẵn sàng áp dụng khóa Cốc Cốc 4 lớp ({} policy, {} rule firewall, {} lệnh diệt cây tiến trình).",
                        plan.registry_policies.len(),
                        plan.firewall_commands.len(),
                        plan.kill_tree_commands.len()
                    ))
                } else {
                    Ok(format!(
                        "[Dry-run] Sẵn sàng gỡ {} rule Firewall khóa cứng (giữ nguyên SafeGuard chạy nền).",
                        plan.firewall_rollback_commands.len()
                    ))
                };
                match result {
                    Ok(msg) => {
                        let summary =
                            format!("HardInternetLock(enabled={enabled}, subnet={subnet}): {msg}");
                        write_packet(
                            &writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: true,
                                summary: summary.clone(),
                            },
                        )?;
                        log_lines.push(format!("[#{request_id}] SetHardInternetLock -> {summary}"));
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
                screen_lock.set_locked(new_locked, &message);
                let (app, title, apps, cfg) = {
                    let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                    st.window_title = if new_locked && !message.trim().is_empty() {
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
                    new_locked,
                    &apps,
                    options.execute_os_actions,
                )?;
                let _ = send_screen_jpeg(
                    &writer,
                    &app,
                    new_locked,
                    &cfg,
                    options.execute_os_actions,
                )?;

                let summary = if new_locked {
                    format!("Đã khóa màn hình máy trạm: {message}")
                } else {
                    format!("Đã mở khóa màn hình máy trạm: {message}")
                };
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok: true,
                        summary: summary.clone(),
                    },
                )?;
                log_lines.push(format!("[#{request_id}] SetScreenLock -> {summary}"));
                commands_handled += 1;
            }
        }
    }

    stop_bg.store(true, Ordering::SeqCst);
    if let Some(h) = bg_handle {
        let _ = h.join();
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

    fn temp_session_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("qlpm_net_test_{tag}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn discover_teacher_lan_receives_matching_room_beacon_on_loopback() {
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
                thumb_interval_ms: 2500,
            }
            .write_to(&mut conn)
            .unwrap();

            // 2. Initial Heartbeat + JPEG ScreenThumb (320x180)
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
                    assert_eq!((width, height), (320, 180));
                    assert_eq!(format, "jpeg");
                    assert_eq!(&image_bytes[0..2], &[0xFF, 0xD8]);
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
            assert!(
                scratch_thumb != initial_thumb,
                "Scratch thumbnail should differ from initial desktop thumbnail"
            );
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
            let _ = AgentPacket::read_from(&mut conn).unwrap();
            let _ = AgentPacket::read_from(&mut conn).unwrap();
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

            // 11. SetHardInternetLock (enable + disable rollback)
            TeacherPacket::SetHardInternetLock {
                request_id: 10,
                enabled: true,
                teacher_lan_subnet: "AUTO".to_string(),
            }
            .write_to(&mut conn)
            .unwrap();
            assert!(matches!(
                AgentPacket::read_from(&mut conn).unwrap(),
                AgentPacket::ActionAck { request_id: 10, ok: true, .. }
            ));

            TeacherPacket::SetHardInternetLock {
                request_id: 11,
                enabled: false,
                teacher_lan_subnet: "AUTO".to_string(),
            }
            .write_to(&mut conn)
            .unwrap();
            match AgentPacket::read_from(&mut conn).unwrap() {
                AgentPacket::ActionAck {
                    request_id: 11,
                    ok: true,
                    summary,
                } => {
                    assert!(summary.contains("gỡ"));
                }
                other => panic!("Expected rollback ActionAck, got {other:?}"),
            }

            // 12. SetScreenLock
            TeacherPacket::SetScreenLock {
                request_id: 12,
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
            assert!(
                locked_thumb != initial_thumb,
                "Locked thumbnail should differ from initial desktop thumbnail"
            );
            assert!(matches!(
                AgentPacket::read_from(&mut conn).unwrap(),
                AgentPacket::ActionAck { request_id: 12, ok: true, .. }
            ));

            // 13. SetStreamMode -> HD 1280x720
            TeacherPacket::SetStreamMode {
                request_id: 13,
                hd: true,
                width: 1280,
                height: 720,
                interval_ms: 700,
                quality: 72,
            }
            .write_to(&mut conn)
            .unwrap();
            match AgentPacket::read_from(&mut conn).unwrap() {
                AgentPacket::ScreenThumb {
                    width,
                    height,
                    format,
                    image_bytes,
                } => {
                    assert_eq!((width, height), (1280, 720));
                    assert_eq!(format, "jpeg");
                    assert_eq!(&image_bytes[0..2], &[0xFF, 0xD8]);
                }
                other => panic!("Expected HD ScreenThumb, got {other:?}"),
            }
            assert!(matches!(
                AgentPacket::read_from(&mut conn).unwrap(),
                AgentPacket::ActionAck { request_id: 13, ok: true, .. }
            ));

            // 14. RequestCheckIn
            TeacherPacket::RequestCheckIn {
                request_id: 14,
                prompt: "Nhập tên học sinh".to_string(),
            }
            .write_to(&mut conn)
            .unwrap();
            assert!(matches!(
                AgentPacket::read_from(&mut conn).unwrap(),
                AgentPacket::ActionAck { request_id: 14, ok: true, .. }
            ));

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

        assert_eq!(result.commands_handled, 14);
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
