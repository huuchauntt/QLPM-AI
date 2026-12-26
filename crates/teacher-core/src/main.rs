//! QLPM-AI — Teacher Server Core.
//! Hosts LAN UDP discovery beacon, manages RoomLayout & Wake-on-LAN, handles file push/collect,
//! and writes automatic daily SafetyViolation logs.
//!
//! The room secret is read from the `QLPM_ROOM_SECRET` environment variable or
//! from `teacher_config.conf` next to the executable (`room_secret=...`). If
//! neither exists, a fresh 32-byte random secret is generated, written to that
//! file and printed once so the teacher can enter it when installing student
//! machines. Weak secrets and the old default are refused.

pub mod http_api;
pub mod lan_server;
pub mod room_layout;
pub mod violation_log;
pub mod win_ui;

use crate::http_api::start_http_bridge;
use crate::lan_server::TeacherServer;
use qlpm_common::crypto::{hex_encode, random_bytes};
use qlpm_common::discovery::{DEFAULT_TCP_PORT, DEFAULT_UDP_DISCOVERY_PORT};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

const DEFAULT_HTTP_PORT: u16 = 8787;

#[derive(Debug, Clone, PartialEq, Eq)]
struct ServeConfig {
    tcp_port: u16,
    udp_port: u16,
    http_port: u16,
    data_dir: PathBuf,
    ui_html: PathBuf,
    open_browser: bool,
}

impl Default for ServeConfig {
    fn default() -> Self {
        Self {
            tcp_port: DEFAULT_TCP_PORT,
            udp_port: DEFAULT_UDP_DISCOVERY_PORT,
            http_port: DEFAULT_HTTP_PORT,
            data_dir: PathBuf::from("./server_data"),
            ui_html: PathBuf::from("teacher-ui/dist/index.html"),
            open_browser: false,
        }
    }
}

fn parse_serve_args(args: &[String]) -> Result<Option<ServeConfig>, String> {
    if args.is_empty() {
        // Double-click: serve immediately and open the monitoring UI in
        // the browser — no PowerShell, no flags (teacher feedback
        // 26/12/2026). Data lives next to the executable so the working
        // directory does not matter.
        let mut cfg = ServeConfig::default();
        cfg.open_browser = true;
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                cfg.data_dir = dir.join("server_data");
            }
        }
        return Ok(Some(cfg));
    }
    if !args.iter().any(|a| a == "--serve") {
        return Ok(None);
    }

    let mut cfg = ServeConfig::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--serve" => {
                i += 1;
            }
            "--open" => {
                cfg.open_browser = true;
                i += 1;
            }
            "--tcp-port" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Thiếu giá trị cho --tcp-port".to_string())?;
                cfg.tcp_port = val
                    .parse::<u16>()
                    .map_err(|_| format!("Cổng --tcp-port không hợp lệ: '{val}'"))?;
                i += 2;
            }
            "--udp-port" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Thiếu giá trị cho --udp-port".to_string())?;
                cfg.udp_port = val
                    .parse::<u16>()
                    .map_err(|_| format!("Cổng --udp-port không hợp lệ: '{val}'"))?;
                i += 2;
            }
            "--http-port" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Thiếu giá trị cho --http-port".to_string())?;
                cfg.http_port = val
                    .parse::<u16>()
                    .map_err(|_| format!("Cổng --http-port không hợp lệ: '{val}'"))?;
                i += 2;
            }
            "--data-dir" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Thiếu giá trị cho --data-dir".to_string())?;
                cfg.data_dir = PathBuf::from(val);
                i += 2;
            }
            "--ui-html" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Thiếu giá trị cho --ui-html".to_string())?;
                cfg.ui_html = PathBuf::from(val);
                i += 2;
            }
            other => {
                return Err(format!(
                    "Tham số dòng lệnh không hợp lệ: '{other}' (bí mật phòng đặt qua biến môi trường QLPM_ROOM_SECRET hoặc tệp teacher_config.conf cạnh chương trình, không truyền qua dòng lệnh)"
                ));
            }
        }
    }

    Ok(Some(cfg))
}

fn validate_room_secret(secret: &str) -> Result<String, String> {
    let secret = secret.trim();
    if secret.eq_ignore_ascii_case("phongmay") {
        return Err(
            "room_secret đang là giá trị mặc định cũ đã công khai; hãy đặt bí mật mới dài ít nhất 24 ký tự."
                .to_string(),
        );
    }
    if secret.chars().count() < 24 {
        return Err("room_secret quá ngắn: cần ít nhất 24 ký tự.".to_string());
    }
    if secret.chars().any(|c| c.is_control()) {
        return Err("room_secret chứa ký tự điều khiển không hợp lệ.".to_string());
    }
    Ok(secret.to_string())
}

fn parse_room_secret_config(text: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == "room_secret" {
                return Some(value.trim().to_string());
            }
        }
    }
    None
}

/// Resolve the room secret from the environment or the config file.
/// Returns `(secret, generated)`; `generated` is true only when a brand-new
/// secret was created and written to the config file (print it once then).
fn resolve_room_secret_from(
    env_secret: Option<String>,
    config_path: &Path,
) -> Result<(String, bool), String> {
    if let Some(env_secret) = env_secret {
        if !env_secret.trim().is_empty() {
            return Ok((validate_room_secret(&env_secret)?, false));
        }
    }

    match std::fs::read_to_string(config_path) {
        Ok(text) => {
            if let Some(existing) = parse_room_secret_config(&text) {
                return Ok((validate_room_secret(&existing)?, false));
            }
            // Config exists but has no room_secret yet: append a generated one.
            let secret = hex_encode(&random_bytes(32));
            let mut updated = text;
            if !updated.ends_with('\n') {
                updated.push('\n');
            }
            updated.push_str(&format!("room_secret={secret}\n"));
            std::fs::write(config_path, updated).map_err(|e| {
                format!(
                    "Không ghi được room_secret vào '{}': {e}",
                    config_path.display()
                )
            })?;
            Ok((secret, true))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let secret = hex_encode(&random_bytes(32));
            let content = format!(
                "# QLPM-AI teacher configuration\n# Nhập room_secret này khi cài máy học sinh. Giữ bí mật, không chia sẻ.\nroom_secret={secret}\n"
            );
            std::fs::write(config_path, content).map_err(|e| {
                format!(
                    "Không tạo được tệp cấu hình '{}': {e}",
                    config_path.display()
                )
            })?;
            Ok((secret, true))
        }
        Err(e) => Err(format!(
            "Không đọc được tệp cấu hình '{}': {e}",
            config_path.display()
        )),
    }
}

fn parse_config_value(text: &str, wanted: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') { continue; }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == wanted { return Some(value.trim().to_string()); }
        }
    }
    None
}

fn write_teacher_config(path: &Path, room_name: &str, derived_key: &str) -> Result<(), String> {
    let content = format!(
        "# QLPM-AI teacher configuration\n# Ten phong va khoa dan xuat tu ma phong do giao vien tu chon.\nroom_name={room_name}\nroom_secret={derived_key}\n"
    );
    std::fs::write(path, content).map_err(|e| format!("Không ghi được cấu hình phòng '{}': {e}", path.display()))
}

/// Resolve (room_name, derived room key). First double-click run shows the
/// click-only setup window: teacher chooses room name + memorable code;
/// only the PBKDF2-derived key is stored. Legacy configs (auto-generated
/// secret, no name) get the setup window with the option to keep the old
/// key so installed students keep working.
fn resolve_room(config_path: &Path, click_only: bool) -> Result<(String, String), String> {
    if let Ok(env_secret) = std::env::var("QLPM_ROOM_SECRET") {
        if !env_secret.trim().is_empty() {
            let name = std::fs::read_to_string(config_path).ok()
                .and_then(|t| parse_config_value(&t, "room_name"))
                .unwrap_or_else(|| "Phòng Tin học".to_string());
            return Ok((name, validate_room_secret(&env_secret)?));
        }
    }
    let text = std::fs::read_to_string(config_path).unwrap_or_default();
    let existing_name = parse_config_value(&text, "room_name");
    let existing_key = parse_config_value(&text, "room_secret")
        .and_then(|v| validate_room_secret(&v).ok());
    if let (Some(name), Some(key)) = (&existing_name, &existing_key) {
        return Ok((name.clone(), key.clone()));
    }
    if click_only {
        let legacy = existing_key.is_some();
        if let Some((name, code)) = win_ui::room_setup_window(legacy) {
            let key = if code.is_empty() {
                existing_key.clone().unwrap_or_else(|| hex_encode(&random_bytes(32)))
            } else {
                qlpm_common::discovery::derive_room_key(&name, &code)
            };
            write_teacher_config(config_path, &name, &key)?;
            return Ok((name, key));
        }
        if legacy {
            // Teacher closed setup: keep old key, default name, do not block.
            return Ok(("Phòng Tin học".to_string(), existing_key.unwrap()));
        }
        return Err("Thầy chưa thiết lập tên phòng và mã phòng nên máy chủ chưa khởi động. Nhấp đúp lại chương trình để thiết lập.".to_string());
    }
    // Terminal/technician mode: keep previous behaviour.
    let (key, _generated) = resolve_room_secret_from(None, config_path)?;
    Ok((existing_name.unwrap_or_else(|| "Phòng Tin học".to_string()), key))
}

fn teacher_config_path() -> Result<PathBuf, String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("Không xác định được đường dẫn chương trình: {e}"))?;
    let dir = exe
        .parent()
        .ok_or_else(|| "Không xác định được thư mục chứa chương trình".to_string())?;
    Ok(dir.join("teacher_config.conf"))
}

fn print_banner() {
    println!("[QLPM-AI — Teacher Core Server]");
    println!(
        "- LAN Discovery Beacon v2 (UDP {DEFAULT_UDP_DISCOVERY_PORT}): ký HMAC bằng room_secret, không phát bí mật dạng rõ."
    );
    println!("- Control & Stream Port (TCP {DEFAULT_TCP_PORT}): bắt tay challenge-response, mã hóa ChaCha20-Poly1305.");
    println!("- Chạy với --serve để khởi động; room_secret lấy từ QLPM_ROOM_SECRET hoặc teacher_config.conf cạnh chương trình (tự sinh và in ra một lần nếu chưa có).");
}

fn resolve_ui_html_path(requested: &PathBuf) -> PathBuf {
    if requested.exists() {
        return requested.clone();
    }
    let fallback = PathBuf::from("teacher-ui/index.html");
    if fallback.exists() {
        return fallback;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for rel in ["teacher-ui/index.html", "teacher-ui/dist/index.html"] {
                let cand = dir.join(rel);
                if cand.exists() {
                    return cand;
                }
            }
        }
    }
    requested.clone()
}

fn open_browser(url: &str) {
    #[cfg(windows)]
    {
        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(
                hwnd: *mut std::ffi::c_void,
                lp_operation: *const u16,
                lp_file: *const u16,
                lp_parameters: *const u16,
                lp_directory: *const u16,
                n_show_cmd: i32,
            ) -> isize;
        }
        let wide = |s: &str| -> Vec<u16> {
            s.encode_utf16().chain(std::iter::once(0)).collect()
        };
        // SAFETY: opening the local UI URL in the default browser.
        unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                wide("open").as_ptr(),
                wide(url).as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}


// ---------------------------------------------------------------------------
// Teacher firewall: without inbound rules for TCP 45450 / UDP 45451 the
// student agent can hear the beacon yet never connect, especially on a
// Public-profile home Wi-Fi (root cause of the 26/12/2026 real test: the
// installer only created a student-side UDP rule, private/domain only).
// On first serve the server checks for its rules and, if missing, asks
// once through UAC (click-only) to create program-scoped rules limited to
// the local subnet on any profile.
// ---------------------------------------------------------------------------

#[cfg(windows)]
fn is_elevated() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut core::ffi::c_void;
        fn CloseHandle(h: *mut core::ffi::c_void) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(p: *mut core::ffi::c_void, access: u32, token: *mut *mut core::ffi::c_void) -> i32;
        fn GetTokenInformation(t: *mut core::ffi::c_void, class: u32, info: *mut core::ffi::c_void, len: u32, ret: *mut u32) -> i32;
    }
    unsafe {
        let mut token: *mut core::ffi::c_void = core::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), 0x0008, &mut token) == 0 { return false; }
        let mut elevation: u32 = 0;
        let mut returned: u32 = 0;
        let ok = GetTokenInformation(token, 20, &mut elevation as *mut u32 as *mut core::ffi::c_void, 4, &mut returned) != 0;
        CloseHandle(token);
        ok && elevation != 0
    }
}

#[cfg(windows)]
fn netsh(args: &[&str]) -> bool {
    std::process::Command::new("netsh.exe").args(args)
        .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
        .status().map(|st| st.success()).unwrap_or(false)
}

#[cfg(windows)]
fn teacher_firewall_rules_present() -> bool {
    ["QLPM_Teacher_TCP", "QLPM_Teacher_UDP"].iter().all(|name| {
        std::process::Command::new("netsh.exe")
            .args(["advfirewall", "firewall", "show", "rule", &format!("name={name}")])
            .output().map(|o| o.status.success()).unwrap_or(false)
    })
}

/// Create the teacher rules. Requires elevation; called from the hidden
/// `--setup-firewall` relaunch. Program-scoped + LocalSubnet + any profile
/// so a Public-profile classroom/home network still works while the ports
/// stay unreachable from outside the LAN subnet.
#[cfg(windows)]
fn setup_teacher_firewall(tcp_port: u16, udp_port: u16) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.to_string_lossy().into_owned();
    for (name, proto, port) in [("QLPM_Teacher_TCP", "TCP", tcp_port), ("QLPM_Teacher_UDP", "UDP", udp_port)] {
        let _ = netsh(&["advfirewall", "firewall", "delete", "rule", &format!("name={name}")]);
        let port_s = port.to_string();
        let program = format!("program={exe}");
        let localport = format!("localport={port_s}");
        if !netsh(&["advfirewall", "firewall", "add", "rule", &format!("name={name}"),
            "dir=in", "action=allow", &format!("protocol={proto}"), &localport,
            &program, "remoteip=LocalSubnet", "profile=any", "enable=yes"]) {
            return Err(format!("Không tạo được rule tường lửa {name}."));
        }
    }
    Ok(())
}

#[cfg(windows)]
fn ensure_teacher_firewall(tcp_port: u16, udp_port: u16) {
    if teacher_firewall_rules_present() { return; }
    if is_elevated() {
        match setup_teacher_firewall(tcp_port, udp_port) {
            Ok(()) => println!("- Tường lửa máy giáo viên: đã mở cổng điều khiển trong mạng nội bộ."),
            Err(e) => eprintln!("[QLPM-AI] {e} Máy học sinh có thể không kết nối được."),
        }
        return;
    }
    // One UAC prompt, click-only: relaunch self elevated in setup mode and wait.
    println!("- Lần đầu chạy: Windows sẽ hỏi quyền để mở tường lửa cho phòng máy, thầy bấm Yes giúp em.");
    #[repr(C)]
    struct ShellExecuteInfoW {
        cb_size: u32, f_mask: u32, hwnd: *mut core::ffi::c_void,
        lp_verb: *const u16, lp_file: *const u16, lp_parameters: *const u16,
        lp_directory: *const u16, n_show: i32, h_inst_app: *mut core::ffi::c_void,
        lp_id_list: *mut core::ffi::c_void, lp_class: *const u16, hkey_class: *mut core::ffi::c_void,
        dw_hot_key: u32, h_icon_or_monitor: *mut core::ffi::c_void, h_process: *mut core::ffi::c_void,
    }
    #[link(name = "shell32")]
    extern "system" { fn ShellExecuteExW(info: *mut ShellExecuteInfoW) -> i32; }
    #[link(name = "kernel32")]
    extern "system" {
        fn WaitForSingleObject(h: *mut core::ffi::c_void, ms: u32) -> u32;
        fn CloseHandle(h: *mut core::ffi::c_void) -> i32;
    }
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let Ok(exe) = std::env::current_exe() else { return };
    let verb = wide("runas");
    let file = wide(&exe.to_string_lossy());
    let params = wide(&format!("--setup-firewall {tcp_port} {udp_port}"));
    let mut info = ShellExecuteInfoW {
        cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
        f_mask: 0x0000_0040, // SEE_MASK_NOCLOSEPROCESS
        hwnd: core::ptr::null_mut(), lp_verb: verb.as_ptr(), lp_file: file.as_ptr(),
        lp_parameters: params.as_ptr(), lp_directory: core::ptr::null(),
        n_show: 0, h_inst_app: core::ptr::null_mut(), lp_id_list: core::ptr::null_mut(),
        lp_class: core::ptr::null(), hkey_class: core::ptr::null_mut(),
        dw_hot_key: 0, h_icon_or_monitor: core::ptr::null_mut(), h_process: core::ptr::null_mut(),
    };
    unsafe {
        if ShellExecuteExW(&mut info) != 0 && !info.h_process.is_null() {
            WaitForSingleObject(info.h_process, 30_000);
            CloseHandle(info.h_process);
        }
    }
    if teacher_firewall_rules_present() {
        println!("- Tường lửa máy giáo viên: đã mở cổng điều khiển trong mạng nội bộ.");
    } else {
        eprintln!("[QLPM-AI] Chưa mở được tường lửa máy giáo viên. Nếu máy học sinh không hiện, hãy chạy lại chương trình và bấm Yes khi Windows hỏi quyền.");
    }
}

#[cfg(not(windows))]
fn ensure_teacher_firewall(_tcp_port: u16, _udp_port: u16) {}

fn run_serve(cfg: ServeConfig) -> Result<(), String> {
    ensure_teacher_firewall(cfg.tcp_port, cfg.udp_port);
    let config_path = teacher_config_path()?;
    let (room_name, room_secret) = resolve_room(&config_path, cfg.open_browser)?;

    let server = TeacherServer::start_with_room_name(
        "0.0.0.0",
        cfg.tcp_port,
        cfg.udp_port,
        room_secret.clone(),
        room_name.clone(),
        cfg.data_dir.clone(),
    )?;
    let bound_tcp = server.bound_tcp_port();
    let ui_html = resolve_ui_html_path(&cfg.ui_html);

    let http_bind = format!("127.0.0.1:{}", cfg.http_port);
    let (bound_http, http_shutdown) =
        start_http_bridge(&http_bind, server.clone(), ui_html.clone())?;

    println!("[QLPM-AI — Teacher Core Server] Phòng: {room_name}");
    println!("- LAN TCP Server     : 0.0.0.0:{bound_tcp} (challenge-response + mã hóa phiên)");
    if cfg.udp_port > 0 {
        println!("- UDP Discovery v2   : 255.255.255.255:{} (beacon ký HMAC)", cfg.udp_port);
    } else {
        println!("- UDP Discovery      : Tắt (udp_port=0)");
    }
    println!("- HTTP Bridge / UI   : http://127.0.0.1:{bound_http}");
    println!("- Thư mục dữ liệu    : {}", cfg.data_dir.display());
    println!("- Giao diện HTML     : {}", ui_html.display());
    if cfg.open_browser {
        open_browser(&format!("http://127.0.0.1:{bound_http}"));
        // Background tray mode: no console to keep open; closing the
        // browser does not stop the server, only Thoát in the tray does.
        win_ui::run_tray(&room_name, bound_http);
    } else {
        println!("- Chế độ dòng lệnh: nhấn Ctrl+C để dừng máy chủ.");
        while !http_shutdown.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(250));
        }
    }

    server.shutdown();
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(|a| a == "--setup-firewall").unwrap_or(false) {
        #[cfg(windows)]
        {
            let tcp = args.get(1).and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_TCP_PORT);
            let udp = args.get(2).and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_UDP_DISCOVERY_PORT);
            std::process::exit(if setup_teacher_firewall(tcp, udp).is_ok() { 0 } else { 1 });
        }
        #[cfg(not(windows))]
        std::process::exit(0);
    }
    match parse_serve_args(&args) {
        Ok(None) => print_banner(),
        Ok(Some(cfg)) => {
            let open_browser_on_error = cfg.open_browser;
            let http_port = cfg.http_port;
            if let Err(err) = run_serve(cfg) {
                if open_browser_on_error {
                    // Likely already running from an earlier double-click:
                    // just open the UI instead of flashing an error.
                    println!("[QLPM-AI] Máy chủ có thể đã đang chạy ({err}). Đang mở giao diện giám sát...");
                    open_browser(&format!("http://127.0.0.1:{http_port}"));
                    std::thread::sleep(Duration::from_secs(2));
                } else {
                    eprintln!("[QLPM-AI Server Lỗi] {err}");
                    std::process::exit(1);
                }
            }
        }
        Err(err) => {
            eprintln!("[QLPM-AI Server Lỗi tham số] {err}");
            eprintln!("Cách dùng: QLPM_AI_Server --serve [--tcp-port 45450] [--udp-port 45451] [--http-port 8787] [--data-dir ./server_data]");
            eprintln!("Bí mật phòng: đặt biến môi trường QLPM_ROOM_SECRET hoặc dòng room_secret=... trong teacher_config.conf cạnh chương trình; chưa có sẽ tự sinh.");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_serve_cli_options_and_rejects_room_flag() {
        let double_click = parse_serve_args(&[]).unwrap().unwrap();
        assert!(double_click.open_browser);
        assert_eq!(double_click.http_port, 8787);

        let args: Vec<String> = [
            "--serve",
            "--tcp-port",
            "45500",
            "--udp-port",
            "45501",
            "--http-port",
            "9090",
            "--data-dir",
            "/tmp/qlpm_data",
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();

        let cfg = parse_serve_args(&args).unwrap().unwrap();
        assert_eq!(cfg.tcp_port, 45500);
        assert_eq!(cfg.udp_port, 45501);
        assert_eq!(cfg.http_port, 9090);
        assert_eq!(cfg.data_dir, PathBuf::from("/tmp/qlpm_data"));

        let room_args: Vec<String> = ["--serve", "--room", "phongmay"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        assert!(parse_serve_args(&room_args).is_err());
    }

    fn temp_config_path(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("qlpm_teacher_config_{tag}_{nanos}.conf"))
    }

    #[test]
    fn room_secret_generated_once_then_reused() {
        let path = temp_config_path("gen");
        let (secret, generated) = resolve_room_secret_from(None, &path).unwrap();
        assert!(generated);
        assert_eq!(secret.len(), 64); // 32 random bytes as hex
        assert!(validate_room_secret(&secret).is_ok());

        let (again, generated_again) = resolve_room_secret_from(None, &path).unwrap();
        assert!(!generated_again);
        assert_eq!(again, secret);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn room_secret_env_precedence_and_validation() {
        let path = temp_config_path("env");
        let env_secret = "env-room-secret-0123456789abcdef".to_string();
        let (secret, generated) =
            resolve_room_secret_from(Some(env_secret.clone()), &path).unwrap();
        assert_eq!(secret, env_secret);
        assert!(!generated);
        assert!(!path.exists(), "env secret must not create the config file");

        assert!(resolve_room_secret_from(Some("phongmay".into()), &path).is_err());
        assert!(resolve_room_secret_from(Some("short".into()), &path).is_err());

        std::fs::write(&path, "room_secret=phongmay\n").unwrap();
        assert!(resolve_room_secret_from(None, &path).is_err());
        std::fs::write(&path, "# comment\nroom_secret=file-room-secret-0123456789ab\n").unwrap();
        let (from_file, generated) = resolve_room_secret_from(None, &path).unwrap();
        assert_eq!(from_file, "file-room-secret-0123456789ab");
        assert!(!generated);
        let _ = std::fs::remove_file(&path);
    }
}
