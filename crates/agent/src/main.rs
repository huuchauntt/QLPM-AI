//! QLPM-AI v1.1 — Student Workstation Agent (`MayTram`).
//! Modes:
//!   --selftest
//!   --watchdog [--config <path>]
//!   --worker [--config <path>] [--tamper-alert <N>]
//!   --connect <ip:port> [--room <key>] [--id <id>] [--student <name>] [--mac <mac>] [--workdir <dir>] [--dry-run-os] [--live-loop] [--tamper-alert <N>]
//!   --discover [--room <key>] [--udp-port <port>] [--timeout-ms <ms>] ...

#![allow(clashing_extern_declarations)]
pub mod actions;
pub mod broadcast_audio;
pub mod broadcast_viewer;
pub mod capture;
pub mod classroom_ui;
pub mod coccoc_lock;
pub mod config;
pub mod exam_practical;
pub mod exam_ui;
pub mod jpeg;
pub mod net_client;
pub mod remote_input;
pub mod safeguard;
pub mod screen_lock;
pub mod self_update;
pub mod tray;
pub mod usb_lock;
pub mod win_os;

use coccoc_lock::{build_coccoc_lock_plan, derive_lan_subnet_from_ip};
use config::AgentConfig;
use net_client::{start_always_on_safeguard, AgentSessionOptions, SharedRulesState};
use qlpm_common::agent_status::{write_agent_status, AgentStatus};
use qlpm_common::crypto::random_bytes;
use qlpm_common::discovery::DEFAULT_UDP_DISCOVERY_PORT;
use safeguard::SafeGuardEngine;
use screen_lock::shared_controller;
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

fn parse_flag_value(args: &[String], flag: &str) -> Option<String> {
    args.windows(2).find_map(|w| {
        if w[0] == flag {
            Some(w[1].clone())
        } else {
            None
        }
    })
}

fn default_config_path(args: &[String]) -> PathBuf {
    if let Some(p) = parse_flag_value(args, "--config") {
        return PathBuf::from(p);
    }
    if let Ok(env_p) = std::env::var("QLPM_AGENT_CONFIG") {
        if !env_p.trim().is_empty() {
            return PathBuf::from(env_p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let cand = dir.join("agent_config.conf");
            if cand.exists() {
                return cand;
            }
        }
    }
    PathBuf::from("agent_config.conf")
}

/// Load config for the production worker. Fail-closed (C12): a missing or
/// invalid config (weak/default room secret, empty password hash — enforced
/// by `config.rs`) must never silently fall back to a known default room.
fn load_agent_config(path: &PathBuf) -> Result<AgentConfig, String> {
    AgentConfig::load_from_file(path)
}

/// CLI/manual modes only: config is optional there because the room secret is
/// passed explicitly with `--room`; defaults carry no secret.
fn load_agent_config_optional(path: &PathBuf) -> AgentConfig {
    AgentConfig::load_from_file(path).unwrap_or(AgentConfig {
        room_key: String::new(),
        server_ip: "AUTO".to_string(),
        last_teacher_ip: String::new(),
        tcp_port: 45450,
        udp_port: DEFAULT_UDP_DISCOVERY_PORT,
        uninstall_password_hash: String::new(),
        watchdog_enabled: true,
        always_on_safeguard: true,
        auto_lock_on_violation: true,
        mac_address: String::new(),
        device_token: String::new(),
        update_public_key: String::new(),
    })
}

/// Exponential reconnect backoff with jitter (C12): 1, 2, 4, ... capped at
/// 30 s plus up to 1 s of jitter so 30 workstations do not reconnect in sync.
fn reconnect_backoff(attempt: u32) -> Duration {
    let base_secs = 1u64 << attempt.min(5);
    let jitter_ms = u64::from(random_bytes(2)[0]) * 4; // 0..=1020 ms
    Duration::from_secs(base_secs.min(30)) + Duration::from_millis(jitter_ms)
}

/// One watchdog per interactive session. The Scheduled Task
/// (IgnoreNew) and the installer's direct-launch fallback can race;
/// without this guard two watchdogs would fight over one machine_id.
#[cfg(windows)]
fn acquire_watchdog_mutex() -> Option<*mut core::ffi::c_void> {
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(
            attrs: *mut core::ffi::c_void,
            initial_owner: i32,
            name: *const u16,
        ) -> *mut core::ffi::c_void;
        fn GetLastError() -> u32;
        fn CloseHandle(handle: *mut core::ffi::c_void) -> i32;
    }
    let name: Vec<u16> = "Local\\QLPM-AI-MayTram-Watchdog\0".encode_utf16().collect();
    unsafe {
        let handle = CreateMutexW(core::ptr::null_mut(), 0, name.as_ptr());
        if handle.is_null() {
            // Access-denied opening a mutex created at higher integrity
            // is not proof of a duplicate in this session; do not kill
            // the agent (and its tray icon) over it.
            return Some(core::ptr::null_mut());
        }
        if GetLastError() == 183 {
            CloseHandle(handle);
            return None;
        }
        Some(handle)
    }
}

fn run_watchdog(args: &[String]) {
    win_os::hide_console_if_windows();
    let cfg_path = default_config_path(args);
    #[cfg(windows)]
    let _watchdog_mutex = match acquire_watchdog_mutex() {
        Some(handle) => handle,
        None => {
            agent_log(&cfg_path, "Một watchdog QLPM-AI khác đã chạy trong phiên đăng nhập này; bản vừa mở tự dừng để tránh trùng máy.");
            return;
        }
    };
    {
        let dir = cfg_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData\QLPM-AI"));
        std::thread::spawn(move || tray::run_tray(dir));
    }
    agent_log(&cfg_path, &format!("Watchdog QLPM-AI khởi chạy: pid={}, session={:?}; đang tạo biểu tượng khay hệ thống và worker.", std::process::id(), qlpm_common::agent_status::current_session_id()));
    let exe_path = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return,
    };

    let mut tamper_count: u32 = 0;
    let mut restart_delay_secs: u64 = 1;
    loop {
        let mut child_cmd = Command::new(&exe_path);
        child_cmd
            .arg("--worker")
            .arg("--config")
            .arg(&cfg_path)
            .env("QLPM_TRAY_OWNED", "1")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        if tamper_count > 0 {
            child_cmd
                .arg("--tamper-alert")
                .arg(tamper_count.to_string());
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            child_cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let started = Instant::now();
        match child_cmd.status() {
            Ok(status) if status.success() => break,
            Ok(status) => {
                tamper_count = tamper_count.saturating_add(1);
                agent_log(&cfg_path, &format!("Worker MayTram thoát với mã {:?}; watchdog khởi động lại sau {restart_delay_secs} giây.", status.code()));
                if started.elapsed() >= Duration::from_secs(60) {
                    restart_delay_secs = 1;
                }
                thread::sleep(Duration::from_secs(restart_delay_secs));
                restart_delay_secs = (restart_delay_secs * 2).min(30);
            }
            Err(e) => {
                tamper_count = tamper_count.saturating_add(1);
                agent_log(&cfg_path, &format!("Watchdog không khởi chạy được worker: {e}; thử lại sau {restart_delay_secs} giây."));
                thread::sleep(Duration::from_secs(restart_delay_secs));
                restart_delay_secs = (restart_delay_secs * 2).min(30);
            }
        }
    }
}

/// Append one line to logs/agent.log beside the config (installer ACLs
/// the logs folder writable by Users). Never logs the room code.
fn agent_log(cfg_path: &PathBuf, message: &str) {
    use std::io::Write;
    let Some(dir) = cfg_path.parent() else { return };
    let logs = dir.join("logs");
    let _ = std::fs::create_dir_all(&logs);
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs.join("agent.log"))
    {
        let _ = writeln!(f, "[{secs}] {message}");
    }
    // Never panic on a closed stderr: logging must not kill the agent.
    let _ = writeln!(std::io::stderr(), "[MayTram] {message}");
}

fn write_status(
    cfg_path: &PathBuf,
    state: &str,
    machine_id: &str,
    teacher_addr: &str,
    detail: &str,
) {
    write_agent_status(
        cfg_path,
        &AgentStatus::new(state, machine_id, teacher_addr, detail),
    );
}

fn fallback_teacher_addr(last_teacher_ip: &str, tcp_port: u16) -> Option<String> {
    let ip = last_teacher_ip.trim();
    if ip.is_empty() || ip.eq_ignore_ascii_case("AUTO") {
        None
    } else {
        Some(format!("{ip}:{tcp_port}"))
    }
}

fn remembered_teacher_ip(cfg: &AgentConfig, cfg_path: &PathBuf) -> String {
    if !cfg.last_teacher_ip.trim().is_empty() {
        return cfg.last_teacher_ip.trim().to_string();
    }
    // The public config is read-only for Users, so a successful session
    // cannot rewrite it. The status record in logs/ is writable and keeps
    // the last authenticated teacher address across reboots.
    let status_path = qlpm_common::agent_status::status_path_for_config(cfg_path);
    std::fs::read_to_string(status_path)
        .ok()
        .and_then(|raw| qlpm_common::agent_status::AgentStatus::decode(&raw))
        .and_then(|st| {
            st.teacher_addr
                .rsplit_once(':')
                .map(|(ip, _)| ip.trim().to_string())
        })
        .filter(|ip| !ip.is_empty())
        .unwrap_or_default()
}

/// Teacher LAN subnet for the startup default Cốc Cốc firewall: fixed
/// server IP first, then the remembered teacher IP, else the /24 fallback
/// inside `derive_lan_subnet_from_ip`. On connect the session reconciles
/// again with the real peer subnet and rebuilds the rules if it differs.
fn default_lock_subnet(cfg: &AgentConfig, last_teacher_ip: &str) -> String {
    let fixed = cfg.server_ip.trim();
    if !fixed.is_empty() && !fixed.eq_ignore_ascii_case("AUTO") {
        return derive_lan_subnet_from_ip(fixed);
    }
    derive_lan_subnet_from_ip(last_teacher_ip)
}

fn run_worker(args: &[String]) {
    win_os::hide_console_if_windows();
    let cfg_path = default_config_path(args);
    if std::env::var_os("QLPM_TRAY_OWNED").is_none() {
        // Direct worker launch (shortcut/manual) must still show presence;
        // watchdog-launched workers skip this because watchdog owns tray.
        let dir = cfg_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData\QLPM-AI"));
        std::thread::spawn(move || tray::run_tray(dir));
    }
    // Let policy backup / unlock log live beside the real config file.
    std::env::set_var("QLPM_AGENT_CONFIG", &cfg_path);
    let cfg = match load_agent_config(&cfg_path) {
        Ok(cfg) => cfg,
        Err(err) => {
            // Fail-closed (C12): never run with a default/weak room secret or
            // no emergency password. Exit 0 so the watchdog does not restart
            // us in a tight loop; the teacher must fix the installation.
            agent_log(
                &cfg_path,
                &format!("Cấu hình không hợp lệ, dừng agent: {err}"),
            );
            write_status(
                &cfg_path,
                "config_error",
                &win_os::detect_machine_id(),
                "",
                &err,
            );
            // Non-zero so the task/watchdog do not record a false success;
            // watchdog backs off instead of respawning every second.
            std::process::exit(78);
        }
    };

    // Default locks are always on (teacher's standing rule, no asking):
    // the Cốc Cốc policy/firewall and the Always-On SafeGuard scanner are
    // applied at agent startup below, before discovery, with backup +
    // rollback (see coccoc_lock). Only a teacher SetRules packet may turn
    // a rule off; the legacy always_on_safeguard=false config value no
    // longer disables enforcement.

    // C6: one screen-lock controller for the whole process, shared by every
    // network session across reconnects.
    let screen_lock = shared_controller(&cfg.uninstall_password_hash, true);

    let machine_id = win_os::detect_machine_id();
    write_status(
        &cfg_path,
        "starting",
        &machine_id,
        "",
        "Agent đã khởi chạy trong phiên người dùng, đang dò máy giáo viên.",
    );
    agent_log(
        &cfg_path,
        &format!(
            "Agent khởi chạy: machine_id={machine_id}, pid={}, session={:?}.",
            std::process::id(),
            qlpm_common::agent_status::current_session_id()
        ),
    );
    let student_name = win_os::detect_student_name();
    let mac = if !cfg.mac_address.trim().is_empty()
        && !cfg.mac_address.eq_ignore_ascii_case("AUTO_DETECT")
    {
        cfg.mac_address.clone()
    } else {
        win_os::detect_mac_address()
    };

    // Process-wide default-lock enforcement, started before discovery so
    // game/emulator/sensitive-keyword and Cốc Cốc rules hold even while
    // the teacher PC is off or unreachable. The automatic application
    // does not kill an already-open Cốc Cốc (unsaved work); policy +
    // firewall block new outside-LAN connections and background mode.
    let shared_rules = SharedRulesState::new();
    shared_rules.set_student_name(&student_name);
    if !cfg.always_on_safeguard {
        agent_log(&cfg_path, "always_on_safeguard=false trong cấu hình cũ bị bỏ qua: khóa mặc định luôn bật, chỉ giáo viên tắt được qua SetRules.");
    }
    let safeguard_running = start_always_on_safeguard(
        &shared_rules,
        std::sync::Arc::clone(&screen_lock),
        machine_id.clone(),
        cfg.auto_lock_on_violation,
    );
    {
        let subnet = default_lock_subnet(&cfg, &remembered_teacher_ip(&cfg, &cfg_path));
        let (ok, detail) = shared_rules.reconcile_desired_browser_lock(&subnet, true, false);
        agent_log(
            &cfg_path,
            &format!(
                "Khóa mặc định khi khởi động{}: SafeGuard scanner chạy={safeguard_running} (app_lock + từ khóa nhạy cảm bật); coccoc_lock subnet={subnet}: {detail}",
                if ok { "" } else { " LỖI (sẽ thử lại khi kết nối)" }
            ),
        );
    }

    // Khóa USB bền vững: áp lại ngay khi agent khởi động (kể cả học sinh
    // khác đăng nhập có HKCU khác), trước khi dò máy giáo viên. Lỗi được
    // ghi log và báo lại qua UsbLockStatus khi kết nối; không chặn agent.
    {
        let usb_state_path = usb_lock::usb_state_path(None);
        if let Some(outcome) = usb_lock::reapply_saved_usb_lock(&usb_state_path, true) {
            agent_log(
                &cfg_path,
                &format!(
                    "Áp lại khóa USB đã lưu khi khởi động{}: {}",
                    if outcome.ok { "" } else { " LỖI" },
                    outcome.summary
                ),
            );
        }
    }

    let mut pending_tamper: u32 = parse_flag_value(args, "--tamper-alert")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);

    // Beacon nonces already used by this process (anti-replay, C1) and the
    // reconnect backoff ladder (C12) live across sessions.
    let mut seen_beacon_nonces: HashSet<String> = HashSet::new();
    let mut reconnect_attempt: u32 = 0;
    let mut last_teacher_ip = remembered_teacher_ip(&cfg, &cfg_path);

    loop {
        // Keep default enforcement alive while disconnected: restart the
        // scanner if its thread ever failed to spawn, and retry a failed
        // default browser-lock apply (desired state is retained).
        let _ = start_always_on_safeguard(
            &shared_rules,
            std::sync::Arc::clone(&screen_lock),
            machine_id.clone(),
            cfg.auto_lock_on_violation,
        );
        let desired = shared_rules.desired_rules();
        let applied = shared_rules.applied_browser_lock();
        if applied.is_none()
            || applied.map(|a| (a.internet_lock, a.coccoc_lock))
                != Some((desired.internet_lock, desired.coccoc_lock))
        {
            let subnet = default_lock_subnet(&cfg, &last_teacher_ip);
            let (ok, detail) = shared_rules.reconcile_desired_browser_lock(&subnet, true, false);
            if !ok {
                agent_log(
                    &cfg_path,
                    &format!("Thử lại khóa mặc định chưa được: {detail}"),
                );
            }
        }
        let server_addr = if cfg.server_ip.trim().is_empty()
            || cfg.server_ip.trim().eq_ignore_ascii_case("AUTO")
        {
            match net_client::discover_teacher_lan(
                &cfg.room_key,
                cfg.udp_port,
                Duration::from_secs(5),
                &mut seen_beacon_nonces,
            ) {
                Ok((ip, port, _label)) => {
                    last_teacher_ip = ip.clone();
                    agent_log(
                        &cfg_path,
                        &format!("Đã dò thấy máy giáo viên {ip}:{port}, đang kết nối..."),
                    );
                    write_status(
                        &cfg_path,
                        "connecting",
                        &machine_id,
                        &format!("{ip}:{port}"),
                        "Đã dò thấy máy giáo viên, đang xác thực.",
                    );
                    format!("{ip}:{port}")
                }
                Err(err) => {
                    if let Some(addr) = fallback_teacher_addr(&last_teacher_ip, cfg.tcp_port) {
                        // Same active-probe discovery as the installer just
                        // failed (often wrong/old room key, so the signed
                        // beacon cannot verify). Dial the teacher selected
                        // at install / last authenticated directly: TCP +
                        // handshake still authenticate fully, and a wrong
                        // room key now produces a visible teacher-side
                        // rejection instead of silent UDP failure.
                        agent_log(&cfg_path, &format!("Dò phòng chưa được ({err}); thử địa chỉ máy giáo viên đã lưu {addr}..."));
                        write_status(&cfg_path, "connecting", &machine_id, &addr, &format!("Dò phòng chưa được: {err} Đang thử địa chỉ máy giáo viên đã lưu {addr}."));
                        addr
                    } else {
                        agent_log(&cfg_path, &format!("Chưa kết nối được: {err} Kiểm tra: máy giáo viên đã mở chương trình chưa, hai máy cùng mạng LAN/Wi-Fi chưa, mã phòng đã đúng chưa."));
                        write_status(&cfg_path, "discovering", &machine_id, "", &err.to_string());
                        thread::sleep(reconnect_backoff(reconnect_attempt));
                        reconnect_attempt = reconnect_attempt.saturating_add(1);
                        continue;
                    }
                }
            }
        } else {
            // Fixed teacher IP: still fully authenticated by the handshake.
            format!("{}:{}", cfg.server_ip.trim(), cfg.tcp_port)
        };

        let opts = AgentSessionOptions {
            execute_os_actions: true,
            enable_background_loop: true,
            password_hash: cfg.uninstall_password_hash.clone(),
            device_token: cfg.device_token.clone(),
            update_public_key: cfg.update_public_key.clone(),
            workdir_override: None,
            initial_tamper_count: pending_tamper,
            always_on_safeguard: cfg.always_on_safeguard,
            auto_lock_on_violation: cfg.auto_lock_on_violation,
            shared_rules: Some(std::sync::Arc::clone(&shared_rules)),
            screen_lock: Some(std::sync::Arc::clone(&screen_lock)),
            on_authenticated: Some(std::sync::Arc::new({
                let cfg_path = cfg_path.clone();
                let machine_id = machine_id.clone();
                move |addr: &str| {
                    write_status(
                        &cfg_path,
                        "connected",
                        &machine_id,
                        addr,
                        "Máy giáo viên đã chấp nhận xác thực; máy phải hiện trong lưới giám sát.",
                    );
                    agent_log(
                        &cfg_path,
                        &format!("Đã kết nối và xác thực thành công với máy giáo viên {addr}."),
                    );
                }
            })),
        };

        let session_started = Instant::now();
        let session_res = net_client::run_agent_session_with_options(
            &server_addr,
            &cfg.room_key,
            &machine_id,
            &student_name,
            &mac,
            &opts,
            None,
        );
        match &session_res {
            Ok(_) => {
                agent_log(
                    &cfg_path,
                    &format!("Phiên kết nối tới {server_addr} đã kết thúc."),
                );
                write_status(
                    &cfg_path,
                    "disconnected",
                    &machine_id,
                    &server_addr,
                    "Phiên kết nối đã kết thúc, agent sẽ tự kết nối lại.",
                );
            }
            Err(err) => {
                agent_log(
                    &cfg_path,
                    &format!("Kết nối tới {server_addr} thất bại: {err}"),
                );
                write_status(&cfg_path, "connect_error", &machine_id, &server_addr, err);
            }
        }
        pending_tamper = 0;
        // A session that stayed up a while resets the backoff ladder; a
        // flapping connection backs off exponentially with jitter.
        if session_res.is_ok() && session_started.elapsed() >= Duration::from_secs(60) {
            reconnect_attempt = 0;
        } else {
            reconnect_attempt = reconnect_attempt.saturating_add(1);
        }
        thread::sleep(reconnect_backoff(reconnect_attempt));
    }
}

/// Chuỗi dự phòng DPI awareness theo thứ tự thử: context -4
/// (PER_MONITOR_AWARE_V2, Windows 10 1703+) thất bại thì -3
/// (PER_MONITOR_AWARE, Windows 10 1607), rồi shcore
/// `SetProcessDpiAwareness(2)` (Windows 8.1+), cuối cùng user32
/// `SetProcessDPIAware` (Vista+). Trước đây -4 thất bại là dừng hẳn,
/// máy Windows 10 1607 (có API context nhưng chưa có V2) không được
/// mức awareness nào.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DpiAwarenessStep {
    Context(isize),
    ShcorePerMonitor,
    SystemAware,
}

pub fn dpi_awareness_fallback_chain() -> [DpiAwarenessStep; 4] {
    [
        DpiAwarenessStep::Context(-4),
        DpiAwarenessStep::Context(-3),
        DpiAwarenessStep::ShcorePerMonitor,
        DpiAwarenessStep::SystemAware,
    ]
}

/// `LOAD_LIBRARY_SEARCH_SYSTEM32`: DLL hệ thống chỉ được nạp từ
/// System32, không tìm trong thư mục exe/thư mục hiện tại/PATH. Nạp
/// `shcore.dll`/`user32.dll` bằng tên trần với thứ tự tìm kiếm mặc
/// định là đường DLL planting nếu thư mục cài đặt ghi được.
pub const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

/// Bước nào mới cần nạp `shcore.dll`: chỉ bước dự phòng shcore.
/// Máy đã đạt context -4/-3 không nạp shcore chút nào.
pub fn dpi_step_needs_shcore(step: DpiAwarenessStep) -> bool {
    matches!(step, DpiAwarenessStep::ShcorePerMonitor)
}

fn main() {
    // Per-monitor DPI awareness V2 ngay đầu tiến trình, trước mọi cửa sổ
    // (overlay khóa/điểm danh/bong bóng/tray): tọa độ/kích thước không
    // bị Windows co giãn mờ trên màn hình DPI cao.
    #[cfg(windows)]
    enable_dpi_awareness();
    // Common-Controls 6 (theo dependency trong app.manifest) ngay sau
    // DPI, vẫn trước mọi cửa sổ: điều khiển có chủ đề Windows và
    // EM_SETCUEBANNER (chữ gợi ý ô điểm danh) mới hiện — manifest một
    // mình chưa nạp comctl32.
    #[cfg(windows)]
    enable_common_controls();

    /// Nạp comctl32 chỉ từ System32 (chống DLL sideloading cạnh .exe)
    /// rồi InitCommonControlsEx(ICC_STANDARD_CLASSES), nạp động để
    /// Windows cũ không lỗi khởi động. Thất bại thì bỏ qua: điều
    /// khiển vẫn dùng được, chỉ kém đẹp và mất chữ gợi ý.
    #[cfg(windows)]
    fn enable_common_controls() {
        use std::ffi::c_void;
        #[link(name = "kernel32")]
        extern "system" {
            fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
            fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
        }
        #[repr(C)]
        struct InitCommonControlsEx {
            dw_size: u32,
            dw_icc: u32,
        }
        const ICC_STANDARD_CLASSES: u32 = 0x0000_4000;
        fn wide(s: &str) -> Vec<u16> {
            s.encode_utf16().chain(std::iter::once(0)).collect()
        }
        unsafe {
            let comctl32 = LoadLibraryExW(
                wide("comctl32.dll").as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if comctl32.is_null() {
                return;
            }
            let proc = GetProcAddress(comctl32, b"InitCommonControlsEx\0".as_ptr());
            if proc.is_null() {
                return;
            }
            let init: unsafe extern "system" fn(*const InitCommonControlsEx) -> i32 =
                std::mem::transmute(proc);
            let args = InitCommonControlsEx {
                dw_size: std::mem::size_of::<InitCommonControlsEx>() as u32,
                dw_icc: ICC_STANDARD_CLASSES,
            };
            let _ = init(&args);
        }
    }

    /// Bật DPI awareness theo mức tốt nhất Windows hiện tại hỗ trợ, nạp
    /// động qua GetProcAddress: import tĩnh
    /// `SetProcessDpiAwarenessContext` (Windows 10 1703+) làm chương
    /// trình không khởi động được trên Windows 7/8.1/10 cũ (lỗi thiếu
    /// entry point ngay khi nạp exe). Dự phòng lần lượt theo
    /// [`dpi_awareness_fallback_chain`]: context -4 (V2) -> context -3
    /// (per-monitor) -> `SetProcessDpiAwareness` (shcore.dll,
    /// Windows 8.1+) -> `SetProcessDPIAware` (user32, Vista+). Mỗi
    /// bước chỉ dừng khi thật sự thành công; thất bại do manifest đã
    /// đặt awareness thì các bước sau cũng thất bại vô hại.
    #[cfg(windows)]
    fn enable_dpi_awareness() {
        use std::ffi::c_void;
        #[link(name = "kernel32")]
        extern "system" {
            fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
            fn LoadLibraryW(name: *const u16) -> *mut c_void;
            fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
            fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
        }
        fn wide(s: &str) -> Vec<u16> {
            s.encode_utf16().chain(std::iter::once(0)).collect()
        }
        /// Nạp DLL hệ thống chỉ từ System32: trước hết
        /// `LoadLibraryExW` + `LOAD_LIBRARY_SEARCH_SYSTEM32`
        /// (Windows 8+/7 đã vá KB2533623). Windows cũ hơn không hỗ
        /// trợ cờ này thì nạp bằng đường dẫn tuyệt đối
        /// `<System32>\<name>` — vẫn không bao giờ tìm theo tên
        /// trần trong thư mục exe/hiện tại/PATH.
        unsafe fn load_system_dll(name: &str) -> *mut c_void {
            let module = LoadLibraryExW(
                wide(name).as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if !module.is_null() {
                return module;
            }
            let mut buffer = vec![0u16; 512];
            let len = GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) as usize;
            if len == 0 || len >= buffer.len() {
                return std::ptr::null_mut();
            }
            buffer.truncate(len);
            let mut path = String::from_utf16_lossy(&buffer);
            if !path.ends_with('\\') {
                path.push('\\');
            }
            path.push_str(name);
            LoadLibraryW(wide(&path).as_ptr())
        }
        unsafe {
            // user32 cần ngay cho bước context đầu tiên; shcore chỉ
            // nạp lười khi chuỗi dự phòng thật sự tới bước shcore.
            let user32 = load_system_dll("user32.dll");
            let mut shcore: *mut c_void = std::ptr::null_mut();
            for step in dpi_awareness_fallback_chain() {
                let done = match step {
                    DpiAwarenessStep::Context(context) => {
                        if user32.is_null() {
                            false
                        } else {
                            let proc =
                                GetProcAddress(user32, b"SetProcessDpiAwarenessContext\0".as_ptr());
                            if proc.is_null() {
                                false
                            } else {
                                let set_context: unsafe extern "system" fn(isize) -> i32 =
                                    std::mem::transmute(proc);
                                set_context(context) != 0
                            }
                        }
                    }
                    DpiAwarenessStep::ShcorePerMonitor => {
                        if dpi_step_needs_shcore(step) && shcore.is_null() {
                            shcore = load_system_dll("shcore.dll");
                        }
                        if shcore.is_null() {
                            false
                        } else {
                            let proc = GetProcAddress(shcore, b"SetProcessDpiAwareness\0".as_ptr());
                            if proc.is_null() {
                                false
                            } else {
                                let set_awareness: unsafe extern "system" fn(i32) -> i32 =
                                    std::mem::transmute(proc);
                                // PROCESS_PER_MONITOR_DPI_AWARE = 2, HRESULT >= 0 là đạt.
                                set_awareness(2) >= 0
                            }
                        }
                    }
                    DpiAwarenessStep::SystemAware => {
                        if user32.is_null() {
                            false
                        } else {
                            let proc = GetProcAddress(user32, b"SetProcessDPIAware\0".as_ptr());
                            if proc.is_null() {
                                false
                            } else {
                                let set_aware: unsafe extern "system" fn() -> i32 =
                                    std::mem::transmute(proc);
                                set_aware() != 0
                            }
                        }
                    }
                };
                if done {
                    return;
                }
            }
        }
    }
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--selftest") {
        // Selftest chỉ dựng kế hoạch và mô tả, TUYỆT ĐỐI không áp
        // policy/firewall/kill thật lên máy đang chạy thử.
        let sg = SafeGuardEngine::default();
        let (msg, rb_msg) =
            match build_coccoc_lock_plan(&sg.blocked_domains, "192.168.1.0/24", true) {
                Ok(plan) => (
                    format!(
                        "[Dry-run selftest] Kế hoạch khóa: {} policy registry, {} rule firewall, đóng trình duyệt: {} (chưa áp dụng thật)",
                        plan.registry_policies.len(),
                        plan.firewall_add_commands.len(),
                        plan.kill_image_names.join(", ")
                    ),
                    format!(
                        "[Dry-run selftest] Kế hoạch hoàn nguyên: {} lệnh xóa rule firewall + khôi phục policy từ bản sao lưu (chưa chạy thật)",
                        plan.firewall_delete_commands.len()
                    ),
                ),
                Err(e) => (e.clone(), e),
            };
        let bmp = capture::capture_screen_thumbnail(160, 90, "Desktop sạch", false);
        let jpg = capture::capture_screen_jpeg(320, 180, "Desktop sạch", false, 60);
        println!("[QLPM-AI v{} · MayTram SelfTest OK]", env!("CARGO_PKG_VERSION"));
        println!(
            "- Always-On SafeGuard: {} từ khóa nhạy cảm, {} giả lập, {} game",
            sg.sensitive_keywords.len(),
            sg.emulator_processes.len(),
            sg.game_processes.len()
        );
        println!("- Khóa Internet cứng (chỉ kế hoạch, không áp thật): {msg}");
        println!("- Hoàn nguyên firewall + policy (chỉ kế hoạch): {rb_msg}");
        println!("- Chụp ảnh màn hình BMP 160x90: {} bytes", bmp.len());
        println!("- Chụp ảnh màn hình JPEG 320x180: {} bytes", jpg.len());
        println!(
            "- Định danh tự động: ID='{}' · MAC='{}'",
            win_os::detect_machine_id(),
            win_os::detect_mac_address()
        );
        return;
    }

    if args.iter().any(|a| a == "--status-dialog") {
        let cfg_path = default_config_path(&args);
        let dir = cfg_path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData\QLPM-AI"));
        let text = tray::status_text(&dir);
        #[cfg(windows)]
        {
            #[link(name = "user32")]
            extern "system" {
                fn MessageBoxW(
                    hwnd: *mut core::ffi::c_void,
                    text: *const u16,
                    caption: *const u16,
                    ty: u32,
                ) -> i32;
            }
            let wide = |s: &str| {
                s.encode_utf16()
                    .chain(std::iter::once(0))
                    .collect::<Vec<u16>>()
            };
            unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    wide(&text).as_ptr(),
                    wide("QLPM-AI — Máy học sinh").as_ptr(),
                    0x40,
                );
            }
        }
        #[cfg(not(windows))]
        println!("{text}");
        return;
    }

    if args.iter().any(|a| a == "--watchdog") {
        run_watchdog(&args);
        return;
    }

    if args.iter().any(|a| a == "--worker") {
        run_worker(&args);
        return;
    }

    let connect_arg = parse_flag_value(&args, "--connect");
    let has_discover = args.iter().any(|a| a == "--discover");

    if connect_arg.is_some() || has_discover {
        let cfg_path_cli = default_config_path(&args);
        let cfg_cli = load_agent_config_optional(&cfg_path_cli);
        let room = parse_flag_value(&args, "--room")
            .filter(|r| !r.trim().is_empty())
            .unwrap_or_else(|| cfg_cli.room_key.clone());
        if room.trim().len() < 24 {
            eprintln!(
                "[MayTram] Thiếu bí mật phòng dài (>= 24 ký tự): truyền --room <secret> hoặc cấu hình agent_config.conf."
            );
            std::process::exit(2);
        }
        let id_arg = parse_flag_value(&args, "--id");
        let workdir_arg = parse_flag_value(&args, "--workdir");
        let student =
            parse_flag_value(&args, "--student").unwrap_or_else(win_os::detect_student_name);
        let mac = parse_flag_value(&args, "--mac").unwrap_or_else(win_os::detect_mac_address);
        let max_commands =
            parse_flag_value(&args, "--max-commands").and_then(|v| v.parse::<usize>().ok());
        let dry_run_os = args.iter().any(|a| a == "--dry-run-os");
        let live_loop = args.iter().any(|a| a == "--live-loop");
        let tamper_alert = parse_flag_value(&args, "--tamper-alert")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);

        let server_addr = if let Some(addr) = connect_arg {
            addr
        } else {
            let udp_port = parse_flag_value(&args, "--udp-port")
                .and_then(|v| v.parse::<u16>().ok())
                .unwrap_or(DEFAULT_UDP_DISCOVERY_PORT);
            let timeout_ms = parse_flag_value(&args, "--timeout-ms")
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(5000);

            let mut seen_nonces: HashSet<String> = HashSet::new();
            match net_client::discover_teacher_lan(
                &room,
                udp_port,
                Duration::from_millis(timeout_ms),
                &mut seen_nonces,
            ) {
                Ok((ip, tcp_port, _label)) => {
                    let discovered = format!("{ip}:{tcp_port}");
                    println!("[MayTram Discover OK] {discovered}");
                    if id_arg.is_none() && workdir_arg.is_none() {
                        return;
                    }
                    discovered
                }
                Err(err) => {
                    eprintln!("[MayTram Discover ERROR] {err}");
                    std::process::exit(1);
                }
            }
        };

        let machine_id = id_arg.unwrap_or_else(win_os::detect_machine_id);
        let cfg = cfg_cli;

        let opts = AgentSessionOptions {
            execute_os_actions: !dry_run_os,
            enable_background_loop: live_loop,
            password_hash: cfg.uninstall_password_hash.clone(),
            device_token: cfg.device_token.clone(),
            update_public_key: cfg.update_public_key.clone(),
            workdir_override: workdir_arg.map(PathBuf::from),
            initial_tamper_count: tamper_alert,
            always_on_safeguard: cfg.always_on_safeguard,
            auto_lock_on_violation: cfg.auto_lock_on_violation,
            shared_rules: None,
            screen_lock: Some(shared_controller(&cfg.uninstall_password_hash, !dry_run_os)),
            on_authenticated: None,
        };

        match net_client::run_agent_session_with_options(
            &server_addr,
            &room,
            &machine_id,
            &student,
            &mac,
            &opts,
            max_commands,
        ) {
            Ok(res) => {
                println!(
                    "[MayTram Session OK] Đã xử lý {} lệnh từ {}",
                    res.commands_handled, server_addr
                );
                for line in &res.log_lines {
                    println!("  {line}");
                }
                return;
            }
            Err(err) => {
                eprintln!("[MayTram Session ERROR] {err}");
                std::process::exit(1);
            }
        }
    }

    // Default invocation (no args) runs the background worker.
    run_worker(&args);
}

#[cfg(test)]
mod fallback_tests {
    use super::{
        dpi_awareness_fallback_chain, dpi_step_needs_shcore, fallback_teacher_addr,
        DpiAwarenessStep, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };

    #[test]
    fn fallback_addr_requires_saved_teacher_ip() {
        assert_eq!(
            fallback_teacher_addr("192.168.1.23", 45450).as_deref(),
            Some("192.168.1.23:45450")
        );
        assert_eq!(fallback_teacher_addr("", 45450), None);
        assert_eq!(fallback_teacher_addr("AUTO", 45450), None);
    }

    #[test]
    fn dpi_fallback_chain_is_v2_then_per_monitor_then_shcore_then_system() {
        assert_eq!(
            dpi_awareness_fallback_chain(),
            [
                DpiAwarenessStep::Context(-4),
                DpiAwarenessStep::Context(-3),
                DpiAwarenessStep::ShcorePerMonitor,
                DpiAwarenessStep::SystemAware,
            ]
        );
    }

    #[test]
    fn shcore_loaded_lazily_from_system32_only() {
        // Chỉ bước dự phòng shcore mới cần nạp shcore.dll; đạt
        // context -4/-3 là dừng trước, không nạp vô điều kiện.
        let needs: Vec<bool> = dpi_awareness_fallback_chain()
            .iter()
            .map(|step| dpi_step_needs_shcore(*step))
            .collect();
        assert_eq!(needs, [false, false, true, false]);
        // Cờ nạp chỉ từ System32 đúng giá trị Win32.
        assert_eq!(LOAD_LIBRARY_SEARCH_SYSTEM32, 0x800);
    }
}
