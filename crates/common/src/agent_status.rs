//! Agent runtime status shared by MayTram and the student installer.
//! The installer must not claim success merely because a MayTram process
//! exists: the worker records each state transition (including the exact
//! moment the teacher accepted its authenticated session) in
//! `logs/agent_status.conf`, and the installer waits for a fresh
//! `connected` record from the active console session.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const AGENT_STATUS_FILE_NAME: &str = "agent_status.conf";
pub const TRAY_READY_FILE_NAME: &str = "tray_ready.conf";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentStatus {
    pub state: String,
    pub timestamp: u64,
    pub pid: u32,
    pub session_id: Option<u32>,
    pub machine_id: String,
    pub teacher_addr: String,
    pub detail: String,
}

impl AgentStatus {
    pub fn new(state: &str, machine_id: &str, teacher_addr: &str, detail: &str) -> Self {
        Self {
            state: sanitize_value(state),
            timestamp: now_secs(),
            pid: std::process::id(),
            session_id: current_session_id(),
            machine_id: sanitize_value(machine_id),
            teacher_addr: sanitize_value(teacher_addr),
            detail: sanitize_value(detail),
        }
    }

    pub fn is_connected_fresh(&self, since: u64, expected_session: Option<u32>) -> bool {
        self.state == "connected"
            && self.timestamp >= since
            && expected_session
                .map(|session| self.session_id == Some(session))
                .unwrap_or(true)
    }

    pub fn encode(&self) -> String {
        format!(
            "state={}\ntimestamp={}\npid={}\nsession_id={}\nmachine_id={}\nteacher_addr={}\ndetail={}\n",
            self.state,
            self.timestamp,
            self.pid,
            self.session_id.map(|v| v.to_string()).unwrap_or_default(),
            self.machine_id,
            self.teacher_addr,
            self.detail
        )
    }

    pub fn decode(raw: &str) -> Option<Self> {
        let mut state = String::new();
        let mut timestamp = 0;
        let mut pid = 0;
        let mut session_id = None;
        let mut machine_id = String::new();
        let mut teacher_addr = String::new();
        let mut detail = String::new();
        for line in raw.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key.trim() {
                "state" => state = value.trim().to_string(),
                "timestamp" => timestamp = value.trim().parse().unwrap_or(0),
                "pid" => pid = value.trim().parse().unwrap_or(0),
                "session_id" => session_id = value.trim().parse().ok(),
                "machine_id" => machine_id = value.trim().to_string(),
                "teacher_addr" => teacher_addr = value.trim().to_string(),
                "detail" => detail = value.trim().to_string(),
                _ => {}
            }
        }
        if state.is_empty() || timestamp == 0 {
            None
        } else {
            Some(Self {
                state,
                timestamp,
                pid,
                session_id,
                machine_id,
                teacher_addr,
                detail,
            })
        }
    }
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn status_path_for_config(config_path: &Path) -> PathBuf {
    config_path
        .parent()
        .map(|dir| dir.join("logs").join(AGENT_STATUS_FILE_NAME))
        .unwrap_or_else(|| PathBuf::from("logs").join(AGENT_STATUS_FILE_NAME))
}

pub fn status_path_for_install_dir(install_dir: &Path) -> PathBuf {
    install_dir.join("logs").join(AGENT_STATUS_FILE_NAME)
}

pub fn write_agent_status(config_path: &Path, status: &AgentStatus) {
    let path = status_path_for_config(config_path);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // Write-then-rename so the installer never reads a half-written file.
    let tmp = path.with_extension(format!("conf.tmp{}", std::process::id()));
    if std::fs::write(&tmp, status.encode()).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

pub fn read_agent_status(install_dir: &Path) -> Option<AgentStatus> {
    let raw = std::fs::read_to_string(status_path_for_install_dir(install_dir)).ok()?;
    AgentStatus::decode(&raw)
}

fn sanitize_value(value: &str) -> String {
    value
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .take(300)
        .collect()
}

#[cfg(windows)]
pub fn current_session_id() -> Option<u32> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcessId() -> u32;
        fn ProcessIdToSessionId(process_id: u32, session_id: *mut u32) -> i32;
    }
    unsafe {
        let mut session_id = 0;
        if ProcessIdToSessionId(GetCurrentProcessId(), &mut session_id) != 0 {
            Some(session_id)
        } else {
            None
        }
    }
}

#[cfg(not(windows))]
pub fn current_session_id() -> Option<u32> {
    None
}

#[cfg(windows)]
pub fn active_console_session_id() -> Option<u32> {
    #[link(name = "kernel32")]
    extern "system" {
        fn WTSGetActiveConsoleSessionId() -> u32;
    }
    let id = unsafe { WTSGetActiveConsoleSessionId() };
    if id == 0xFFFF_FFFF {
        None
    } else {
        Some(id)
    }
}

#[cfg(not(windows))]
pub fn active_console_session_id() -> Option<u32> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_roundtrip_and_fresh_connected_check() {
        let status = AgentStatus {
            state: "connected".into(),
            timestamp: 1_700_000_000,
            pid: 42,
            session_id: Some(1),
            machine_id: "MAY01".into(),
            teacher_addr: "192.168.1.23:45450".into(),
            detail: "Đã xác thực".into(),
        };
        let decoded = AgentStatus::decode(&status.encode()).unwrap();
        assert_eq!(decoded, status);
        assert!(decoded.is_connected_fresh(1_700_000_000, Some(1)));
        assert!(!decoded.is_connected_fresh(1_700_000_001, Some(1)));
        assert!(!decoded.is_connected_fresh(1_700_000_000, Some(0)));
    }

    #[test]
    fn stale_or_non_connected_status_is_not_success() {
        let mut status = AgentStatus::new("discovering", "MAY01", "", "Đang dò");
        status.timestamp = 100;
        assert!(!status.is_connected_fresh(99, None));
        status.state = "connected".into();
        assert!(!status.is_connected_fresh(101, None));
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayReady {
    pub timestamp: u64,
    pub pid: u32,
    pub session_id: Option<u32>,
}

impl TrayReady {
    pub fn is_fresh(&self, since: u64, expected_session: Option<u32>) -> bool {
        self.timestamp >= since
            && expected_session
                .map(|session| self.session_id == Some(session))
                .unwrap_or(true)
    }
}

pub fn write_tray_ready(install_dir: &Path) {
    let path = install_dir.join("logs").join(TRAY_READY_FILE_NAME);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let body = format!(
        "timestamp={}\npid={}\nsession_id={}\n",
        now_secs(),
        std::process::id(),
        current_session_id()
            .map(|v| v.to_string())
            .unwrap_or_default()
    );
    let tmp = path.with_extension(format!("conf.tmp{}", std::process::id()));
    if std::fs::write(&tmp, body).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

pub fn read_tray_ready(install_dir: &Path) -> Option<TrayReady> {
    let raw = std::fs::read_to_string(install_dir.join("logs").join(TRAY_READY_FILE_NAME)).ok()?;
    let mut timestamp = 0;
    let mut pid = 0;
    let mut session_id = None;
    for line in raw.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "timestamp" => timestamp = value.trim().parse().unwrap_or(0),
            "pid" => pid = value.trim().parse().unwrap_or(0),
            "session_id" => session_id = value.trim().parse().ok(),
            _ => {}
        }
    }
    if timestamp == 0 {
        None
    } else {
        Some(TrayReady {
            timestamp,
            pid,
            session_id,
        })
    }
}
