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

pub fn detect_machine_id() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "MAY-01".to_string())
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

pub fn spawn_detached_hidden(program: &str, args: &[String]) -> Result<(), String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("Không khởi chạy được '{program}': {e}"))
}

pub fn kill_pid(pid: u32) -> Result<String, String> {
    #[cfg(windows)]
    {
        return run_hidden_command(
            "taskkill.exe",
            &[
                "/F".into(),
                "/T".into(),
                "/PID".into(),
                pid.to_string(),
            ],
        );
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        Ok(format!("[Dry-run non-Windows] taskkill /F /T /PID {pid}"))
    }
}

pub fn kill_image(image_name: &str) -> Result<String, String> {
    #[cfg(windows)]
    {
        return run_hidden_command(
            "taskkill.exe",
            &["/F".into(), "/T".into(), "/IM".into(), image_name.to_string()],
        );
    }
    #[cfg(not(windows))]
    {
        let _ = image_name;
        Ok(format!(
            "[Dry-run non-Windows] taskkill /F /T /IM {image_name}"
        ))
    }
}

pub fn hide_console_if_windows() {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn FreeConsole() -> i32;
        }
        unsafe {
            let _ = FreeConsole();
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
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32) -> HANDLE;
        fn QueryFullProcessImageNameW(
            h_process: HANDLE,
            dw_flags: u32,
            lp_exe_name: *mut u16,
            lpdw_size: *mut u32,
        ) -> i32;
        fn CloseHandle(h_object: HANDLE) -> i32;
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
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
                    list.push(ProcessSnapshot {
                        pid,
                        exe_name,
                        command_line: String::new(),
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

    pub fn foreground_app() -> Option<(String, String)> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() {
                return None;
            }
            let mut title_buf = [0u16; 256];
            let tlen = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), 255).max(0) as usize;
            let title = String::from_utf16_lossy(&title_buf[..tlen]).trim().to_string();

            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 {
                return None;
            }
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
            let exe = full
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or(&full)
                .to_string();
            let label = if title.is_empty() { exe.clone() } else { title };
            Some((exe, label))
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

pub fn get_foreground_app() -> Option<(String, String)> {
    #[cfg(windows)]
    {
        return win_telemetry::foreground_app();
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

/// Show a compact Windows WinForms check-in dialog asking student for Full Name & Class.
/// Returns `Some((student_name, class_name))` on confirmation.
pub fn prompt_student_checkin(prompt: &str) -> Option<(String, String)> {
    #[cfg(windows)]
    {
        let safe_prompt = prompt.replace('\'', "''").replace('\n', " ");
        let script = format!(
            r#"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$form = New-Object System.Windows.Forms.Form
$form.Text = 'QLPM-AI v1.1 - Diem danh dau tiet'
$form.Size = New-Object System.Drawing.Size(390, 215)
$form.StartPosition = 'CenterScreen'
$form.TopMost = $true
$form.FormBorderStyle = 'FixedDialog'
$form.MaximizeBox = $false
$form.MinimizeBox = $false

$lbl = New-Object System.Windows.Forms.Label
$lbl.Location = New-Object System.Drawing.Point(16, 12)
$lbl.Size = New-Object System.Drawing.Size(344, 24)
$lbl.Text = '{safe_prompt}'
$form.Controls.Add($lbl)

$lblN = New-Object System.Windows.Forms.Label
$lblN.Location = New-Object System.Drawing.Point(16, 44)
$lblN.Size = New-Object System.Drawing.Size(90, 22)
$lblN.Text = 'Ho va ten:'
$form.Controls.Add($lblN)

$txtN = New-Object System.Windows.Forms.TextBox
$txtN.Location = New-Object System.Drawing.Point(110, 42)
$txtN.Size = New-Object System.Drawing.Size(246, 24)
$form.Controls.Add($txtN)

$lblC = New-Object System.Windows.Forms.Label
$lblC.Location = New-Object System.Drawing.Point(16, 80)
$lblC.Size = New-Object System.Drawing.Size(90, 22)
$lblC.Text = 'Lop:'
$form.Controls.Add($lblC)

$txtC = New-Object System.Windows.Forms.TextBox
$txtC.Location = New-Object System.Drawing.Point(110, 78)
$txtC.Size = New-Object System.Drawing.Size(246, 24)
$form.Controls.Add($txtC)

$btn = New-Object System.Windows.Forms.Button
$btn.Location = New-Object System.Drawing.Point(246, 120)
$btn.Size = New-Object System.Drawing.Size(110, 32)
$btn.Text = 'Xac nhan'
$btn.DialogResult = [System.Windows.Forms.DialogResult]::OK
$form.AcceptButton = $btn
$form.Controls.Add($btn)

[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
if ($form.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{
    $n = $txtN.Text.Trim()
    $c = $txtC.Text.Trim()
    if ($n -ne '') {{
        Write-Output "$n|$c"
    }}
}}
"#
        );
        let args = vec![
            "-NoProfile".into(),
            "-STA".into(),
            "-WindowStyle".into(),
            "Hidden".into(),
            "-Command".into(),
            script,
        ];
        let out = run_hidden_command("powershell.exe", &args).ok()?;
        let line = out.lines().map(str::trim).find(|l| l.contains('|'))?;
        let (name, class_name) = line.split_once('|')?;
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        return Some((name.to_string(), class_name.trim().to_string()));
    }
    #[cfg(not(windows))]
    {
        let _ = prompt;
        None
    }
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
}
