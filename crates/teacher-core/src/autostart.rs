//! Teacher autostart + shortcuts (Windows, per-user, no admin).
//!
//! After the first successful setup/run on Windows the teacher server:
//! - registers itself under `HKCU\...\CurrentVersion\Run` so it starts
//!   (tray only, no browser popup) at every logon of the teacher account
//!   — HKCU needs no administrator rights, unlike the one-time firewall
//!   setup;
//! - creates Desktop + Start Menu shortcuts named
//!   `QLPM-AI Máy giáo viên` pointing at the current executable.
//!
//! The tray menu can toggle autostart off/on. Turning it off writes an
//! opt-out marker next to the executable so a later manual run does not
//! silently re-enable it; turning it on removes the marker. Shortcuts are
//! created once per executable folder (marker file), so a shortcut the
//! teacher deleted on purpose stays deleted, while a freshly extracted
//! copy in a new folder gets fresh shortcuts/autostart pointing at
//! itself.

use std::path::{Path, PathBuf};

pub const SHORTCUT_NAME: &str = "QLPM-AI Máy giáo viên";
pub const AUTOSTART_VALUE_NAME: &str = "QLPM_AI_Teacher";
pub const AUTOSTART_ARG: &str = "--autostart";
const OPT_OUT_MARKER: &str = "teacher_autostart.off";
#[cfg(windows)]
const SHORTCUTS_MARKER: &str = "teacher_shortcuts.done";

/// Command line stored in the HKCU Run value / used to recognise our own
/// autostart entry. Quoted so paths with spaces (Desktop folders with
/// Vietnamese names) survive logon.
pub fn autostart_command(exe: &Path) -> String {
    format!("\"{}\" {AUTOSTART_ARG}", exe.display())
}

/// Extract the executable path from a Run command line we may have
/// written earlier (quoted or bare). Pure, unit-tested.
pub fn exe_from_autostart_command(command: &str) -> Option<String> {
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"') {
        let (exe, _) = rest.split_once('"')?;
        if exe.is_empty() {
            return None;
        }
        return Some(exe.to_string());
    }
    let exe = command.split_whitespace().next()?;
    if exe.is_empty() {
        None
    } else {
        Some(exe.to_string())
    }
}

/// Does this Run command already start exactly this executable?
pub fn autostart_points_at(command: Option<&str>, exe: &Path) -> bool {
    match command.and_then(exe_from_autostart_command) {
        Some(found) => crate::firewall::windows_paths_match(&found, &exe.to_string_lossy()),
        None => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnsureAction {
    /// Register/refresh the Run value for the current exe.
    Register,
    /// Already registered for this exe: leave it.
    Keep,
    /// Teacher turned autostart off: respect it.
    RespectOptOut,
}

/// Pure decision for the first-run/refresh registration.
pub fn decide_ensure(current_command: Option<&str>, exe: &Path, opted_out: bool) -> EnsureAction {
    if opted_out {
        return EnsureAction::RespectOptOut;
    }
    if autostart_points_at(current_command, exe) {
        EnsureAction::Keep
    } else {
        // Missing entirely, or pointing at an older extracted copy:
        // (re)register for the copy the teacher just ran.
        EnsureAction::Register
    }
}

fn marker_path(exe: &Path, marker: &str) -> Option<PathBuf> {
    exe.parent().map(|dir| dir.join(marker))
}

pub fn autostart_opted_out(exe: &Path) -> bool {
    marker_path(exe, OPT_OUT_MARKER)
        .map(|p| p.exists())
        .unwrap_or(false)
}

#[cfg(not(windows))]
pub fn autostart_enabled(_exe: &Path) -> bool {
    false
}

#[cfg(not(windows))]
pub fn set_autostart(_exe: &Path, _enabled: bool) -> Result<(), String> {
    Err("Tự khởi động chỉ hỗ trợ trên Windows.".to_string())
}

/// First setup/run hook: register autostart (unless opted out) and
/// create the Desktop + Start Menu shortcuts once. Best-effort: failures
/// are reported to the caller for logging but must never block the
/// server from starting. No-op off Windows.
pub fn ensure_autostart_and_shortcuts(exe: &Path) -> Vec<String> {
    #[allow(unused_mut)] // mutated only on Windows
    let mut notes = Vec::new();
    #[cfg(windows)]
    {
        match win::ensure_autostart(exe) {
            Ok(Some(note)) => notes.push(note),
            Ok(None) => {}
            Err(e) => notes.push(format!("Chưa đăng ký được tự khởi động: {e}")),
        }
        match win::ensure_shortcuts(exe) {
            Ok(Some(note)) => notes.push(note),
            Ok(None) => {}
            Err(e) => notes.push(format!("Chưa tạo được lối tắt: {e}")),
        }
    }
    #[cfg(not(windows))]
    let _ = exe;
    notes
}

#[cfg(windows)]
pub use win::{autostart_enabled, set_autostart};

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as i32 as isize;
    const KEY_QUERY_VALUE: u32 = 0x0001;
    const KEY_SET_VALUE: u32 = 0x0002;
    const REG_SZ: u32 = 1;
    const ERROR_SUCCESS: i32 = 0;
    const ERROR_FILE_NOT_FOUND: i32 = 2;
    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

    #[link(name = "advapi32")]
    extern "system" {
        fn RegCreateKeyExW(
            key: isize,
            sub_key: *const u16,
            reserved: u32,
            class: *const u16,
            options: u32,
            sam: u32,
            security: *const c_void,
            result: *mut isize,
            disposition: *mut u32,
        ) -> i32;
        fn RegOpenKeyExW(
            key: isize,
            sub_key: *const u16,
            options: u32,
            sam: u32,
            result: *mut isize,
        ) -> i32;
        fn RegQueryValueExW(
            key: isize,
            value_name: *const u16,
            reserved: *mut u32,
            ty: *mut u32,
            data: *mut u8,
            data_len: *mut u32,
        ) -> i32;
        fn RegSetValueExW(
            key: isize,
            value_name: *const u16,
            reserved: u32,
            ty: u32,
            data: *const u8,
            data_len: u32,
        ) -> i32;
        fn RegDeleteValueW(key: isize, value_name: *const u16) -> i32;
        fn RegCloseKey(key: isize) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct RegKey(isize);
    impl Drop for RegKey {
        fn drop(&mut self) {
            unsafe { RegCloseKey(self.0) };
        }
    }

    fn open_run_key(sam: u32, create: bool) -> Result<RegKey, String> {
        let mut handle: isize = 0;
        let rc = unsafe {
            if create {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    wide(RUN_KEY).as_ptr(),
                    0,
                    null(),
                    0,
                    sam,
                    null(),
                    &mut handle,
                    null_mut(),
                )
            } else {
                RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    wide(RUN_KEY).as_ptr(),
                    0,
                    sam,
                    &mut handle,
                )
            }
        };
        if rc != ERROR_SUCCESS {
            return Err(format!(
                "Không mở được khóa đăng ký tự khởi động (mã lỗi {rc})."
            ));
        }
        Ok(RegKey(handle))
    }

    fn read_run_command() -> Option<String> {
        let key = open_run_key(KEY_QUERY_VALUE, false).ok()?;
        let mut ty: u32 = 0;
        let mut len: u32 = 0;
        let rc = unsafe {
            RegQueryValueExW(
                key.0,
                wide(AUTOSTART_VALUE_NAME).as_ptr(),
                null_mut(),
                &mut ty,
                null_mut(),
                &mut len,
            )
        };
        if rc != ERROR_SUCCESS || len == 0 {
            return None;
        }
        let mut buf = vec![0u8; len as usize];
        let rc = unsafe {
            RegQueryValueExW(
                key.0,
                wide(AUTOSTART_VALUE_NAME).as_ptr(),
                null_mut(),
                &mut ty,
                buf.as_mut_ptr(),
                &mut len,
            )
        };
        if rc != ERROR_SUCCESS {
            return None;
        }
        let units: Vec<u16> = buf[..len as usize]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|u| *u != 0)
            .collect();
        Some(String::from_utf16_lossy(&units))
    }

    fn write_run_command(command: &str) -> Result<(), String> {
        let key = open_run_key(KEY_SET_VALUE, true)?;
        let data = wide(command);
        let rc = unsafe {
            RegSetValueExW(
                key.0,
                wide(AUTOSTART_VALUE_NAME).as_ptr(),
                0,
                REG_SZ,
                data.as_ptr() as *const u8,
                (data.len() * 2) as u32,
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(format!(
                "Không ghi được đăng ký tự khởi động (mã lỗi {rc})."
            ));
        }
        Ok(())
    }

    fn delete_run_command() -> Result<(), String> {
        let key = match open_run_key(KEY_SET_VALUE, false) {
            Ok(k) => k,
            Err(_) => return Ok(()), // no Run key: nothing to delete
        };
        let rc = unsafe { RegDeleteValueW(key.0, wide(AUTOSTART_VALUE_NAME).as_ptr()) };
        if rc != ERROR_SUCCESS && rc != ERROR_FILE_NOT_FOUND {
            return Err(format!(
                "Không xóa được đăng ký tự khởi động (mã lỗi {rc})."
            ));
        }
        Ok(())
    }

    pub fn autostart_enabled(exe: &Path) -> bool {
        !autostart_opted_out(exe) && autostart_points_at(read_run_command().as_deref(), exe)
    }

    /// Tray toggle. On: register for this exe + clear the opt-out
    /// marker. Off: remove the Run value + write the marker so manual
    /// runs do not re-enable it behind the teacher's back.
    pub fn set_autostart(exe: &Path, enabled: bool) -> Result<(), String> {
        if enabled {
            write_run_command(&autostart_command(exe))?;
            if let Some(marker) = marker_path(exe, OPT_OUT_MARKER) {
                let _ = std::fs::remove_file(marker);
            }
        } else {
            delete_run_command()?;
            if let Some(marker) = marker_path(exe, OPT_OUT_MARKER) {
                std::fs::write(
                    &marker,
                    "Giao vien da tat tu khoi dong QLPM-AI trong menu khay he thong.\nBat lai trong menu khay he thong hoac xoa tep nay.\n",
                )
                .map_err(|e| format!("Không ghi được dấu tắt tự khởi động: {e}"))?;
            }
        }
        Ok(())
    }

    pub fn ensure_autostart(exe: &Path) -> Result<Option<String>, String> {
        match decide_ensure(read_run_command().as_deref(), exe, autostart_opted_out(exe)) {
            EnsureAction::Register => {
                write_run_command(&autostart_command(exe))?;
                Ok(Some(
                    "Đã đăng ký tự khởi động khi đăng nhập Windows (tài khoản giáo viên, không cần quyền quản trị)."
                        .to_string(),
                ))
            }
            EnsureAction::Keep | EnsureAction::RespectOptOut => Ok(None),
        }
    }

    // --- Shortcuts via IShellLinkW / IPersistFile (no PowerShell) ---

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }
    const CLSID_SHELL_LINK: Guid = Guid {
        data1: 0x0002_1401,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_ISHELL_LINK_W: Guid = Guid {
        data1: 0x0002_14F9,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    const IID_IPERSIST_FILE: Guid = Guid {
        data1: 0x0000_010B,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };
    // FOLDERID_Desktop / FOLDERID_Programs (per-user Start Menu\Programs).
    const FOLDERID_DESKTOP: Guid = Guid {
        data1: 0xB4BF_CC3A,
        data2: 0xDB2C,
        data3: 0x424C,
        data4: [0xB0, 0x29, 0x7F, 0xE9, 0x9A, 0x87, 0xC6, 0x41],
    };
    const FOLDERID_PROGRAMS: Guid = Guid {
        data1: 0xA77F_5D77,
        data2: 0x2E2B,
        data3: 0x44C3,
        data4: [0xA6, 0xA2, 0xAB, 0xA6, 0x01, 0x05, 0x4A, 0x51],
    };

    type Hresult = i32;
    // Vtable layouts (IUnknown: QueryInterface/AddRef/Release first).
    #[repr(C)]
    struct IShellLinkWVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> Hresult,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        get_path: usize,
        get_id_list: usize,
        set_id_list: usize,
        get_description: usize,
        set_description: unsafe extern "system" fn(*mut c_void, *const u16) -> Hresult,
        get_working_directory: usize,
        set_working_directory: unsafe extern "system" fn(*mut c_void, *const u16) -> Hresult,
        get_arguments: usize,
        set_arguments: unsafe extern "system" fn(*mut c_void, *const u16) -> Hresult,
        get_hotkey: usize,
        set_hotkey: usize,
        get_show_cmd: usize,
        set_show_cmd: usize,
        get_icon_location: usize,
        set_icon_location: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> Hresult,
        set_relative_path: usize,
        resolve: usize,
        set_path: unsafe extern "system" fn(*mut c_void, *const u16) -> Hresult,
    }
    #[repr(C)]
    struct IPersistFileVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> Hresult,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        get_class_id: usize,
        is_dirty: usize,
        load: usize,
        save: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> Hresult,
        save_completed: usize,
        get_cur_file: usize,
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *const c_void, coinit: u32) -> Hresult;
        fn CoUninitialize();
        fn CoCreateInstance(
            clsid: *const Guid,
            outer: *mut c_void,
            cls_context: u32,
            iid: *const Guid,
            out: *mut *mut c_void,
        ) -> Hresult;
        fn CoTaskMemFree(mem: *mut c_void);
    }
    #[link(name = "shell32")]
    extern "system" {
        fn SHGetKnownFolderPath(
            folder_id: *const Guid,
            flags: u32,
            token: *mut c_void,
            out_path: *mut *mut u16,
        ) -> Hresult;
    }

    fn known_folder(folder: &Guid) -> Option<PathBuf> {
        unsafe {
            let mut raw: *mut u16 = null_mut();
            if SHGetKnownFolderPath(folder, 0, null_mut(), &mut raw) < 0 || raw.is_null() {
                return None;
            }
            let mut len = 0usize;
            while *raw.add(len) != 0 {
                len += 1;
            }
            let path = String::from_utf16_lossy(std::slice::from_raw_parts(raw, len));
            CoTaskMemFree(raw as *mut c_void);
            Some(PathBuf::from(path))
        }
    }

    fn create_shortcut(link_path: &Path, exe: &Path) -> Result<(), String> {
        unsafe {
            // Apartment-threaded; S_FALSE (already initialised) is fine.
            let hr = CoInitializeEx(null(), 0x2);
            let need_uninit = hr >= 0;
            let result = (|| -> Result<(), String> {
                let mut link: *mut c_void = null_mut();
                let hr = CoCreateInstance(
                    &CLSID_SHELL_LINK,
                    null_mut(),
                    0x1, // CLSCTX_INPROC_SERVER
                    &IID_ISHELL_LINK_W,
                    &mut link,
                );
                if hr < 0 || link.is_null() {
                    return Err(format!(
                        "Không tạo được đối tượng lối tắt (HRESULT {hr:#x})."
                    ));
                }
                let vtbl = &**(link as *mut *const IShellLinkWVtbl);
                let exe_w = wide(&exe.to_string_lossy());
                let check = |hr: Hresult, what: &str| -> Result<(), String> {
                    if hr < 0 {
                        Err(format!("{what} thất bại (HRESULT {hr:#x})."))
                    } else {
                        Ok(())
                    }
                };
                let outcome = (|| -> Result<(), String> {
                    check((vtbl.set_path)(link, exe_w.as_ptr()), "Đặt đích lối tắt")?;
                    if let Some(dir) = exe.parent() {
                        check(
                            (vtbl.set_working_directory)(
                                link,
                                wide(&dir.to_string_lossy()).as_ptr(),
                            ),
                            "Đặt thư mục làm việc lối tắt",
                        )?;
                    }
                    check(
                        (vtbl.set_description)(
                            link,
                            wide("QLPM-AI — Máy giáo viên: mở giao diện giám sát phòng máy")
                                .as_ptr(),
                        ),
                        "Đặt mô tả lối tắt",
                    )?;
                    // No arguments: double-click behaviour (open UI /
                    // existing instance), unlike the --autostart logon run.
                    check(
                        (vtbl.set_arguments)(link, wide("").as_ptr()),
                        "Đặt tham số lối tắt",
                    )?;
                    check(
                        (vtbl.set_icon_location)(link, exe_w.as_ptr(), 0),
                        "Đặt biểu tượng lối tắt",
                    )?;
                    let mut persist: *mut c_void = null_mut();
                    check(
                        (vtbl.query_interface)(link, &IID_IPERSIST_FILE, &mut persist),
                        "Mở giao diện lưu lối tắt",
                    )?;
                    if persist.is_null() {
                        return Err("Không mở được giao diện lưu lối tắt.".to_string());
                    }
                    let pvtbl = &**(persist as *mut *const IPersistFileVtbl);
                    let save_hr =
                        (pvtbl.save)(persist, wide(&link_path.to_string_lossy()).as_ptr(), 1);
                    (pvtbl.release)(persist);
                    check(save_hr, "Lưu tệp lối tắt")
                })();
                (vtbl.release)(link);
                outcome
            })();
            if need_uninit {
                CoUninitialize();
            }
            result
        }
    }

    pub fn ensure_shortcuts(exe: &Path) -> Result<Option<String>, String> {
        if marker_path(exe, SHORTCUTS_MARKER)
            .map(|p| p.exists())
            .unwrap_or(false)
        {
            return Ok(None);
        }
        let mut created = Vec::new();
        let mut errors = Vec::new();
        for (label, folder) in [
            ("Desktop", known_folder(&FOLDERID_DESKTOP)),
            ("Start Menu", known_folder(&FOLDERID_PROGRAMS)),
        ] {
            match folder {
                Some(dir) => {
                    let link = dir.join(format!("{SHORTCUT_NAME}.lnk"));
                    match create_shortcut(&link, exe) {
                        Ok(()) => created.push(label),
                        Err(e) => errors.push(format!("{label}: {e}")),
                    }
                }
                None => errors.push(format!("{label}: không xác định được thư mục")),
            }
        }
        if errors.is_empty() {
            // Only mark done when both exist, so a transient failure is
            // retried on the next run instead of being forgotten.
            if let Some(marker) = marker_path(exe, SHORTCUTS_MARKER) {
                let _ = std::fs::write(
                    marker,
                    "Da tao loi tat QLPM-AI May giao vien tren Desktop va Start Menu.\nXoa tep nay roi chay lai QLPM_AI_Server.exe neu muon tao lai loi tat.\n",
                );
            }
            Ok(Some(format!(
                "Đã tạo lối tắt '{SHORTCUT_NAME}' trên {} và {}.",
                created.first().copied().unwrap_or("Desktop"),
                created.get(1).copied().unwrap_or("Start Menu")
            )))
        } else {
            Err(errors.join("; "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autostart_command_quotes_and_roundtrips() {
        let exe = Path::new(r"C:\Users\Thầy Châu\Desktop\QLPM-AI\QLPM_AI_Server.exe");
        let command = autostart_command(exe);
        assert_eq!(
            command,
            "\"C:\\Users\\Thầy Châu\\Desktop\\QLPM-AI\\QLPM_AI_Server.exe\" --autostart"
        );
        assert_eq!(
            exe_from_autostart_command(&command).unwrap(),
            r"C:\Users\Thầy Châu\Desktop\QLPM-AI\QLPM_AI_Server.exe"
        );
        assert!(autostart_points_at(Some(&command), exe));
        // Case / separator differences still count as the same exe.
        assert!(autostart_points_at(
            Some("\"c:/users/thầy châu/desktop/qlpm-ai/qlpm_ai_server.exe\" --autostart"),
            exe
        ));
        assert!(!autostart_points_at(None, exe));
        assert!(!autostart_points_at(Some(""), exe));
    }

    #[test]
    fn ensure_decision_registers_keeps_and_respects_opt_out() {
        let exe = Path::new(r"C:\QLPM-AI\QLPM_AI_Server.exe");
        // First run: nothing registered yet.
        assert_eq!(decide_ensure(None, exe, false), EnsureAction::Register);
        // Already ours: keep.
        assert_eq!(
            decide_ensure(Some(&autostart_command(exe)), exe, false),
            EnsureAction::Keep
        );
        // Points at an older extracted copy: refresh to this exe.
        assert_eq!(
            decide_ensure(
                Some(r#""C:\Downloads\QLPM-AI-cu\QLPM_AI_Server.exe" --autostart"#),
                exe,
                false
            ),
            EnsureAction::Register
        );
        // Teacher toggled it off in the tray: never re-enable silently.
        assert_eq!(decide_ensure(None, exe, true), EnsureAction::RespectOptOut);
        assert_eq!(
            decide_ensure(Some(&autostart_command(exe)), exe, true),
            EnsureAction::RespectOptOut
        );
    }
}
