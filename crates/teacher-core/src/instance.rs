//! Single-instance registry for the teacher server.
//!
//! Evening of 26/12/2026: the teacher double-clicked a freshly extracted
//! build while the previous build was still running in the tray. Binding
//! failed, the new process silently opened the *old* instance's UI (old
//! guidance text, no firewall prompt), and the student machine still could
//! not connect. The running instance now records pid + exe path + version
//! in a temp file; a new double-click compares paths and, when they
//! differ, asks with one click whether to restart with the new build
//! instead of silently opening the old UI.

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstanceInfo {
    pub pid: u32,
    pub exe: String,
    pub http_port: u16,
    pub version: String,
    pub room_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstanceDecision {
    /// No live instance recorded: start normally.
    StartFresh,
    /// Same exe already running: just open its UI.
    OpenExisting(InstanceInfo),
    /// A different exe (older extracted copy) is running: ask the teacher.
    AskReplace(InstanceInfo),
}

pub fn registry_path() -> PathBuf {
    std::env::temp_dir().join("qlpm_ai_teacher_instance.txt")
}

pub fn serialize(info: &InstanceInfo) -> String {
    format!(
        "pid={}\nexe={}\nhttp_port={}\nversion={}\nroom_name={}\n",
        info.pid, info.exe, info.http_port, info.version, info.room_name
    )
}

pub fn parse(text: &str) -> Option<InstanceInfo> {
    let get = |key: &str| {
        text.lines().find_map(|l| {
            l.split_once('=')
                .filter(|(k, _)| k.trim() == key)
                .map(|(_, v)| v.trim().to_string())
        })
    };
    Some(InstanceInfo {
        pid: get("pid")?.parse().ok()?,
        exe: get("exe")?,
        http_port: get("http_port")?.parse().ok()?,
        version: get("version").unwrap_or_default(),
        room_name: get("room_name").unwrap_or_default(),
    })
}

pub fn read_registry() -> Option<InstanceInfo> {
    std::fs::read_to_string(registry_path())
        .ok()
        .and_then(|t| parse(&t))
}

pub fn write_registry(http_port: u16, room_name: &str) {
    if let Ok(exe) = std::env::current_exe() {
        let info = InstanceInfo {
            pid: std::process::id(),
            exe: exe.to_string_lossy().into_owned(),
            http_port,
            version: env!("CARGO_PKG_VERSION").to_string(),
            room_name: room_name.to_string(),
        };
        let _ = std::fs::write(registry_path(), serialize(&info));
    }
}

pub fn clear_registry() {
    if let Some(info) = read_registry() {
        if info.pid == std::process::id() {
            let _ = std::fs::remove_file(registry_path());
        }
    }
}

/// Pure decision logic (unit-tested): stale/dead pid or our own pid means
/// start fresh; same exe path means open existing UI; different exe path
/// means ask before replacing.
pub fn decide(
    existing: Option<InstanceInfo>,
    current_exe: &str,
    pid_alive: bool,
) -> InstanceDecision {
    let Some(info) = existing else {
        return InstanceDecision::StartFresh;
    };
    if !pid_alive || info.pid == std::process::id() {
        return InstanceDecision::StartFresh;
    }
    if crate::firewall::windows_paths_match(&info.exe, current_exe) {
        InstanceDecision::OpenExisting(info)
    } else {
        InstanceDecision::AskReplace(info)
    }
}

#[cfg(windows)]
pub fn pid_alive(pid: u32) -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut core::ffi::c_void;
        fn GetExitCodeProcess(h: *mut core::ffi::c_void, code: *mut u32) -> i32;
        fn CloseHandle(h: *mut core::ffi::c_void) -> i32;
    }
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const STILL_ACTIVE: u32 = 259;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code: u32 = 0;
        let ok = GetExitCodeProcess(h, &mut code) != 0;
        CloseHandle(h);
        ok && code == STILL_ACTIVE
    }
}

#[cfg(not(windows))]
pub fn pid_alive(_pid: u32) -> bool {
    false
}

/// Terminate the old instance and wait until it is gone so ports free up.
#[cfg(windows)]
pub fn terminate(pid: u32) -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut core::ffi::c_void;
        fn TerminateProcess(h: *mut core::ffi::c_void, code: u32) -> i32;
        fn WaitForSingleObject(h: *mut core::ffi::c_void, ms: u32) -> u32;
        fn CloseHandle(h: *mut core::ffi::c_void) -> i32;
    }
    const PROCESS_TERMINATE: u32 = 0x0001;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE | SYNCHRONIZE, 0, pid);
        if h.is_null() {
            return !pid_alive(pid);
        }
        let ok = TerminateProcess(h, 0) != 0;
        if ok {
            WaitForSingleObject(h, 10_000);
        }
        CloseHandle(h);
        ok && !pid_alive(pid)
    }
}

#[cfg(not(windows))]
pub fn terminate(_pid: u32) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(exe: &str) -> InstanceInfo {
        InstanceInfo {
            pid: 424242,
            exe: exe.into(),
            http_port: 8787,
            version: "1.1.1".into(),
            room_name: "PHONG1".into(),
        }
    }

    #[test]
    fn registry_round_trip() {
        let i = info(r"C:\Users\Thay\Desktop\QLPM-AI-moi\QLPM_AI_Server.exe");
        assert_eq!(parse(&serialize(&i)), Some(i));
        assert_eq!(parse("garbage"), None);
    }

    #[test]
    fn decide_same_different_and_stale() {
        let now = r"C:\Users\Thay\Desktop\QLPM-AI-moi\QLPM_AI_Server.exe";
        // Same exe (case/separator differences) -> open existing UI.
        assert!(matches!(
            decide(
                Some(info(
                    r"c:/users/thay/desktop/qlpm-ai-moi/qlpm_ai_server.exe"
                )),
                now,
                true
            ),
            InstanceDecision::OpenExisting(_)
        ));
        // Older extracted copy still in tray -> ask, never silently open old UI.
        assert!(matches!(
            decide(
                Some(info(
                    r"C:\Users\Thay\Downloads\QLPM-AI-cu\QLPM_AI_Server.exe"
                )),
                now,
                true
            ),
            InstanceDecision::AskReplace(_)
        ));
        // Dead pid / no registry -> start fresh.
        assert_eq!(
            decide(Some(info(now)), now, false),
            InstanceDecision::StartFresh
        );
        assert_eq!(decide(None, now, true), InstanceDecision::StartFresh);
    }
}
