//! Real Windows OS integration helpers (and safe Linux/non-Windows fallbacks).
//! Zero external dependencies (pure Rust `std` + Win32 FFI for process/window/memory telemetry).

use crate::safeguard::ProcessSnapshot;
use qlpm_common::wol::parse_mac;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudentPaths {
    pub desktop: PathBuf,
    pub baitap: PathBuf,
    pub nopbai: PathBuf,
    pub archive: PathBuf,
    pub is_override: bool,
}

impl StudentPaths {
    /// Resolve real student paths:
    /// - When `workdir_override` is `Some(dir)` (tests / `--workdir`): uses `dir/Desktop`, `dir/BaiTap`, `dir/NopBai`, `dir/Archive`.
    /// - When `workdir_override` is `None` (production): uses `%USERPROFILE%\Desktop`, `Desktop\BaiTap`, `Desktop\NopBai`,
    ///   and `%LOCALAPPDATA%\QLPM-AI\Archive` (outside Desktop so Clear Desktop never archives into itself).
    pub fn resolve(workdir_override: Option<&Path>) -> Self {
        if let Some(dir) = workdir_override {
            return Self {
                desktop: dir.join("Desktop"),
                baitap: dir.join("BaiTap"),
                nopbai: dir.join("NopBai"),
                archive: dir.join("Archive"),
                is_override: true,
            };
        }

        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("qlpm_user"));
        let desktop = home.join("Desktop");
        let baitap = desktop.join("BaiTap");
        let nopbai = desktop.join("NopBai");
        let local_app_data = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local").join("share"));
        let archive = local_app_data.join("QLPM-AI").join("Archive");

        Self {
            desktop,
            baitap,
            nopbai,
            archive,
            is_override: false,
        }
    }
}

pub fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Map a raw computer name onto the server's machine_id alphabet
/// (`[A-Za-z0-9_-]{1,64}`, see qlpm_common::protocol::validate_machine_id).
/// A name with spaces or Vietnamese diacritics used to be sent verbatim and
/// rejected at every handshake, so the machine never appeared on the
/// teacher grid while the installer's diagnostic (random `DIAG-…` id)
/// passed. Deterministic: the same computer name always yields the same id.
pub fn sanitize_machine_id(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(64));
    for ch in raw.trim().chars() {
        if out.len() >= 64 {
            break;
        }
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "MAY-01".to_string()
    } else {
        out
    }
}

pub fn detect_machine_id() -> String {
    let raw = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_default();
    sanitize_machine_id(&raw)
}

pub fn detect_student_name() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Học sinh".to_string())
}

fn normalize_mac(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"');
    let bytes = parse_mac(trimmed).ok()?;
    if bytes == [0, 0, 0, 0, 0, 0] {
        return None;
    }
    Some(format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5]
    ))
}

/// Detect the workstation's real physical MAC address for Wake-on-LAN.
pub fn detect_mac_address() -> String {
    #[cfg(windows)]
    {
        if let Ok(out) = run_hidden_command("getmac", &["/FO".into(), "CSV".into(), "/NH".into()]) {
            for line in out.lines() {
                if let Some(first_col) = line.split(',').next() {
                    if let Some(mac) = normalize_mac(first_col) {
                        return mac;
                    }
                }
            }
        }
    }

    #[cfg(unix)]
    {
        if let Ok(entries) = std::fs::read_dir("/sys/class/net") {
            let mut candidates: Vec<String> = Vec::new();
            for entry in entries.flatten() {
                let iface = entry.file_name().to_string_lossy().to_string();
                if iface == "lo" {
                    continue;
                }
                if let Ok(addr) = std::fs::read_to_string(entry.path().join("address")) {
                    if let Some(mac) = normalize_mac(&addr) {
                        candidates.push(mac);
                    }
                }
            }
            if let Some(first) = candidates.into_iter().next() {
                return first;
            }
        }
    }

    "00:00:00:00:00:00".to_string()
}

pub fn run_hidden_command(program: &str, args: &[String]) -> Result<String, String> {
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("Không chạy được '{program}': {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if out.status.success() {
        Ok(stdout)
    } else {
        Err(format!(
            "Lệnh '{program}' thoát mã {:?}: {} {}",
            out.status.code(),
            stdout.trim(),
            stderr.trim()
        ))
    }
}

/// Quote one argument for a Windows command line (CreateProcess/ShellExecute
/// parameter string rules): wrap in quotes when needed, escape embedded quotes
/// and trailing backslashes.
pub fn quote_windows_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| c.is_whitespace() || c == '"') {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(backslashes));
                backslashes = 0;
                out.push(c);
            }
        }
    }
    out.push_str(&"\\".repeat(backslashes * 2));
    out.push('"');
    out
}

/// Launch an allowlisted application directly via ShellExecuteW (C8) — no
/// `cmd /C start`, no shell interpretation of the program or its arguments.
/// `program_path` must already be a validated, existing absolute path
/// (see `actions::resolve_launch_path`).
pub fn launch_app_direct(
    program_path: &Path,
    args: &[String],
    maximize: bool,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(
                hwnd: *mut c_void,
                lp_operation: *const u16,
                lp_file: *const u16,
                lp_parameters: *const u16,
                lp_directory: *const u16,
                n_show_cmd: i32,
            ) -> isize;
        }
        fn wide(s: &str) -> Vec<u16> {
            s.encode_utf16().chain(std::iter::once(0)).collect()
        }
        let op = wide("open");
        let file = wide(&program_path.to_string_lossy());
        let params = wide(
            &args
                .iter()
                .map(|a| quote_windows_arg(a))
                .collect::<Vec<_>>()
                .join(" "),
        );
        let dir = program_path
            .parent()
            .map(|d| wide(&d.to_string_lossy()))
            .unwrap_or_else(|| wide(""));
        const SW_SHOWNORMAL: i32 = 1;
        const SW_SHOWMAXIMIZED: i32 = 3;
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                file.as_ptr(),
                if args.is_empty() {
                    std::ptr::null()
                } else {
                    params.as_ptr()
                },
                dir.as_ptr(),
                if maximize {
                    SW_SHOWMAXIMIZED
                } else {
                    SW_SHOWNORMAL
                },
            )
        };
        // ShellExecuteW returns > 32 on success; <= 32 is an error code.
        if rc > 32 {
            Ok(())
        } else {
            Err(format!(
                "Không mở được ứng dụng '{}' (ShellExecuteW mã {rc})",
                program_path.display()
            ))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (args, maximize);
        Err(format!(
            "Mở ứng dụng trực tiếp chỉ hỗ trợ trên Windows: {}",
            program_path.display()
        ))
    }
}

/// Bảo đảm Desktop, Desktop\BaiTap và Desktop\NopBai tồn tại (tạo nếu thiếu).
/// Gọi trước PushFile/CollectFiles để học sinh luôn thấy hai thư mục chuẩn.
pub fn ensure_student_folders(paths: &StudentPaths) -> Result<(), String> {
    for dir in [&paths.desktop, &paths.baitap, &paths.nopbai] {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Không tạo được thư mục '{}': {e}", dir.display()))?;
    }
    Ok(())
}

/// Báo Explorer làm mới thư mục/tệp vừa thay đổi (SHChangeNotify), để học sinh
/// thấy ngay thư mục BaiTap/NopBai và tệp giáo viên vừa gửi trên Desktop.
pub fn notify_explorer_changed(path: &Path) {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        #[link(name = "shell32")]
        extern "system" {
            fn SHChangeNotify(
                event_id: i32,
                flags: u32,
                item1: *const c_void,
                item2: *const c_void,
            );
        }
        const SHCNE_UPDATEDIR: i32 = 0x0000_1000;
        const SHCNE_CREATE: i32 = 0x0000_0002;
        const SHCNF_PATHW: u32 = 0x0005;
        const SHCNF_FLUSH: u32 = 0x1000;
        let wide: Vec<u16> = path
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let event = if path.is_dir() {
                SHCNE_UPDATEDIR
            } else {
                SHCNE_CREATE
            };
            SHChangeNotify(
                event,
                SHCNF_PATHW | SHCNF_FLUSH,
                wide.as_ptr() as *const c_void,
                std::ptr::null(),
            );
            if let Some(parent) = path.parent() {
                let parent_wide: Vec<u16> = parent
                    .to_string_lossy()
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                SHChangeNotify(
                    SHCNE_UPDATEDIR,
                    SHCNF_PATHW | SHCNF_FLUSH,
                    parent_wide.as_ptr() as *const c_void,
                    std::ptr::null(),
                );
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
}

/// Mở Explorer tới thư mục chứa tệp và chọn sẵn tệp (explorer.exe /select,...).
/// Dùng khi giáo viên gửi bài vào BaiTap để học sinh thấy ngay tệp vừa nhận.
pub fn open_folder_select_file(file_path: &Path) -> Result<String, String> {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(
                hwnd: *mut c_void,
                lp_operation: *const u16,
                lp_file: *const u16,
                lp_parameters: *const u16,
                lp_directory: *const u16,
                n_show_cmd: i32,
            ) -> isize;
        }
        fn wide(s: &str) -> Vec<u16> {
            s.encode_utf16().chain(std::iter::once(0)).collect()
        }
        let op = wide("open");
        let explorer = wide("explorer.exe");
        // /select,"<đường dẫn đầy đủ>" — dấu phẩy + đường dẫn trong ngoặc kép.
        let params = wide(&format!(
            "/select,{}",
            quote_windows_arg(&file_path.to_string_lossy())
        ));
        const SW_SHOWNORMAL: i32 = 1;
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                explorer.as_ptr(),
                params.as_ptr(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if rc > 32 {
            Ok(format!(
                "Đã mở thư mục và chọn sẵn tệp '{}'",
                file_path.display()
            ))
        } else {
            Err(format!(
                "Không mở được Explorer tới '{}' (ShellExecuteW mã {rc})",
                file_path.display()
            ))
        }
    }
    #[cfg(not(windows))]
    {
        Err(format!(
            "Mở thư mục bằng Explorer chỉ hỗ trợ trên Windows: {}",
            file_path.display()
        ))
    }
}

/// Mở một thư mục trong Explorer (dùng khi giáo viên gửi cả thư mục:
/// mở thư mục gốc đã gửi trong `Desktop\BaiTap` đúng một lần).
pub fn open_folder(folder_path: &Path) -> Result<String, String> {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(
                hwnd: *mut c_void,
                lp_operation: *const u16,
                lp_file: *const u16,
                lp_parameters: *const u16,
                lp_directory: *const u16,
                n_show_cmd: i32,
            ) -> isize;
        }
        fn wide(s: &str) -> Vec<u16> {
            s.encode_utf16().chain(std::iter::once(0)).collect()
        }
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                wide("open").as_ptr(),
                wide("explorer.exe").as_ptr(),
                wide(&quote_windows_arg(&folder_path.to_string_lossy())).as_ptr(),
                std::ptr::null(),
                1, // SW_SHOWNORMAL
            )
        };
        if rc > 32 {
            Ok(format!("Đã mở thư mục '{}'", folder_path.display()))
        } else {
            Err(format!(
                "Không mở được thư mục '{}' (ShellExecuteW mã {rc})",
                folder_path.display()
            ))
        }
    }
    #[cfg(not(windows))]
    {
        Err(format!(
            "Mở thư mục bằng Explorer chỉ hỗ trợ trên Windows: {}",
            folder_path.display()
        ))
    }
}

/// Định dạng không bao giờ tự mở bằng ứng dụng mặc định trên máy học
/// sinh: chương trình/script/lối tắt. Giáo viên chọn "gửi + mở file"
/// với các định dạng này thì tệp vẫn được lưu, agent chỉ không chạy nó
/// (tránh biến lệnh gửi bài thành lệnh chạy chương trình từ xa).
pub fn open_file_blocked_reason(file_path: &Path) -> Option<String> {
    const BLOCKED: &[&str] = &[
        "exe",
        "bat",
        "cmd",
        "com",
        "scr",
        "msi",
        "msp",
        "ps1",
        "psm1",
        "vbs",
        "vbe",
        "js",
        "jse",
        "wsf",
        "wsh",
        "hta",
        "lnk",
        "url",
        "reg",
        "cpl",
        "inf",
        "jar",
        "gadget",
        "application",
        "appref-ms",
        "scf",
        "pif",
    ];
    let ext = file_path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if BLOCKED.contains(&ext.as_str()) {
        Some(format!(
            "không tự mở tệp '.{ext}' vì đây là định dạng chương trình/script (tệp đã lưu an toàn, học sinh tự mở nếu giáo viên yêu cầu)"
        ))
    } else {
        None
    }
}

/// Mở chính tệp bằng ứng dụng mặc định của Windows (ShellExecuteW
/// "open"). Lỗi mở (chưa có ứng dụng gắn với định dạng, v.v.) trả về
/// `Err` để ghi vào ack — tệp đã lưu rồi nên không coi là gửi thất bại.
pub fn open_file_default(file_path: &Path) -> Result<String, String> {
    if let Some(reason) = open_file_blocked_reason(file_path) {
        return Err(format!("Đã lưu tệp nhưng {reason}"));
    }
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(
                hwnd: *mut c_void,
                lp_operation: *const u16,
                lp_file: *const u16,
                lp_parameters: *const u16,
                lp_directory: *const u16,
                n_show_cmd: i32,
            ) -> isize;
        }
        fn wide(s: &str) -> Vec<u16> {
            s.encode_utf16().chain(std::iter::once(0)).collect()
        }
        let dir = file_path
            .parent()
            .map(|d| wide(&d.to_string_lossy()))
            .unwrap_or_else(|| wide(""));
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                wide("open").as_ptr(),
                wide(&file_path.to_string_lossy()).as_ptr(),
                std::ptr::null(),
                dir.as_ptr(),
                1, // SW_SHOWNORMAL
            )
        };
        if rc > 32 {
            Ok(format!(
                "Đã mở tệp '{}' bằng ứng dụng mặc định",
                file_path.display()
            ))
        } else {
            // 31 = SE_ERR_NOASSOC: chưa có ứng dụng gắn với định dạng.
            let hint = if rc == 31 {
                "máy học sinh chưa có ứng dụng mặc định cho định dạng tệp này"
            } else if rc == 5 {
                "Windows từ chối quyền mở tệp"
            } else {
                "Windows không mở được tệp"
            };
            Err(format!(
                "Đã lưu tệp '{}' nhưng chưa mở được: {hint} (ShellExecuteW mã {rc})",
                file_path.display()
            ))
        }
    }
    #[cfg(not(windows))]
    {
        Err(format!(
            "Đã lưu tệp '{}' nhưng mở bằng ứng dụng mặc định chỉ hỗ trợ trên Windows",
            file_path.display()
        ))
    }
}

/// Pure kill-target validation (C8): never PID <= 4 (Idle/System), never the
/// agent itself, never a protected/system process by name.
pub fn validate_kill_pid(pid: u32, own_pid: u32, exe_name: Option<&str>) -> Result<(), String> {
    validate_kill_pid_at(pid, own_pid, exe_name, None)
}

/// Như [`validate_kill_pid`] nhưng xét bảo vệ theo đường dẫn exe thật:
/// exe giả mạo tên hệ thống ở thư mục học sinh thì đóng được theo PID,
/// tiến trình hệ thống thật (neo thư mục hệ thống) vẫn bị từ chối.
pub fn validate_kill_pid_at(
    pid: u32,
    own_pid: u32,
    exe_name: Option<&str>,
    exe_path: Option<&str>,
) -> Result<(), String> {
    validate_kill_pid_with_own(
        pid,
        own_pid,
        exe_name,
        exe_path,
        crate::actions::own_exe_path_normalized().as_deref(),
    )
}

/// Như [`validate_kill_pid_at`] với đường dẫn exe đang chạy cho trước:
/// tiến trình trùng exe đang chạy (watchdog/worker cùng một file,
/// PID khác) cũng không bao giờ bị kết thúc, kể cả khi MayTram cài
/// trong hồ sơ người dùng/ProgramData và tên bị xếp là giả mạo.
pub fn validate_kill_pid_with_own(
    pid: u32,
    own_pid: u32,
    exe_name: Option<&str>,
    exe_path: Option<&str>,
    own_exe_path: Option<&str>,
) -> Result<(), String> {
    if pid <= 4 {
        return Err(format!("Từ chối kết thúc tiến trình hệ thống PID {pid}."));
    }
    if pid == own_pid {
        return Err("Từ chối tự kết thúc chính MayTram.".to_string());
    }
    if let (Some(path), Some(own)) = (exe_path, own_exe_path) {
        if !path.trim().is_empty()
            && crate::actions::normalize_windows_path(path)
                == crate::actions::normalize_windows_path(own)
        {
            return Err("Từ chối kết thúc tiến trình trùng exe MayTram đang chạy.".to_string());
        }
    }
    // Tên trùng exe đang chạy mà không đọc được đường dẫn: không
    // phân biệt được bản giả với watchdog/worker nên từ chối.
    if let (Some(name), Some(own)) = (exe_name, own_exe_path) {
        let own_name = crate::actions::normalize_windows_path(own)
            .rsplit('\\')
            .next()
            .unwrap_or("")
            .to_string();
        let path_unknown = exe_path.is_none_or(|path| path.trim().is_empty());
        if path_unknown && name.trim().eq_ignore_ascii_case(&own_name) {
            return Err(
                "Từ chối kết thúc tiến trình trùng tên exe MayTram đang chạy khi không xác minh được đường dẫn."
                    .to_string(),
            );
        }
    }
    if let Some(name) = exe_name {
        if crate::actions::is_protected_process_at(name, exe_path.unwrap_or("")) {
            return Err(format!(
                "Từ chối kết thúc tiến trình hệ thống/được bảo vệ '{name}' (PID {pid})."
            ));
        }
    }
    Ok(())
}

/// Terminate ONE process by PID (never its tree, C7/C8), after validation.
/// The process name is re-checked from a fresh snapshot right before killing
/// to narrow the PID-reuse race.
pub fn kill_pid(pid: u32) -> Result<String, String> {
    let own_pid = std::process::id();
    #[cfg(windows)]
    {
        let target = enumerate_live_processes()
            .into_iter()
            .find(|p| p.pid == pid);
        // Fail-closed: không tìm/xác minh được tiến trình đích thì
        // không giết theo PID mù (PID có thể đã tái dùng hoặc là
        // watchdog/worker không liệt kê được).
        let Some(target) = target else {
            return Err(format!(
                "Từ chối kết thúc PID {pid}: không xác minh được tiến trình đích."
            ));
        };
        let target = Some(target);
        validate_kill_pid_at(
            pid,
            own_pid,
            target.as_ref().map(|p| p.exe_name.as_str()),
            target.as_ref().map(|p| p.exe_path.as_str()),
        )?;
        return run_hidden_command(
            "taskkill.exe",
            &["/F".into(), "/PID".into(), pid.to_string()],
        );
    }
    #[cfg(not(windows))]
    {
        validate_kill_pid(pid, own_pid, None)?;
        Ok(format!("[Dry-run non-Windows] taskkill /F /PID {pid}"))
    }
}

/// Terminate processes by image name (validated, protected names refused,
/// no process-tree kill).
pub fn kill_image(image_name: &str) -> Result<String, String> {
    let name = crate::actions::validate_process_image_name(image_name)?;
    #[cfg(windows)]
    {
        return run_hidden_command("taskkill.exe", &["/F".into(), "/IM".into(), name]);
    }
    #[cfg(not(windows))]
    {
        Ok(format!("[Dry-run non-Windows] taskkill /F /IM {name}"))
    }
}

pub fn hide_console_if_windows() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn FreeConsole() -> i32;
            fn CreateFileW(
                name: *const u16,
                access: u32,
                share: u32,
                attrs: *mut core::ffi::c_void,
                disposition: u32,
                flags: u32,
                template: *mut core::ffi::c_void,
            ) -> *mut core::ffi::c_void;
            fn SetStdHandle(kind: u32, handle: *mut core::ffi::c_void) -> i32;
        }
        unsafe {
            let _ = FreeConsole();
            // FreeConsole closes the console but leaves the std handles
            // pointing at closed handles. Inheriting those into a child
            // makes CreateProcess fail with os error 6 ("handle is
            // invalid") and eprintln! panic — together they killed the
            // watchdog before the worker/tray ever appeared in real
            // testing. Point stdin/stdout/stderr at NUL instead; the
            // handle is intentionally leaked for the process lifetime.
            let nul: Vec<u16> = "NUL\0".encode_utf16().collect();
            const GENERIC_READ: u32 = 0x8000_0000;
            const GENERIC_WRITE: u32 = 0x4000_0000;
            const FILE_SHARE_READ_WRITE: u32 = 0x0000_0003;
            const OPEN_EXISTING: u32 = 3;
            let handle = CreateFileW(
                nul.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ_WRITE,
                core::ptr::null_mut(),
                OPEN_EXISTING,
                0,
                core::ptr::null_mut(),
            );
            if !handle.is_null() && handle as isize != -1 {
                const STD_INPUT_HANDLE: u32 = 0xFFFF_FFF6;
                const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5;
                const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4;
                let _ = SetStdHandle(STD_INPUT_HANDLE, handle);
                let _ = SetStdHandle(STD_OUTPUT_HANDLE, handle);
                let _ = SetStdHandle(STD_ERROR_HANDLE, handle);
            }
        }
    }
}

#[cfg(windows)]
mod win_telemetry {
    use super::ProcessSnapshot;
    use std::collections::HashMap;
    use std::ffi::c_void;

    type HANDLE = *mut c_void;
    type HWND = *mut c_void;
    const INVALID_HANDLE_VALUE: HANDLE = (-1isize) as HANDLE;
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const PROCESS_VM_READ: u32 = 0x0010;
    /// ProcessCommandLineInformation (Windows 8.1+): trả UNICODE_STRING
    /// command line của tiến trình đích trong cùng buffer cấp phát.
    const PROCESS_COMMAND_LINE_INFORMATION: u32 = 60;

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> HANDLE;
        fn Process32FirstW(h_snapshot: HANDLE, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(h_snapshot: HANDLE, lppe: *mut ProcessEntry32W) -> i32;
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32)
            -> HANDLE;
        fn QueryFullProcessImageNameW(
            h_process: HANDLE,
            dw_flags: u32,
            lp_exe_name: *mut u16,
            lpdw_size: *mut u32,
        ) -> i32;
        fn CloseHandle(h_object: HANDLE) -> i32;
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }

    #[link(name = "ntdll")]
    extern "system" {
        fn NtSuspendProcess(h_process: HANDLE) -> i32;
        fn NtResumeProcess(h_process: HANDLE) -> i32;
        fn NtQueryInformationProcess(
            h_process: HANDLE,
            info_class: u32,
            buffer: *mut c_void,
            buffer_len: u32,
            return_len: *mut u32,
        ) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(
            lp_enum_func: unsafe extern "system" fn(HWND, isize) -> i32,
            l_param: isize,
        ) -> i32;
        fn IsWindowVisible(hwnd: HWND) -> i32;
        fn GetWindowTextW(hwnd: HWND, lp_string: *mut u16, n_max_count: i32) -> i32;
        fn GetWindowThreadProcessId(hwnd: HWND, lpdw_process_id: *mut u32) -> u32;
        fn GetForegroundWindow() -> HWND;
        fn GetClassNameW(hwnd: HWND, lp_class_name: *mut u16, n_max_count: i32) -> i32;
        fn PostMessageW(hwnd: HWND, msg: u32, w_param: usize, l_param: isize) -> i32;
        fn IsWindow(hwnd: HWND) -> i32;
    }

    unsafe extern "system" fn enum_window_cb(hwnd: HWND, l_param: isize) -> i32 {
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let mut buf = [0u16; 256];
        let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), 255);
        if len <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&buf[..len as usize]);
        let trimmed = title.trim();
        if trimmed.is_empty() {
            return 1;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != 0 {
            let map = &mut *(l_param as *mut HashMap<u32, String>);
            map.entry(pid)
                .and_modify(|existing| {
                    if existing.len() < 400 {
                        existing.push_str(" | ");
                        existing.push_str(trimmed);
                    }
                })
                .or_insert_with(|| trimmed.to_string());
        }
        1
    }

    /// Đường dẫn exe thật của một PID; rỗng khi không mở/đọc được.
    unsafe fn process_image_path(pid: u32) -> String {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
        CloseHandle(handle);
        if ok == 0 || size == 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..size as usize])
    }

    /// Command line của tiến trình đích qua
    /// NtQueryInformationProcess(ProcessCommandLineInformation).
    /// Mọi lỗi (thiếu quyền, Windows cũ, buffer lạ) đều trả rỗng để
    /// SafeGuard fallback theo tiêu đề cửa sổ, không giết nhầm Java học tập.
    unsafe fn process_command_line(pid: u32) -> String {
        for access in [
            PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ,
        ] {
            let handle = OpenProcess(access, 0, pid);
            if handle.is_null() {
                continue;
            }
            let mut needed: u32 = 0;
            let status = NtQueryInformationProcess(
                handle,
                PROCESS_COMMAND_LINE_INFORMATION,
                std::ptr::null_mut(),
                0,
                &mut needed,
            );
            // STATUS_INFO_LENGTH_MISMATCH (0xC0000004) kèm độ dài cần thiết
            // là đường đi bình thường của lần gọi dò kích thước.
            if needed == 0 || needed > 64 * 1024 {
                CloseHandle(handle);
                let _ = status;
                continue;
            }
            let mut buffer = vec![0u8; needed as usize];
            let mut returned: u32 = 0;
            let status = NtQueryInformationProcess(
                handle,
                PROCESS_COMMAND_LINE_INFORMATION,
                buffer.as_mut_ptr() as *mut c_void,
                needed,
                &mut returned,
            );
            CloseHandle(handle);
            if status != 0 || (returned as usize) > buffer.len() || buffer.len() < 16 {
                continue;
            }
            // UNICODE_STRING { Length: u16, MaximumLength: u16, (đệm),
            // Buffer: *mut u16 } ở đầu buffer; chuỗi nằm trong cùng cấp phát.
            // Đọc con trỏ theo đúng kích thước con trỏ của kiến trúc
            // (i686: 4 byte — mảng [u8; 8] cố định không biên dịch được).
            let length = u16::from_ne_bytes([buffer[0], buffer[1]]) as usize;
            let max_length = u16::from_ne_bytes([buffer[2], buffer[3]]) as usize;
            let ptr_offset = std::mem::size_of::<usize>();
            if buffer.len() < ptr_offset + std::mem::size_of::<usize>() {
                continue;
            }
            let str_ptr = std::ptr::read_unaligned(buffer.as_ptr().add(ptr_offset) as *const usize);
            let base = buffer.as_ptr() as usize;
            if length == 0
                || length % 2 != 0
                || length > max_length
                || str_ptr < base
                || str_ptr
                    .checked_add(length)
                    .map_or(true, |end| end > base + buffer.len())
            {
                continue;
            }
            let units: Vec<u16> = (0..length / 2)
                .map(|i| {
                    let off = str_ptr - base + i * 2;
                    u16::from_ne_bytes([buffer[off], buffer[off + 1]])
                })
                .collect();
            return String::from_utf16_lossy(&units);
        }
        String::new()
    }

    pub fn suspend_resume_process(
        pid: u32,
        expected_path: &str,
        suspend: bool,
    ) -> Result<(), String> {
        const PROCESS_SUSPEND_RESUME: u32 = 0x0800;
        if pid <= 4 || pid == std::process::id() {
            return Err(format!(
                "Từ chối đóng băng/tiếp tục PID hệ thống hoặc MayTram {pid}."
            ));
        }
        unsafe {
            let actual_path = process_image_path(pid);
            if actual_path.is_empty() || !actual_path.eq_ignore_ascii_case(expected_path.trim()) {
                return Err(format!(
                    "Không xác minh được đường dẫn ứng dụng thực hành PID {pid} nên không đóng băng/tiếp tục."
                ));
            }
            let handle = OpenProcess(
                PROCESS_SUSPEND_RESUME | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            );
            if handle.is_null() {
                return Err(format!(
                    "Không mở được ứng dụng thực hành PID {pid} để đóng băng/tiếp tục."
                ));
            }
            // Kiểm tra lại đường dẫn bằng chính handle sẽ dùng, tránh PID tái dùng.
            let mut buf = [0u16; 1024];
            let mut size = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
            let handle_path = if ok != 0 && size > 0 {
                String::from_utf16_lossy(&buf[..size as usize])
            } else {
                String::new()
            };
            if !handle_path.eq_ignore_ascii_case(expected_path.trim()) {
                CloseHandle(handle);
                return Err(format!(
                    "Ứng dụng thực hành PID {pid} đã thay đổi nên không đóng băng/tiếp tục."
                ));
            }
            let status = if suspend {
                NtSuspendProcess(handle)
            } else {
                NtResumeProcess(handle)
            };
            CloseHandle(handle);
            if status == 0 {
                Ok(())
            } else {
                Err(format!(
                    "Windows từ chối {} ứng dụng thực hành PID {pid} (mã NTSTATUS {status:#010x}).",
                    if suspend {
                        "đóng băng"
                    } else {
                        "tiếp tục"
                    }
                ))
            }
        }
    }

    pub fn enumerate_processes() -> Vec<ProcessSnapshot> {
        let mut titles: HashMap<u32, String> = HashMap::new();
        unsafe {
            let map_ptr = (&mut titles as *mut HashMap<u32, String>) as isize;
            EnumWindows(enum_window_cb, map_ptr);
        }

        let mut list = Vec::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap.is_null() || snap == INVALID_HANDLE_VALUE {
                return list;
            }
            let mut entry: ProcessEntry32W = std::mem::zeroed();
            entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    let nul = entry
                        .sz_exe_file
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.sz_exe_file.len());
                    let exe_name = String::from_utf16_lossy(&entry.sz_exe_file[..nul]);
                    let pid = entry.th32_process_id;
                    let window_title = titles.remove(&pid).unwrap_or_default();
                    // Chỉ đọc đường dẫn cho ứng dụng học tập và tiến
                    // trình tên hệ thống/được bảo vệ (phân biệt exe đổi
                    // tên giả mạo) và command line cho Java (Minecraft
                    // qua javaw không hiện tên game ở exe).
                    let exe_path = if crate::safeguard::is_learning_app(&exe_name)
                        || crate::actions::is_protected_process(&exe_name)
                    {
                        process_image_path(pid)
                    } else {
                        String::new()
                    };
                    let command_line = if exe_name.eq_ignore_ascii_case("java.exe")
                        || exe_name.eq_ignore_ascii_case("javaw.exe")
                    {
                        process_command_line(pid)
                    } else {
                        String::new()
                    };
                    list.push(ProcessSnapshot {
                        pid,
                        exe_name,
                        exe_path,
                        command_line,
                        window_title,
                    });
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
        }
        list
    }

    /// Một cửa sổ top-level thô khi liệt kê đóng File Explorer.
    struct RawTopWindow {
        hwnd: usize,
        class_name: String,
        pid: u32,
        visible: bool,
    }

    unsafe extern "system" fn enum_top_window_cb(hwnd: HWND, l_param: isize) -> i32 {
        let mut class_buf = [0u16; 256];
        let class_len = GetClassNameW(hwnd, class_buf.as_mut_ptr(), 255).max(0) as usize;
        let class_name = String::from_utf16_lossy(&class_buf[..class_len.min(class_buf.len())]);
        // Chỉ giữ ứng viên lớp cửa sổ thư mục ngay từ callback: không
        // đọc đường dẫn exe cho mọi cửa sổ trên desktop.
        if crate::actions::is_explorer_file_window_class(&class_name) {
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            let list = &mut *(l_param as *mut Vec<RawTopWindow>);
            list.push(RawTopWindow {
                hwnd: hwnd as usize,
                class_name,
                pid,
                visible: IsWindowVisible(hwnd) != 0,
            });
        }
        1
    }

    /// Liệt kê cửa sổ thư mục File Explorer được phép đóng lúc này:
    /// lớp CabinetWClass/ExploreWClass, đang hiện, chủ sở hữu là
    /// explorer.exe thật (%SystemRoot%\explorer.exe — xác minh bằng
    /// đường dẫn exe của PID, không tin tên). Việc chọn lọc nằm ở
    /// helper thuần `actions::select_explorer_windows_to_close`.
    unsafe fn explorer_windows_to_close() -> Vec<usize> {
        let mut raw: Vec<RawTopWindow> = Vec::new();
        EnumWindows(
            enum_top_window_cb,
            &mut raw as *mut Vec<RawTopWindow> as isize,
        );
        // Đường dẫn exe theo PID, đọc một lần cho mỗi PID (thường chỉ
        // một explorer shell duy nhất).
        let mut path_by_pid: HashMap<u32, String> = HashMap::new();
        let candidates: Vec<crate::actions::ExplorerWindowCandidate> = raw
            .into_iter()
            .map(|window| {
                let exe_path = path_by_pid
                    .entry(window.pid)
                    .or_insert_with(|| process_image_path(window.pid))
                    .clone();
                let exe_name = exe_path
                    .rsplit(['\\', '/'])
                    .next()
                    .unwrap_or("")
                    .to_string();
                crate::actions::ExplorerWindowCandidate {
                    hwnd: window.hwnd,
                    class_name: window.class_name,
                    pid: window.pid,
                    exe_name,
                    exe_path,
                    visible: window.visible,
                }
            })
            .collect();
        crate::actions::select_explorer_windows_to_close(
            &candidates,
            &crate::actions::system_root_normalized(),
        )
    }

    /// Đóng các cửa sổ thư mục File Explorer bằng WM_CLOSE gửi tới
    /// từng cửa sổ — KHÔNG BAO GIỜ giết tiến trình explorer.exe/shell
    /// (desktop/taskbar giữ nguyên). Trước khi gửi, mỗi HWND được
    /// kiểm tra lại còn tồn tại và vẫn thuộc danh sách được phép
    /// (tránh HWND tái dùng). Sau khi gửi, chờ ngắn rồi đếm lại số
    /// cửa sổ còn lại để báo cáo trung thực.
    pub fn close_explorer_file_windows() -> crate::actions::ExplorerCloseReport {
        const WM_CLOSE: u32 = 0x0010;
        unsafe {
            let targets = explorer_windows_to_close();
            let mut report = crate::actions::ExplorerCloseReport {
                found: targets.len(),
                ..Default::default()
            };
            if targets.is_empty() {
                return report;
            }
            // Kiểm tra lại ngay trước khi gửi: cửa sổ có thể đã đóng
            // và HWND bị tái dùng cho cửa sổ khác trong lúc chờ.
            let still_allowed = explorer_windows_to_close();
            for hwnd in &targets {
                if !still_allowed.contains(hwnd) || IsWindow(*hwnd as HWND) == 0 {
                    // Đã tự đóng trước khi gửi: không tính là lỗi gửi.
                    continue;
                }
                if PostMessageW(*hwnd as HWND, WM_CLOSE, 0, 0) != 0 {
                    report.posted += 1;
                } else {
                    report.post_failed += 1;
                }
            }
            // Explorer xử lý WM_CLOSE bất đồng bộ: chờ một nhịp rồi
            // đếm lại thật, thay vì tuyên bố đã đóng ngay khi gửi.
            std::thread::sleep(std::time::Duration::from_millis(500));
            report.remaining = explorer_windows_to_close().len();
            report
        }
    }

    pub fn foreground_info() -> Option<(u32, String, String)> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() {
                return None;
            }
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 {
                return None;
            }
            let mut title_buf = [0u16; 256];
            let tlen = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), 255).max(0) as usize;
            let title = String::from_utf16_lossy(&title_buf[..tlen])
                .trim()
                .to_string();

            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }
            let mut path_buf = [0u16; 512];
            let mut size = path_buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, path_buf.as_mut_ptr(), &mut size);
            CloseHandle(handle);
            if ok == 0 || size == 0 {
                return None;
            }
            let full = String::from_utf16_lossy(&path_buf[..size as usize]);
            let exe = full.rsplit(['\\', '/']).next().unwrap_or(&full).to_string();
            let label = if title.is_empty() { exe.clone() } else { title };
            Some((pid, exe, label))
        }
    }

    pub fn foreground_pid() -> Option<u32> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() {
                return None;
            }
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 {
                None
            } else {
                Some(pid)
            }
        }
    }

    pub fn memory_pct() -> u8 {
        unsafe {
            let mut ms: MemoryStatusEx = std::mem::zeroed();
            ms.dw_length = std::mem::size_of::<MemoryStatusEx>() as u32;
            if GlobalMemoryStatusEx(&mut ms) != 0 {
                ms.dw_memory_load.min(100) as u8
            } else {
                0
            }
        }
    }
}

pub fn suspend_process(pid: u32, expected_path: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        return win_telemetry::suspend_resume_process(pid, expected_path, true);
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, expected_path);
        Err("Đóng băng ứng dụng thực hành chỉ hỗ trợ trên Windows.".into())
    }
}

pub fn resume_process(pid: u32, expected_path: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        return win_telemetry::suspend_resume_process(pid, expected_path, false);
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, expected_path);
        Err("Tiếp tục ứng dụng thực hành chỉ hỗ trợ trên Windows.".into())
    }
}

pub fn enumerate_live_processes() -> Vec<ProcessSnapshot> {
    #[cfg(windows)]
    {
        return win_telemetry::enumerate_processes();
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Đóng cửa sổ thư mục File Explorer (WM_CLOSE từng cửa sổ
/// CabinetWClass/ExploreWClass của explorer.exe thật), không bao giờ
/// giết shell. Ngoài Windows trả báo cáo rỗng (không có cửa sổ nào).
pub fn close_explorer_file_windows() -> crate::actions::ExplorerCloseReport {
    #[cfg(windows)]
    {
        return win_telemetry::close_explorer_file_windows();
    }
    #[cfg(not(windows))]
    {
        crate::actions::ExplorerCloseReport::default()
    }
}

/// Return `(pid, active_exe, window_title)` of the foreground window in one Win32 pass.
pub fn get_foreground_info() -> Option<(u32, String, String)> {
    #[cfg(windows)]
    {
        return win_telemetry::foreground_info();
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn get_foreground_app() -> Option<(String, String)> {
    get_foreground_info().map(|(_, exe, title)| (exe, title))
}

/// PID owning the foreground window (SafeGuard judges titles foreground-only, C7).
pub fn get_foreground_pid() -> Option<u32> {
    #[cfg(windows)]
    {
        return win_telemetry::foreground_pid();
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn get_memory_pct() -> u8 {
    #[cfg(windows)]
    {
        return win_telemetry::memory_pct();
    }
    #[cfg(not(windows))]
    {
        0
    }
}

/// Parse `reg query ...\\ProfileList /s /v ProfileImagePath` output and return
/// the profile directory whose final component matches `username`.
pub fn parse_profile_image_path(reg_output: &str, username: &str) -> Option<PathBuf> {
    for line in reg_output.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("ProfileImagePath") {
            let rest = rest.trim();
            // Format: ProfileImagePath    REG_EXPAND_SZ    C:\\Users\\name
            let mut parts = rest.splitn(2, char::is_whitespace);
            let _ty = parts.next()?;
            let path = parts.next()?.trim();
            let base = path.rsplit(['\\', '/']).next().unwrap_or("");
            if base.eq_ignore_ascii_case(username) {
                return Some(PathBuf::from(path));
            }
        }
    }
    None
}

/// Username of the active console session (the student at the keyboard), which
/// may differ from the account the agent itself runs under (C9).
#[cfg(windows)]
fn active_console_username() -> Option<String> {
    use std::ffi::c_void;
    #[link(name = "kernel32")]
    extern "system" {
        fn WTSGetActiveConsoleSessionId() -> u32;
    }
    #[link(name = "wtsapi32")]
    extern "system" {
        fn WTSQuerySessionInformationW(
            h_server: *mut c_void,
            session_id: u32,
            wts_info_class: i32,
            pp_buffer: *mut *mut u16,
            p_bytes_returned: *mut u32,
        ) -> i32;
        fn WTSFreeMemory(p_memory: *mut c_void);
    }
    const WTS_USER_NAME: i32 = 5;
    unsafe {
        let session_id = WTSGetActiveConsoleSessionId();
        if session_id == 0xFFFF_FFFF {
            return None;
        }
        let mut buffer: *mut u16 = std::ptr::null_mut();
        let mut bytes: u32 = 0;
        let ok = WTSQuerySessionInformationW(
            std::ptr::null_mut(),
            session_id,
            WTS_USER_NAME,
            &mut buffer,
            &mut bytes,
        );
        if ok == 0 || buffer.is_null() {
            return None;
        }
        let len = (bytes as usize / 2).saturating_sub(1);
        let name = String::from_utf16_lossy(std::slice::from_raw_parts(buffer, len))
            .trim()
            .to_string();
        WTSFreeMemory(buffer as *mut c_void);
        if name.is_empty() {
            None
        } else {
            Some(name)
        }
    }
}

/// `%LOCALAPPDATA%` of the CURRENT console session's user (C9), so per-user
/// browser paths (Cốc Cốc/Chrome) resolve to the student's profile even when
/// the agent runs as SYSTEM/another admin. Falls back to this process's own
/// LOCALAPPDATA when the session user cannot be determined or matches us.
pub fn session_local_app_data() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if let Some(username) = active_console_username() {
            let own = std::env::var("USERNAME").unwrap_or_default();
            if !username.eq_ignore_ascii_case(&own) {
                if let Ok(out) = run_hidden_command(
                    "reg.exe",
                    &[
                        "query".into(),
                        r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList".into(),
                        "/s".into(),
                        "/v".into(),
                        "ProfileImagePath".into(),
                    ],
                ) {
                    if let Some(profile) = parse_profile_image_path(&out, &username) {
                        // ProfileImagePath may contain %SystemDrive% etc.
                        let expanded = crate::actions::expand_env_vars(&profile.to_string_lossy())
                            .map(PathBuf::from)
                            .unwrap_or(profile);
                        return Some(expanded.join("AppData").join("Local"));
                    }
                }
            }
        }
    }
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn student_paths_override_and_mac_normalization() {
        let override_dir = PathBuf::from("/tmp/qlpm_unit_override");
        let p = StudentPaths::resolve(Some(&override_dir));
        assert!(p.is_override);
        assert_eq!(p.desktop, override_dir.join("Desktop"));
        assert_eq!(p.baitap, override_dir.join("BaiTap"));
        assert_eq!(p.nopbai, override_dir.join("NopBai"));
        assert_eq!(p.archive, override_dir.join("Archive"));

        let prod = StudentPaths::resolve(None);
        assert!(!prod.is_override);
        assert_eq!(prod.baitap, prod.desktop.join("BaiTap"));
        assert_eq!(prod.nopbai, prod.desktop.join("NopBai"));
        assert!(!prod.archive.starts_with(&prod.desktop));

        assert_eq!(
            normalize_mac("\"aa-bb-cc-dd-ee-ff\""),
            Some("AA:BB:CC:DD:EE:FF".to_string())
        );
        assert_eq!(normalize_mac("00:00:00:00:00:00"), None);
    }

    #[test]
    fn open_file_never_auto_runs_programs_or_scripts() {
        for name in [
            "De.exe",
            "chay.BAT",
            "x.ps1",
            "x.lnk",
            "x.msi",
            "x.js",
            "bai.docx.exe",
        ] {
            assert!(
                open_file_blocked_reason(Path::new(name)).is_some(),
                "{name} must not auto-open"
            );
            assert!(open_file_default(Path::new(name)).is_err());
        }
        for name in [
            "De.docx",
            "Bai.sb3",
            "Hinh.png",
            "Bang.xlsx",
            "De.pdf",
            "khong-duoi",
        ] {
            assert!(
                open_file_blocked_reason(Path::new(name)).is_none(),
                "{name}"
            );
        }
    }

    #[test]
    fn machine_id_sanitized_to_server_alphabet() {
        assert_eq!(sanitize_machine_id("MAY01"), "MAY01");
        assert_eq!(sanitize_machine_id("PC-7A9_03"), "PC-7A9_03");
        assert_eq!(sanitize_machine_id("  MAY 01  "), "MAY-01");
        assert_eq!(sanitize_machine_id("Máy Học Sinh 1"), "M-y-H-c-Sinh-1");
        assert_eq!(sanitize_machine_id(""), "MAY-01");
        assert_eq!(sanitize_machine_id("!!!"), "MAY-01");
        assert_eq!(sanitize_machine_id(&"A".repeat(80)).len(), 64);
        for raw in ["MAY 01", "Máy 1", "a/b\\c:d", "-x-", ""] {
            assert!(
                qlpm_common::protocol::validate_machine_id(&sanitize_machine_id(raw)),
                "{raw:?} must sanitize to a valid machine_id"
            );
        }
    }

    #[test]
    fn kill_pid_validation_blocks_system_and_self() {
        assert!(validate_kill_pid(0, 100, None).is_err());
        assert!(validate_kill_pid(4, 100, Some("System")).is_err());
        assert!(validate_kill_pid(100, 100, Some("MayTram.exe")).is_err());
        assert!(validate_kill_pid(200, 100, Some("lsass.exe")).is_err());
        assert!(validate_kill_pid(200, 100, Some("explorer.exe")).is_err());
        assert!(validate_kill_pid(200, 100, Some("RobloxPlayerBeta.exe")).is_ok());
        assert!(kill_image("*.exe").is_err());
        assert!(kill_image("MayTram.exe").is_err());
    }

    #[test]
    fn windows_arg_quoting() {
        assert_eq!(quote_windows_arg("simple"), "simple");
        assert_eq!(
            quote_windows_arg("D:\\Bai Tap\\De 1.docx"),
            "\"D:\\Bai Tap\\De 1.docx\""
        );
        assert_eq!(quote_windows_arg(""), "\"\"");
        assert_eq!(quote_windows_arg("a\"b"), "\"a\\\"b\"");
    }

    #[test]
    fn profile_image_path_parsing() {
        let out = "HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\ProfileList\\S-1-5-21-1\n    ProfileImagePath    REG_EXPAND_SZ    C:\\Users\\hocsinh01\n\nHKEY_LOCAL_MACHINE\\...\\S-1-5-21-2\n    ProfileImagePath    REG_EXPAND_SZ    C:\\Users\\giaovien\n";
        assert_eq!(
            parse_profile_image_path(out, "HocSinh01"),
            Some(PathBuf::from("C:\\Users\\hocsinh01"))
        );
        assert_eq!(parse_profile_image_path(out, "khongco"), None);
    }

    #[test]
    fn kill_pid_never_kills_running_exe_sibling() {
        // Watchdog cùng exe đang chạy, PID khác, cài trong hồ sơ
        // người dùng: vẫn từ chối kết thúc.
        assert!(validate_kill_pid_with_own(
            200,
            100,
            Some("MayTram.exe"),
            Some(r"C:\Users\hocsinh\AppData\Local\QLPM-AI\MayTram.exe"),
            Some(r"c:\users\hocsinh\appdata\local\qlpm-ai\maytram.exe"),
        )
        .is_err());
        // Bản giả ở Downloads, không trùng exe đang chạy: đóng được.
        assert!(validate_kill_pid_with_own(
            200,
            100,
            Some("MayTram.exe"),
            Some(r"C:\Users\hocsinh\Downloads\MayTram.exe"),
            Some(r"c:\users\hocsinh\appdata\local\qlpm-ai\maytram.exe"),
        )
        .is_ok());
        // Tên trùng exe đang chạy nhưng không rõ đường dẫn: từ chối.
        assert!(validate_kill_pid_with_own(
            200,
            100,
            Some("MayTram.exe"),
            Some(""),
            Some(r"c:\qlpm-ai\maytram.exe"),
        )
        .is_err());
    }
}
