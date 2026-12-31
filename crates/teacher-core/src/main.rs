//! QLPM-AI — Teacher Server Core.
//! Hosts LAN UDP discovery beacon, manages RoomLayout & Wake-on-LAN, handles file push/collect,
//! and writes automatic daily SafetyViolation logs.
//!
//! Rooms are persistent profiles in `teacher_rooms.conf` next to the
//! executable (name + PBKDF2-derived key; the teacher-chosen code itself
//! is never stored). The legacy single room in `teacher_config.conf`
//! migrates in as the first profile. `QLPM_ROOM_SECRET` still overrides
//! for technician use (multi-room profiles then stay off). After the
//! first setup/run on Windows the server registers per-user autostart
//! (HKCU Run, no admin) and Desktop/Start Menu shortcuts; the tray menu
//! toggles autostart. Admin rights are only for the one-time firewall
//! setup.
//!
//! Double-clicking `QLPM_AI_Server.exe` opens the QLPM-AI application
//! window (WebView2 embedded in our own Win32 window, app icon, room
//! name in the title) — not a browser. Closing the window hides it to
//! the tray and the server keeps running; clicking the tray icon or
//! double-clicking the .exe again shows the window; only Thoát in the
//! tray menu stops the server. Logon autostart is tray-only. Without
//! Microsoft Edge WebView2 Runtime the app explains in Vietnamese and
//! falls back to tray + browser. `--serve` stays for technicians.

pub mod audio_capture;
pub mod autostart;
pub mod exam;
pub mod firewall;
pub mod folder_picker;
pub mod http_api;
pub mod instance;
pub mod lan_server;
pub mod mobile_lan;
pub mod paths_settings;
pub mod records;
pub mod room_layout;
pub mod room_schedule;
pub mod rooms;
pub mod screen_capture;
pub mod violation_log;
pub mod win_ui;

#[cfg(windows)]
use crate::firewall::setup_teacher_firewall;
use crate::firewall::{ensure_teacher_firewall, repair_teacher_firewall, teacher_firewall_status};
use crate::http_api::{start_http_bridge, FirewallHooks, RoomHooks};
use crate::lan_server::TeacherServer;
use qlpm_common::crypto::{hex_encode, random_bytes};
use qlpm_common::discovery::{DEFAULT_TCP_PORT, DEFAULT_UDP_DISCOVERY_PORT};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const DEFAULT_HTTP_PORT: u16 = 8787;

#[derive(Debug, Clone, PartialEq, Eq)]
struct ServeConfig {
    tcp_port: u16,
    udp_port: u16,
    http_port: u16,
    data_dir: PathBuf,
    ui_html: Option<PathBuf>,
    /// Technician `--serve --open`: open the UI in the browser.
    open_browser: bool,
    /// Double-click: show the application window at startup.
    show_window: bool,
    /// Run with tray icon + application window (double-click / logon
    /// autostart) instead of the foreground console loop.
    tray_mode: bool,
    data_dir_explicit: bool,
}

impl Default for ServeConfig {
    fn default() -> Self {
        Self {
            tcp_port: DEFAULT_TCP_PORT,
            udp_port: DEFAULT_UDP_DISCOVERY_PORT,
            http_port: DEFAULT_HTTP_PORT,
            data_dir: PathBuf::from("./server_data"),
            ui_html: None, // embedded UI; --ui-html overrides (dev only)
            open_browser: false,
            show_window: false,
            tray_mode: false,
            data_dir_explicit: false,
        }
    }
}

fn parse_serve_args(args: &[String]) -> Result<Option<ServeConfig>, String> {
    if args.is_empty() {
        // Double-click: serve immediately and open the QLPM-AI
        // application window (not a browser) — no PowerShell, no flags
        // (teacher feedback 26-27/12/2026). Data lives next to the
        // executable so the working directory does not matter.
        let mut cfg = ServeConfig::default();
        cfg.show_window = true;
        cfg.tray_mode = true;
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                cfg.data_dir = dir.join("server_data");
            }
        }
        return Ok(Some(cfg));
    }
    if args.iter().all(|a| a == autostart::AUTOSTART_ARG) {
        // Logon autostart (HKCU Run): serve in the tray only, no window
        // popup at every Windows logon. The teacher opens the window
        // from the tray icon or the Desktop/Start Menu shortcut.
        let mut cfg = ServeConfig::default();
        cfg.tray_mode = true;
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
            "--autostart" => {
                cfg.tray_mode = true;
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
                cfg.data_dir_explicit = true;
                i += 2;
            }
            "--ui-html" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Thiếu giá trị cho --ui-html".to_string())?;
                cfg.ui_html = Some(PathBuf::from(val));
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

fn teacher_state_pointer_path() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("QLPM_TEACHER_STATE_POINTER") {
        if !path.trim().is_empty() {
            return Some(PathBuf::from(path));
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if !local.trim().is_empty() {
            return Some(
                PathBuf::from(local)
                    .join("QLPM-AI")
                    .join("teacher_state.conf"),
            );
        }
    }
    std::env::var("HOME")
        .ok()
        .filter(|h| !h.trim().is_empty())
        .map(|home| {
            PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("QLPM-AI")
                .join("teacher_state.conf")
        })
}

fn read_teacher_state_pointer(path: &Path) -> Option<(PathBuf, PathBuf)> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut install_dir = None;
    let mut data_dir = None;
    for line in text.lines() {
        if let Some((key, value)) = line.split_once('=') {
            match key.trim() {
                "install_dir" if !value.trim().is_empty() => {
                    install_dir = Some(PathBuf::from(value.trim()))
                }
                "data_dir" if !value.trim().is_empty() => {
                    data_dir = Some(PathBuf::from(value.trim()))
                }
                _ => {}
            }
        }
    }
    Some((install_dir?, data_dir?))
}

fn remember_teacher_state(pointer: &Path, install_dir: &Path, data_dir: &Path) {
    if let Some(parent) = pointer.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = pointer.with_extension("conf.tmp");
    let body = format!(
        "# QLPM-AI: noi luu cau hinh/phong/server_data gan nhat de ban moi o thu muc khac tu nhan lai.\ninstall_dir={}\ndata_dir={}\n",
        install_dir.display(),
        data_dir.display()
    );
    if std::fs::write(&tmp, body).is_ok() {
        let _ = std::fs::rename(&tmp, pointer);
    }
}

fn dir_has_entries(path: &Path) -> bool {
    std::fs::read_dir(path)
        .map(|mut entries| entries.next().is_some())
        .unwrap_or(false)
}

fn dir_has_meaningful_entries(path: &Path) -> bool {
    std::fs::read_dir(path)
        .map(|entries| {
            entries.flatten().any(|entry| {
                !matches!(
                    entry.file_name().to_string_lossy().as_ref(),
                    "update_signing_key.conf" | "update_package.conf"
                )
            })
        })
        .unwrap_or(false)
}

/// Khi thầy giải nén bản mới vào thư mục khác, thư mục mới chưa có
/// `teacher_rooms.conf`/`teacher_config.conf`/`server_data`. Nếu lần
/// chạy trước đã ghi nhớ vị trí cũ, tự dùng lại đúng `server_data` cũ
/// (phòng, cấu hình, khóa ký cập nhật, lựa chọn file cập nhật) và chép
/// hai file cấu hình phòng còn thiếu sang thư mục mới; không ghi đè
/// file nào đã có ở thư mục mới. Thầy đã thiết lập phòng ở thư mục mới
/// hoặc chỉ định `--data-dir` thì giữ nguyên lựa chọn đó.
fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<u64> {
    std::fs::create_dir_all(dst)?;
    let mut files = 0u64;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let ft = entry.file_type()?;
        if ft.is_dir() {
            files += copy_dir_recursive(&from, &to)?;
        } else if ft.is_file() {
            std::fs::copy(&from, &to)?;
            files += 1;
        }
    }
    Ok(files)
}
fn find_legacy_sibling_install(exe_dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let parent = exe_dir.parent()?;
    let mut best: Option<(std::time::SystemTime, PathBuf, PathBuf)> = None;
    for entry in std::fs::read_dir(parent).ok()?.flatten() {
        let install = entry.path();
        if install == exe_dir || !install.is_dir() {
            continue;
        }
        let data = install.join("server_data");
        if !dir_has_meaningful_entries(&data) || !install.join("teacher_rooms.conf").is_file() {
            continue;
        }
        let modified = std::fs::metadata(&data)
            .and_then(|m| m.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        if best.as_ref().map(|(t, _, _)| modified > *t).unwrap_or(true) {
            best = Some((modified, install, data));
        }
    }
    best.map(|(_, i, d)| (i, d))
}
fn resolve_teacher_state(cfg: &mut ServeConfig, exe_dir: &Path, pointer: Option<&Path>) {
    if cfg.data_dir_explicit || !cfg.tray_mode {
        return;
    }
    let adjacent_data = exe_dir.join("server_data");
    if dir_has_meaningful_entries(&adjacent_data) {
        cfg.data_dir = adjacent_data;
        if let Some(pointer) = pointer {
            remember_teacher_state(pointer, exe_dir, &cfg.data_dir);
        }
        return;
    }
    // Có file cấu hình phòng ở thư mục mới nhưng server_data mới còn
    // trống (thầy chép cấu hình trước) thì vẫn nhận server_data cũ ở
    // bước dưới, không ghi đè con trỏ sang thư mục trống làm mất khóa ký.
    let candidate = pointer
        .and_then(read_teacher_state_pointer)
        .filter(|(_, old_data)| old_data.is_dir() && dir_has_entries(old_data))
        .or_else(|| find_legacy_sibling_install(exe_dir));
    if let Some((old_install, old_data)) = candidate {
        if old_data != adjacent_data {
            for name in ["teacher_rooms.conf", "teacher_config.conf"] {
                let from = old_install.join(name);
                let to = exe_dir.join(name);
                if from.is_file() && !to.exists() {
                    let _ = std::fs::copy(&from, &to);
                }
            }
            // Sao chép thật sang thư mục mới: xóa thư mục cũ sau này
            // không mất ngân hàng đề/ca thi/khóa ký. Chép lỗi thì vẫn
            // trỏ về dữ liệu cũ, không tạo dữ liệu trống.
            match copy_dir_recursive(&old_data, &adjacent_data) {
                Ok(files) if files > 0 => {
                    cfg.data_dir = adjacent_data;
                    println!("[QLPM-AI] Đã sao chép {files} file dữ liệu cũ sang {} (giữ nguyên phòng, cấu hình và khóa ký cập nhật; thư mục cũ còn nguyên làm bản sao lưu).", cfg.data_dir.display());
                }
                _ => {
                    cfg.data_dir = old_data;
                    println!("[QLPM-AI] Chưa sao chép được dữ liệu cũ, tiếp tục dùng {} để không mất dữ liệu/khóa ký.", cfg.data_dir.display());
                }
            }
            if let Some(pointer) = pointer {
                remember_teacher_state(pointer, exe_dir, &cfg.data_dir);
            }
            return;
        }
    }
    if let Some(pointer) = pointer {
        cfg.data_dir = adjacent_data;
        remember_teacher_state(pointer, exe_dir, &cfg.data_dir);
    }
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
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == wanted {
                return Some(value.trim().to_string());
            }
        }
    }
    None
}

/// Resolve the active room profile: `(room_name, derived_key, store)`.
/// `store` is `None` only in `QLPM_ROOM_SECRET` technician mode.
///
/// First double-click run shows the click-only setup window: teacher
/// chooses room name + memorable code; only the PBKDF2-derived key is
/// stored, as the first profile in `teacher_rooms.conf`. An existing
/// `teacher_config.conf` room (name + key) migrates in as that first
/// profile; a legacy key without a name gets the setup window with the
/// option to keep the old key so installed students keep working.
fn resolve_rooms(
    config_path: &Path,
    rooms_path: &Path,
    click_only: bool,
) -> Result<(String, String, Option<Arc<Mutex<rooms::RoomStore>>>), String> {
    if let Ok(env_secret) = std::env::var("QLPM_ROOM_SECRET") {
        if !env_secret.trim().is_empty() {
            let name = std::fs::read_to_string(config_path)
                .ok()
                .and_then(|t| parse_config_value(&t, "room_name"))
                .unwrap_or_else(|| "Phòng Tin học".to_string());
            return Ok((name, validate_room_secret(&env_secret)?, None));
        }
    }
    let text = std::fs::read_to_string(config_path).unwrap_or_default();
    let existing_name = parse_config_value(&text, "room_name");
    let existing_key =
        parse_config_value(&text, "room_secret").and_then(|v| validate_room_secret(&v).ok());
    let legacy = match (&existing_name, &existing_key) {
        (Some(name), Some(key)) => Some((name.clone(), key.clone())),
        _ => None,
    };
    let mut store = rooms::RoomStore::load_or_migrate(
        rooms_path.to_path_buf(),
        Some(config_path.to_path_buf()),
        legacy,
    )?;
    if store.is_empty() {
        if click_only {
            let legacy_key = existing_key.clone();
            match win_ui::room_setup_window(legacy_key.is_some()) {
                Some((name, code)) => {
                    if code.is_empty() {
                        let key = legacy_key.unwrap_or_else(|| hex_encode(&random_bytes(32)));
                        store.create_with_key(name, key)?;
                    } else {
                        store.create(&name, &code)?;
                    }
                }
                None if legacy_key.is_some() => {
                    // Teacher closed setup: keep old key, default name,
                    // do not block (students keep connecting).
                    store.create_with_key("Phòng Tin học".to_string(), legacy_key.unwrap())?;
                }
                None => {
                    return Err("Thầy chưa thiết lập tên phòng và mã phòng nên máy chủ chưa khởi động. Nhấp đúp lại chương trình để thiết lập.".to_string());
                }
            }
        } else {
            // Terminal/technician mode: keep previous behaviour
            // (reuse or generate the legacy key), as the first profile.
            let (key, _generated) = resolve_room_secret_from(None, config_path)?;
            store.create_with_key(
                existing_name.unwrap_or_else(|| "Phòng Tin học".to_string()),
                key,
            )?;
        }
    }
    let active = store
        .active()
        .cloned()
        .ok_or_else(|| "Chưa có hồ sơ phòng nào.".to_string())?;
    Ok((
        active.name,
        active.derived_key,
        Some(Arc::new(Mutex::new(store))),
    ))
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
        "- LAN Discovery Beacon v2 (UDP {DEFAULT_UDP_DISCOVERY_PORT}): ký HMAC bằng khóa phòng, không phát bí mật dạng rõ."
    );
    println!("- Control & Stream Port (TCP {DEFAULT_TCP_PORT}): bắt tay challenge-response, mã hóa ChaCha20-Poly1305.");
    println!("- Nhấp đúp để mở cửa sổ chương trình QLPM-AI (đóng cửa sổ vẫn chạy nền ở khay hệ thống, Thoát trong menu khay mới dừng hẳn); --autostart chỉ chạy khay khi đăng nhập Windows; --serve chạy dòng lệnh cho kỹ thuật viên.");
    println!("- Hồ sơ nhiều phòng: teacher_rooms.conf cạnh chương trình (chỉ lưu khóa dẫn xuất, không lưu mã phòng). QLPM_ROOM_SECRET ghi đè cho kỹ thuật viên.");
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
        let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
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

fn run_serve(mut cfg: ServeConfig) -> Result<(), String> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            resolve_teacher_state(&mut cfg, dir, teacher_state_pointer_path().as_deref());
        }
    }
    if cfg.tray_mode {
        // Double-click / autostart: no black console window to keep
        // open. Setup/app windows and message boxes still show.
        win_ui::hide_console();
    }
    ensure_teacher_firewall(cfg.tcp_port, cfg.udp_port);
    let config_path = teacher_config_path()?;
    let rooms_path = config_path
        .parent()
        .map(rooms::rooms_path_beside)
        .unwrap_or_else(|| PathBuf::from(rooms::ROOMS_FILE_NAME));
    let (room_name, room_secret, room_store) =
        resolve_rooms(&config_path, &rooms_path, cfg.tray_mode)?;

    if cfg.tray_mode {
        // After first setup/run: per-user autostart + shortcuts, no
        // admin. Best-effort — a failure here never blocks serving.
        if let Ok(exe) = std::env::current_exe() {
            for note in autostart::ensure_autostart_and_shortcuts(&exe) {
                println!("[QLPM-AI] {note}");
            }
        }
    }

    let server = TeacherServer::start_with_room_name(
        "0.0.0.0",
        cfg.tcp_port,
        cfg.udp_port,
        room_secret.clone(),
        room_name.clone(),
        cfg.data_dir.clone(),
    )?;
    let bound_tcp = server.bound_tcp_port();
    let ui_html = cfg.ui_html.as_ref().map(resolve_ui_html_path);

    let http_bind = format!("127.0.0.1:{}", cfg.http_port);
    let (fw_tcp, fw_udp) = (cfg.tcp_port, cfg.udp_port);
    let hooks = FirewallHooks {
        status: std::sync::Arc::new(move || {
            let st = teacher_firewall_status(fw_tcp, fw_udp);
            (st.state.to_string(), st.message)
        }),
        repair: std::sync::Arc::new(move || repair_teacher_firewall(fw_tcp, fw_udp)),
    };
    // Shared active-room label for the tray menu + instance registry,
    // refreshed whenever the UI switches rooms.
    let shared_room_name = Arc::new(Mutex::new(room_name.clone()));
    let http_port_slot = Arc::new(Mutex::new(0u16));
    let room_hooks = room_store.map(|store| {
        let name_slot = Arc::clone(&shared_room_name);
        let port_slot = Arc::clone(&http_port_slot);
        RoomHooks {
            store,
            on_room_switched: Arc::new(move |name: &str| {
                if let Ok(mut slot) = name_slot.lock() {
                    *slot = name.to_string();
                }
                let port = port_slot.lock().map(|p| *p).unwrap_or(0);
                if port > 0 {
                    instance::write_registry(port, name);
                }
            }),
        }
    });
    let (bound_http, http_shutdown) = start_http_bridge(
        &http_bind,
        server.clone(),
        ui_html.clone(),
        Some(hooks),
        room_hooks,
    )?;
    if let Ok(mut slot) = http_port_slot.lock() {
        *slot = bound_http;
    }
    instance::write_registry(bound_http, &room_name);

    println!("[QLPM-AI — Teacher Core Server] Phòng: {room_name}");
    println!("- LAN TCP Server     : 0.0.0.0:{bound_tcp} (challenge-response + mã hóa phiên)");
    if cfg.udp_port > 0 {
        println!(
            "- UDP Discovery v2   : 255.255.255.255:{} (beacon ký HMAC)",
            cfg.udp_port
        );
    } else {
        println!("- UDP Discovery      : Tắt (udp_port=0)");
    }
    println!("- HTTP Bridge / UI   : http://127.0.0.1:{bound_http}");
    println!("- Thư mục dữ liệu    : {}", cfg.data_dir.display());
    println!(
        "- Giao diện HTML     : {}",
        ui_html
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "nhúng trong chương trình".to_string())
    );
    if cfg.tray_mode {
        // Application window + tray: double-click shows the window,
        // logon autostart stays in the tray. Closing the window hides
        // it to the tray; only Thoát in the tray menu stops the server.
        // Without WebView2 Runtime this falls back to tray + browser
        // with a clear notice (see win_ui).
        // Nhắc khóa khi Thoát hẳn ở khay hệ thống (đóng cửa sổ chỉ ẩn
        // xuống khay, máy chủ vẫn chạy nên không nhắc ở đường đó).
        let quit_guard = {
            let warn_server = server.clone();
            let unlock_server = server.clone();
            win_ui::QuitLockGuard {
                warning: Arc::new(move || {
                    let summary = warn_server.lock_status_summary();
                    if !summary.has_deviation() {
                        return None;
                    }
                    let mut lines = Vec::new();
                    if summary.has_temporary() {
                        let mut parts = Vec::new();
                        if summary.screen_locked > 0 {
                            parts.push(format!("khóa màn hình {} máy", summary.screen_locked));
                        }
                        if summary.internet_locked > 0 {
                            parts.push(format!("khóa Internet {} máy", summary.internet_locked));
                        }
                        if summary.usb_locked > 0 {
                            parts.push(format!("khóa USB {} máy", summary.usb_locked));
                        }
                        lines.push(format!(
                            "Phòng hiện tại còn khóa tạm thời do thầy đặt trong tiết: {} (tổng {} máy).",
                            parts.join(", "),
                            summary.temporary_machines
                        ));
                    }
                    if summary.has_default_opened() {
                        lines.push(format!(
                            "Khóa mặc định an toàn (SafeGuard/chặn nội dung/Cốc Cốc) đang mở tạm thời ở {} máy.",
                            summary.default_opened_machines
                        ));
                    }
                    lines.push(
                        "Bấm Yes: mở khóa tạm thời và khóa lại mặc định rồi Thoát.\nBấm No: giữ nguyên trạng thái khóa và Thoát.\nBấm Cancel: ở lại chương trình để xử lí trước.\n\nSafeGuard và khóa mặc định không tự bị mở."
                            .to_string(),
                    );
                    Some(lines.join("\n\n"))
                }),
                unlock_and_restore: Arc::new(move || {
                    let base = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis() as u64)
                        .unwrap_or(1);
                    let report = unlock_server.unlock_temporary_locks(base, true);
                    if report.is_complete() {
                        Ok(())
                    } else {
                        let mut parts = report.errors.clone();
                        if !report.skipped_exam_machine_ids.is_empty() {
                            parts.push(format!(
                                "Máy thuộc ca kiểm tra bị bỏ qua: {}",
                                report.skipped_exam_machine_ids.join(", ")
                            ));
                        }
                        Err(parts.join("\n"))
                    }
                }),
            }
        };
        win_ui::run_app_window(
            shared_room_name,
            bound_http,
            cfg.tcp_port,
            cfg.udp_port,
            cfg.data_dir.clone(),
            cfg.show_window || cfg.open_browser,
            Some(quit_guard),
        );
    } else {
        if cfg.open_browser {
            open_browser(&format!("http://127.0.0.1:{bound_http}"));
        }
        println!("- Chế độ dòng lệnh: nhấn Ctrl+C để dừng máy chủ.");
        while !http_shutdown.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(250));
        }
    }

    instance::clear_registry();
    server.shutdown();
    Ok(())
}

/// Double-click single-instance handling. Returns true when this process
/// should start serving; false when it already opened the existing UI or
/// the teacher declined replacing the old instance.
fn handle_existing_instance(autostart_run: bool) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return true;
    };
    let exe = exe.to_string_lossy().into_owned();
    let existing = instance::read_registry();
    let alive = existing
        .as_ref()
        .map(|i| instance::pid_alive(i.pid))
        .unwrap_or(false);
    match instance::decide(existing, &exe, alive) {
        instance::InstanceDecision::StartFresh => true,
        // Logon autostart while a copy already runs: exit silently —
        // no browser popup, no replace prompt at every logon.
        _ if autostart_run => false,
        instance::InstanceDecision::OpenExisting(info) => {
            // Same build already running: still verify/repair firewall so
            // a blocked control port gets fixed on re-double-click, then
            // show its application window (never a second copy, never a
            // browser unless that instance is in WebView2 fallback).
            ensure_teacher_firewall(DEFAULT_TCP_PORT, DEFAULT_UDP_DISCOVERY_PORT);
            if !win_ui::signal_show_app_window() {
                open_browser(&format!("http://127.0.0.1:{}", info.http_port));
            }
            false
        }
        instance::InstanceDecision::AskReplace(info) => {
            let replace = win_ui::confirm_replace_instance(&info.exe, &exe, &info.room_name);
            if !replace {
                if !win_ui::signal_show_app_window() {
                    open_browser(&format!("http://127.0.0.1:{}", info.http_port));
                }
                return false;
            }
            if instance::terminate(info.pid) {
                // Give sockets a moment to release before binding.
                std::thread::sleep(Duration::from_millis(800));
                true
            } else {
                win_ui::info_message(
                    "Em chưa dừng được bản QLPM-AI cũ đang chạy. Thầy bấm chuột phải vào biểu tượng QLPM-AI ở khay hệ thống (góc dưới phải màn hình), chọn Thoát, rồi nhấp đúp lại bản mới giúp em.",
                    true,
                );
                false
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args
        .first()
        .map(|a| a == "--setup-firewall")
        .unwrap_or(false)
    {
        #[cfg(windows)]
        {
            let tcp = args
                .get(1)
                .and_then(|v| v.parse().ok())
                .unwrap_or(DEFAULT_TCP_PORT);
            let udp = args
                .get(2)
                .and_then(|v| v.parse().ok())
                .unwrap_or(DEFAULT_UDP_DISCOVERY_PORT);
            std::process::exit(if setup_teacher_firewall(tcp, udp).is_ok() {
                0
            } else {
                1
            });
        }
        #[cfg(not(windows))]
        std::process::exit(0);
    }
    if args
        .first()
        .map(|a| a == "--setup-mobile-firewall")
        .unwrap_or(false)
    {
        #[cfg(windows)]
        {
            let port = args
                .get(1)
                .and_then(|v| v.parse().ok())
                .unwrap_or(mobile_lan::DEFAULT_MOBILE_HTTP_PORT);
            std::process::exit(if firewall::setup_mobile_firewall(port).is_ok() {
                0
            } else {
                1
            });
        }
        #[cfg(not(windows))]
        std::process::exit(0);
    }
    let autostart_run = !args.is_empty() && args.iter().all(|a| a == autostart::AUTOSTART_ARG);
    if (args.is_empty() || autostart_run) && !handle_existing_instance(autostart_run) {
        return;
    }
    match parse_serve_args(&args) {
        Ok(None) => print_banner(),
        Ok(Some(cfg)) => {
            // Only the double-click run pops a message box on failure;
            // logon autostart stays silent.
            let show_error = cfg.show_window || cfg.open_browser;
            if let Err(err) = run_serve(cfg) {
                if show_error {
                    // Ports busy but no registry entry we can trust: tell
                    // the teacher instead of silently opening a possibly
                    // old instance's UI.
                    let msg = format!("Máy chủ QLPM-AI chưa khởi động được: {err}\n\nCó thể một bản QLPM-AI cũ vẫn đang chạy ở khay hệ thống (góc dưới phải màn hình). Thầy bấm chuột phải vào biểu tượng QLPM-AI, chọn Thoát, rồi nhấp đúp lại bản mới giúp em.");
                    println!("[QLPM-AI] {msg}");
                    win_ui::info_message(&msg, true);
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
        // Nhấp đúp: mở cửa sổ chương trình, không mở trình duyệt.
        assert!(double_click.show_window);
        assert!(!double_click.open_browser);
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

        // Logon autostart: tray only, no window/browser popup.
        let autostart = parse_serve_args(&["--autostart".to_string()])
            .unwrap()
            .unwrap();
        assert!(autostart.tray_mode);
        assert!(!autostart.show_window);
        assert!(!autostart.open_browser);
        assert!(double_click.tray_mode);

        let room_args: Vec<String> = ["--serve", "--room", "phongmay"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        assert!(parse_serve_args(&room_args).is_err());
    }

    #[test]
    fn new_install_dir_reuses_old_server_data_and_room_config() {
        let base = std::env::temp_dir().join(format!(
            "qlpm-teacher-state-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let old_install = base.join("old");
        let old_data = old_install.join("server_data");
        let new_install = base.join("new");
        std::fs::create_dir_all(&old_data).unwrap();
        std::fs::create_dir_all(&new_install).unwrap();
        std::fs::write(old_install.join("teacher_rooms.conf"), "rooms").unwrap();
        std::fs::write(old_install.join("teacher_config.conf"), "config").unwrap();
        std::fs::write(old_data.join("update_signing_key.conf"), "key").unwrap();
        std::fs::write(old_data.join("machine_numbers.tsv"), "07").unwrap();
        let pointer = base.join("state").join("teacher_state.conf");
        remember_teacher_state(&pointer, &old_install, &old_data);

        let mut cfg = ServeConfig {
            tray_mode: true,
            data_dir: new_install.join("server_data"),
            ..ServeConfig::default()
        };
        resolve_teacher_state(&mut cfg, &new_install, Some(&pointer));
        assert_eq!(cfg.data_dir, new_install.join("server_data"));
        assert_eq!(
            std::fs::read_to_string(new_install.join("server_data/update_signing_key.conf"))
                .unwrap(),
            "key"
        );
        assert_eq!(
            std::fs::read_to_string(new_install.join("teacher_rooms.conf")).unwrap(),
            "rooms"
        );
        assert_eq!(
            std::fs::read_to_string(old_data.join("machine_numbers.tsv")).unwrap(),
            "07"
        );

        // Thư mục mới đã có cấu hình riêng thì cấu hình không bị ghi đè;
        // server_data đã sao chép sang thư mục mới nên dùng bản mới.
        std::fs::write(new_install.join("teacher_rooms.conf"), "new-rooms").unwrap();
        let mut cfg2 = ServeConfig {
            tray_mode: true,
            data_dir: new_install.join("server_data"),
            ..ServeConfig::default()
        };
        resolve_teacher_state(&mut cfg2, &new_install, Some(&pointer));
        assert_eq!(cfg2.data_dir, new_install.join("server_data"));
        assert_eq!(
            std::fs::read_to_string(new_install.join("teacher_rooms.conf")).unwrap(),
            "new-rooms"
        );
        let _ = std::fs::remove_dir_all(&base);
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
        std::fs::write(
            &path,
            "# comment\nroom_secret=file-room-secret-0123456789ab\n",
        )
        .unwrap();
        let (from_file, generated) = resolve_room_secret_from(None, &path).unwrap();
        assert_eq!(from_file, "file-room-secret-0123456789ab");
        assert!(!generated);
        let _ = std::fs::remove_file(&path);
    }
}
