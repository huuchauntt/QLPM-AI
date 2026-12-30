//! Student Agent LAN auto-discovery (UDP, signed beacon v2) & multi-threaded
//! TCP session client (QLPM-AI).
//!
//! C1/C12 session security & liveness:
//! - Discovery only trusts beacons that pass `TeacherBeacon::decode_and_verify`
//!   with the room secret; beacon nonces already used in this process are
//!   rejected (anti-replay). A fixed `server_ip` gets no shortcut: the TCP
//!   handshake below authenticates the teacher either way.
//! - Handshake: teacher sends `Challenge{server_nonce}`, agent replies
//!   `Hello{..., agent_nonce, proof}`, teacher answers `Welcome{..., proof}`.
//!   The agent verifies `teacher_proof` (constant-time) before trusting the
//!   server; a bad proof disconnects immediately.
//! - After Welcome every frame is sealed/opened with `SecureSession`
//!   (ChaCha20-Poly1305, strict counter — replays/reordering are rejected).
//! - Timeouts everywhere, one shared tiering with teacher + installer
//!   (`qlpm_common::timeouts`): connect 5 s, whole handshake 30 s total
//!   (same budget the teacher waits for Hello), session read deadline
//!   30 s without a frame = dead session, write 10 s. `std` has no TCP
//!   keepalive option; the 30 s read deadline is the liveness check.
//! - Writes go through a dedicated writer thread fed by a bounded queue.
//!   Sealing + enqueueing happen under one brief mutex (so seal-counter order
//!   always matches wire order) but no mutex is ever held during socket IO,
//!   so a hung write cannot block heartbeat/commands (C12).

use crate::actions;
use crate::capture::{capture_screen_jpeg, capture_state_jpeg};
use crate::classroom_ui;
use crate::coccoc_lock::{
    apply_lock_plan, build_browser_lock_plan, build_browser_lock_rollback_plan,
    derive_lan_subnet_from_ip, rollback_firewall_lock, BrowserLockScope,
};
use crate::remote_input;
use crate::safeguard::{
    safeguard_execution_decision, ForgivenRules, GuardAction, SafeGuardEngine,
    SafeGuardRuleToggles, ViolationCooldowns,
};
use crate::screen_lock::{shared_controller, ScreenLockController};
use crate::usb_lock;
use crate::win_os::{self, StudentPaths};
use qlpm_common::crypto::{ct_eq, hex_encode, random_bytes};

mod dispatch;
pub(crate) mod files;
mod handshake;
mod rules;
mod telemetry;
#[cfg(test)]
mod tests;
mod writer;

pub use self::handshake::run_agent_session_with_options;
pub use self::rules::{AppliedBrowserLock, ClassroomRules, QueuedViolation, SharedRulesState};
pub use self::telemetry::{start_always_on_safeguard, SharedProcessSampler};

use self::dispatch::*;
use self::files::*;
use self::handshake::*;
use self::rules::*;
use self::telemetry::*;
use self::writer::*;

#[cfg(test)]
use qlpm_common::discovery::TeacherBeacon;
use qlpm_common::protocol::{
    is_safe_path_component, read_frame, write_frame, ClearDesktopOptions, PowerAction,
    ViolationCategory, MAX_FRAME_BYTES,
};
use qlpm_common::wire::{
    agent_proof, teacher_proof, AgentPacket, SecureSession, TeacherPacket,
    AGENT_CAPABILITIES_CURRENT, AGENT_CAP_BROADCAST_H264, PUSH_OPEN_FILE, PUSH_OPEN_FOLDER,
    PUSH_OPEN_NONE,
};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
#[cfg(test)]
use std::net::UdpSocket;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const DEFAULT_THUMB_WIDTH: u16 = 480;
pub const DEFAULT_THUMB_HEIGHT: u16 = 270;
pub const DEFAULT_THUMB_QUALITY: u8 = 70;
pub const DEFAULT_THUMB_INTERVAL_MS: u32 = 2500;

/// Hạn chờ lấy từ nguồn chung `qlpm_common::timeouts` để máy trạm,
/// bộ cài và máy giáo viên không lệch nhau (trước v1.7.4 máy trạm
/// chờ bắt tay 10 giây trong khi máy giáo viên chờ 30 giây).
pub const CONNECT_TIMEOUT: Duration = qlpm_common::timeouts::TCP_CONNECT_TIMEOUT;
pub const HANDSHAKE_TIMEOUT: Duration = qlpm_common::timeouts::HANDSHAKE_TIMEOUT;
/// No frame from the teacher for this long => session is dead (C12).
pub const SESSION_READ_DEADLINE: Duration = qlpm_common::timeouts::SESSION_IDLE_TIMEOUT;
pub const WRITE_TIMEOUT: Duration = qlpm_common::timeouts::SOCKET_WRITE_TIMEOUT;
const WRITER_QUEUE_CAPACITY: usize = 64;
/// Tệp thu bài lớn hơn ngưỡng này không gửi qua một khung TCP (giới hạn
/// khung 16 MB, còn mã hóa + overhead): báo lỗi rõ trong ack thay vì
/// làm writer chết và đứt phiên.
pub const MAX_COLLECT_FILE_BYTES: u64 = 14 * 1024 * 1024;
/// Thời gian chờ tối đa khi hàng đợi ghi đầy lúc gửi tệp thu bài
/// (backpressure): >64 tệp không còn làm rớt kết nối.
const COLLECT_SEND_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_LOG_LINES: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSessionResult {
    pub commands_handled: usize,
    pub log_lines: Vec<String>,
}

/// Khả năng quảng bá trong Hello: cờ H.264 chỉ bật khi dò thấy bộ
/// giải mã Media Foundation thật trên máy này; máy thiếu (Windows bản
/// N, ngoài Windows) nhận JPEG dự phòng trong phiên chiếu H.264.
pub(crate) fn advertised_capabilities() -> u32 {
    if qlpm_common::h264::h264_decoder_available() {
        AGENT_CAPABILITIES_CURRENT
    } else {
        AGENT_CAPABILITIES_CURRENT & !AGENT_CAP_BROADCAST_H264
    }
}

#[derive(Clone)]

pub struct AgentSessionOptions {
    /// Execute real OS side effects (`taskkill`, `shutdown`, `LaunchApp`, `ScreenLock` UI, SafeGuard kills).
    /// Must remain `false` during automated unit tests.
    pub execute_os_actions: bool,
    /// Enable background streaming + SafeGuard scanner thread.
    /// Automatically disabled when `max_commands.is_some()` for deterministic test packet ordering.
    pub enable_background_loop: bool,
    pub password_hash: String,
    pub device_token: String,
    /// Khóa công khai Ed25519 đã ghim lúc cài đặt (rỗng = chưa ghim).
    /// Agent kiểm tra chữ ký gói cập nhật bằng khóa này, không dùng
    /// khóa phòng; chưa ghim thì từ chối cập nhật kèm hướng dẫn cài
    /// thủ công lần cuối.
    pub update_public_key: String,
    pub workdir_override: Option<PathBuf>,
    pub initial_tamper_count: u32,
    /// Legacy install-time flag, kept for config compatibility only. The
    /// teacher's standing rule is "default locks are always on, no asking":
    /// SafeGuard + Cốc Cốc lock apply by default at agent startup/connect
    /// and only a teacher `SetRules` packet may turn a rule off, so this
    /// flag no longer disables enforcement (a `false` value is logged).
    pub always_on_safeguard: bool,
    pub auto_lock_on_violation: bool,
    /// Process-wide desired/applied rules state shared across reconnects
    /// (and with the pre-connection Always-On scanner). `None` creates a
    /// fresh state with the default locks on.
    pub shared_rules: Option<Arc<SharedRulesState>>,
    /// Shared process-wide screen-lock controller (C6). `None` uses the lazy
    /// global shared controller; tests inject a fresh one for isolation.
    pub screen_lock: Option<Arc<ScreenLockController>>,
    /// Called once after Welcome is verified: proof this real agent, not
    /// just an installer diagnostic identity, is accepted by the teacher.
    pub on_authenticated: Option<Arc<dyn Fn(&str) + Send + Sync>>,
}

impl Default for AgentSessionOptions {
    fn default() -> Self {
        Self {
            execute_os_actions: false,
            enable_background_loop: false,
            password_hash: String::new(),
            device_token: String::new(),
            update_public_key: String::new(),
            workdir_override: None,
            initial_tamper_count: 0,
            always_on_safeguard: true,
            auto_lock_on_violation: true,
            shared_rules: None,
            screen_lock: None,
            on_authenticated: None,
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

/// Discover the teacher actively (probe + signed beacon reply) and
/// passively (periodic beacon). Delegates to qlpm-common so the installer
/// diagnostic uses the exact same path. Errors distinguish "no teacher
/// heard" from "teacher heard but room code wrong".
pub fn discover_teacher_lan(
    room_code: &str,
    udp_port: u16,
    timeout: Duration,
    seen_nonces: &mut HashSet<String>,
) -> Result<(String, u16, String), String> {
    qlpm_common::discovery::discover_teacher(room_code, udp_port, timeout, seen_nonces)
        .map_err(|e| e.to_string())
}

/// Safely resolve a relative subdirectory inside `base`, blocking path
/// traversal (`..` / root / drive prefix). Nested subdirectories are
/// allowed (`BaiTap/<gốc>/<con>` for folder sends); every component must
/// be a safe Windows name and `\` is rejected outright so the same
/// string cannot mean different paths on different OSes. Symlink/junction
/// escapes are caught separately by `actions::ensure_dir_under`.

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
        screen_lock: Some(Arc::new(ScreenLockController::new(
            "dry-run-hash".to_string(),
            false,
        ))),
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
