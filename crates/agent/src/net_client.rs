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
//! - Timeouts everywhere: connect 5 s, handshake read 10 s, session read
//!   deadline 30 s without a frame = dead session, write 10 s. `std` has no
//!   TCP keepalive option; the 30 s read deadline is the liveness check.
//! - Writes go through a dedicated writer thread fed by a bounded queue.
//!   Sealing + enqueueing happen under one brief mutex (so seal-counter order
//!   always matches wire order) but no mutex is ever held during socket IO,
//!   so a hung write cannot block heartbeat/commands (C12).

use crate::actions;
use crate::capture::{capture_screen_jpeg, capture_state_jpeg};
use crate::coccoc_lock::{
    apply_lock_plan, build_coccoc_lock_plan, derive_lan_subnet_from_ip, rollback_firewall_lock,
};
use crate::safeguard::{ForgivenRules, GuardAction, SafeGuardEngine, ViolationCooldowns};
use crate::screen_lock::{shared_controller, ScreenLockController};
use crate::win_os::{self, StudentPaths};
use qlpm_common::crypto::{ct_eq, hex_encode, random_bytes};
use qlpm_common::discovery::TeacherBeacon;
use qlpm_common::protocol::{read_frame, write_frame, ClearDesktopOptions, PowerAction, ViolationCategory};
use qlpm_common::wire::{agent_proof, teacher_proof, AgentPacket, SecureSession, TeacherPacket};
use std::collections::HashSet;
use std::fs;
use std::io::{ErrorKind, Write};
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const DEFAULT_THUMB_WIDTH: u16 = 320;
pub const DEFAULT_THUMB_HEIGHT: u16 = 180;
pub const DEFAULT_THUMB_QUALITY: u8 = 60;
pub const DEFAULT_THUMB_INTERVAL_MS: u32 = 2500;

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// No frame from the teacher for this long => session is dead (C12).
pub const SESSION_READ_DEADLINE: Duration = Duration::from_secs(30);
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const WRITER_QUEUE_CAPACITY: usize = 64;
const MAX_LOG_LINES: usize = 500;
const MAX_SEEN_BEACON_NONCES: usize = 8192;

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
    /// Shared process-wide screen-lock controller (C6). `None` uses the lazy
    /// global shared controller; tests inject a fresh one for isolation.
    pub screen_lock: Option<Arc<ScreenLockController>>,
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
            screen_lock: None,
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

/// Listen on UDP `udp_port` for a signed Teacher beacon (v2). Only beacons
/// passing `decode_and_verify` with the room `secret` are trusted, and a
/// beacon nonce already used in this process is rejected (anti-replay, C1).
/// Returns `(teacher_ip, teacher_tcp_port, teacher_label)`.
pub fn discover_teacher_lan(
    secret: &str,
    udp_port: u16,
    timeout: Duration,
    seen_nonces: &mut HashSet<String>,
) -> Result<(String, u16, String), String> {
    let socket = UdpSocket::bind(("0.0.0.0", udp_port))
        .map_err(|e| format!("Không thể mở cổng UDP {udp_port} để tìm máy chủ giáo viên: {e}"))?;

    let deadline = Instant::now() + timeout;
    let mut buf = [0u8; 2048];

    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(format!(
                "Hết thời gian chờ ({} ms) tìm máy chủ giáo viên trên UDP {udp_port}.",
                timeout.as_millis()
            ));
        }
        let remaining = deadline.saturating_duration_since(now);
        socket
            .set_read_timeout(Some(remaining))
            .map_err(|e| format!("Không đặt được read_timeout cho socket UDP: {e}"))?;

        match socket.recv_from(&mut buf) {
            Ok((n, src)) => {
                let Ok(text) = std::str::from_utf8(&buf[..n]) else {
                    continue;
                };
                // Unsigned, wrong-secret, stale or replayed beacons are ignored:
                // a random LAN machine can no longer impersonate the teacher.
                let Some(beacon) = TeacherBeacon::decode_and_verify(text, secret) else {
                    continue;
                };
                if seen_nonces.contains(&beacon.nonce_hex) {
                    continue;
                }
                if seen_nonces.len() >= MAX_SEEN_BEACON_NONCES {
                    // Timestamp freshness (180 s in decode_and_verify) still
                    // bounds replay after this reset.
                    seen_nonces.clear();
                }
                seen_nonces.insert(beacon.nonce_hex.clone());
                return Ok((src.ip().to_string(), beacon.tcp_port, beacon.teacher_label));
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {
                return Err(format!(
                    "Hết thời gian chờ ({} ms) tìm máy chủ giáo viên trên UDP {udp_port}.",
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

/// Sealed-frame writer: seal + enqueue under one brief mutex (counter order ==
/// wire order), socket IO on a dedicated thread with a write timeout. No lock
/// is held during IO, so a hung write cannot stall the session (C12).
struct SessionWriter {
    inner: Mutex<(SecureSession, mpsc::SyncSender<Vec<u8>>)>,
}

impl SessionWriter {
    fn write_packet(&self, packet: &AgentPacket) -> Result<(), String> {
        let plaintext = packet.encode();
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Khóa luồng ghi TCP bị lỗi (poisoned)".to_string())?;
        let sealed = guard.0.seal(&plaintext);
        guard
            .1
            .try_send(sealed)
            .map_err(|_| "Hàng đợi ghi TCP đầy hoặc đã đóng (mất phiên)".to_string())
    }
}

/// Spawn the writer thread owning the write half of the socket. On write
/// error it shuts the socket down so the reader wakes up immediately.
fn spawn_writer(
    mut write_stream: TcpStream,
    session: SecureSession,
) -> (Arc<SessionWriter>, thread::JoinHandle<()>) {
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(WRITER_QUEUE_CAPACITY);
    let handle = thread::Builder::new()
        .name("qlpm-agent-writer".to_string())
        .spawn(move || {
            while let Ok(sealed) = rx.recv() {
                if write_frame(&mut write_stream, &sealed).is_err()
                    || write_stream.flush().is_err()
                {
                    let _ = write_stream.shutdown(std::net::Shutdown::Both);
                    break;
                }
            }
        })
        .expect("spawn writer thread");
    (
        Arc::new(SessionWriter {
            inner: Mutex::new((session, tx)),
        }),
        handle,
    )
}

fn write_packet(writer: &Arc<SessionWriter>, packet: &AgentPacket) -> Result<(), String> {
    writer.write_packet(packet)
}

fn send_heartbeat(
    writer: &Arc<SessionWriter>,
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
    writer: &Arc<SessionWriter>,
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

fn push_log(log_lines: &mut Vec<String>, line: String) {
    if log_lines.len() >= MAX_LOG_LINES {
        log_lines.remove(0);
    }
    log_lines.push(line);
}

/// Connect with a bounded timeout to the first resolvable address (C12).
fn connect_with_timeout(server_addr: &str) -> Result<TcpStream, String> {
    let addrs: Vec<std::net::SocketAddr> = server_addr
        .to_socket_addrs()
        .map_err(|e| format!("Không phân giải được địa chỉ máy chủ '{server_addr}': {e}"))?
        .collect();
    if addrs.is_empty() {
        return Err(format!("Không phân giải được địa chỉ máy chủ '{server_addr}'."));
    }
    let mut last_err = String::new();
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(e) => last_err = format!("{addr}: {e}"),
        }
    }
    Err(format!(
        "Không thể kết nối TCP tới máy chủ '{server_addr}' trong {} giây: {last_err}",
        CONNECT_TIMEOUT.as_secs()
    ))
}

/// Connect to the Teacher LAN TCP server and run the authenticated handshake
/// (Challenge -> Hello+proof -> Welcome+teacher proof, C1). Works identically
/// for a discovered teacher and a fixed `server_ip`. After Welcome, every
/// frame is sealed/opened with [`SecureSession`].
pub fn run_agent_session_with_options(
    server_addr: &str,
    room_secret: &str,
    machine_id: &str,
    student_name: &str,
    mac_address: &str,
    options: &AgentSessionOptions,
    max_commands: Option<usize>,
) -> Result<AgentSessionResult, String> {
    let mut read_stream = connect_with_timeout(server_addr)?;
    let _ = read_stream.set_nodelay(true);
    read_stream
        .set_read_timeout(Some(HANDSHAKE_TIMEOUT))
        .map_err(|e| format!("Không đặt được read timeout: {e}"))?;
    read_stream
        .set_write_timeout(Some(WRITE_TIMEOUT))
        .map_err(|e| format!("Không đặt được write timeout: {e}"))?;
    // Note: std TcpStream exposes no TCP keepalive switch; the session read
    // deadline below is the liveness mechanism (C12).
    let peer_ip = read_stream
        .peer_addr()
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| server_addr.to_string());
    let derived_subnet = derive_lan_subnet_from_ip(&peer_ip);
    let mut log_lines = Vec::new();

    // 1a. Teacher challenge first: proves nothing yet, binds our proof to a
    //     fresh server nonce.
    let server_nonce = match TeacherPacket::read_from(&mut read_stream)? {
        TeacherPacket::Challenge { server_nonce } => {
            if server_nonce.trim().is_empty() || server_nonce.len() > 256 {
                return Err("Máy chủ gửi Challenge không hợp lệ.".to_string());
            }
            server_nonce
        }
        other => {
            return Err(format!(
                "Gói tin đầu tiên từ máy chủ không phải Challenge: {other:?}"
            ));
        }
    };

    // 1b. Hello with our proof of the room secret (the secret itself is
    //     never sent).
    let agent_nonce = hex_encode(&random_bytes(16));
    let hostname = win_os::detect_machine_id();
    AgentPacket::Hello {
        machine_id: machine_id.to_string(),
        hostname,
        student_name: student_name.to_string(),
        mac_address: mac_address.to_string(),
        proof: agent_proof(room_secret, &agent_nonce, &server_nonce, machine_id),
        agent_nonce: agent_nonce.clone(),
    }
    .write_to(&mut read_stream)?;
    read_stream
        .flush()
        .map_err(|e| format!("Lỗi gửi Hello: {e}"))?;

    // 1c. Welcome: verify the teacher proof BEFORE trusting anything in it.
    let server_thumb_interval_ms = match TeacherPacket::read_from(&mut read_stream)? {
        TeacherPacket::Welcome {
            accepted,
            message,
            thumb_interval_ms,
            server_nonce: welcome_nonce,
            proof,
        } => {
            let expected = teacher_proof(room_secret, &agent_nonce, &welcome_nonce, machine_id);
            if welcome_nonce != server_nonce || !ct_eq(proof.as_bytes(), expected.as_bytes()) {
                return Err(
                    "Xác thực máy giáo viên thất bại (teacher proof không đúng) — ngắt kết nối."
                        .to_string(),
                );
            }
            if !accepted {
                return Err(format!("Máy chủ giáo viên từ chối kết nối: {message}"));
            }
            push_log(
                &mut log_lines,
                format!(
                    "Đã kết nối và xác thực máy giáo viên tại {server_addr}: {message} (chu kỳ ảnh {thumb_interval_ms} ms)"
                ),
            );
            thumb_interval_ms.clamp(1000, 10_000)
        }
        other => {
            return Err(format!(
                "Gói tin bắt tay từ máy chủ không phải Welcome: {other:?}"
            ));
        }
    };

    // 1d. Encrypted session from here on; writer thread + read deadline.
    let session = SecureSession::new(room_secret, &agent_nonce, &server_nonce, false);
    let mut recv_session = session.clone();
    let write_stream = read_stream
        .try_clone()
        .map_err(|e| format!("Không sao chép được socket TCP: {e}"))?;
    let (writer, writer_handle) = spawn_writer(write_stream, session);
    read_stream
        .set_read_timeout(Some(SESSION_READ_DEADLINE))
        .map_err(|e| format!("Không đặt được read timeout phiên: {e}"))?;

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
        push_log(&mut log_lines, format!(
            "Đã gửi cảnh báo TamperAttempt (lần {}) về máy chủ giáo viên.",
            options.initial_tamper_count
        ));
    }

    // 4. Shared state & the ONE process-wide ScreenLock controller (C6):
    //    the same overlay/hook survives reconnects, so unlock always works
    //    and the first heartbeat of a new session reports the real state.
    let screen_lock = match &options.screen_lock {
        Some(ctrl) => {
            ctrl.configure(&options.password_hash, options.execute_os_actions);
            Arc::clone(ctrl)
        }
        None => shared_controller(&options.password_hash, options.execute_os_actions),
    };
    screen_lock.sync_to_ui();
    // SafeGuard "đã tha" bookkeeping shared by bg scanner, unlock command and
    // the emergency-unlock callback (C7).
    let forgiven = Arc::new(Mutex::new(ForgivenRules::new()));
    let recent_violations: Arc<Mutex<Vec<(String, String)>>> =
        Arc::new(Mutex::new(Vec::new()));
    let forgive_recent: Arc<dyn Fn() + Send + Sync> = {
        let forgiven = Arc::clone(&forgiven);
        let recent_violations = Arc::clone(&recent_violations);
        Arc::new(move || {
            let now = Instant::now();
            if let (Ok(mut forgiven), Ok(recent)) =
                (forgiven.lock(), recent_violations.lock())
            {
                for (rule, title) in recent.iter() {
                    forgiven.forgive(rule, title, now);
                }
            }
        })
    };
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
        let forgive_cb = Arc::clone(&forgive_recent);
        let use_real = options.execute_os_actions;
        screen_lock.set_on_emergency_unlock(move || {
            forgive_cb();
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
    push_log(&mut log_lines, format!(
        "Đã gửi Heartbeat và ảnh màn hình JPEG ban đầu ({}x{}, {} bytes)",
        init_cfg.width, init_cfg.height, init_bytes
    ));

    // 6. Optional background streaming + Always-On SafeGuard scanner thread
    let stop_bg = Arc::new(AtomicBool::new(false));
    let bg_handle = if options.enable_background_loop && max_commands.is_none() {
        let stop_flag = Arc::clone(&stop_bg);
        let bg_writer = Arc::clone(&writer);
        let bg_shared = Arc::clone(&shared);
        let bg_lock = Arc::clone(&screen_lock);
        let bg_forgiven = Arc::clone(&forgiven);
        let bg_recent = Arc::clone(&recent_violations);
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
                    let mut cooldowns = ViolationCooldowns::new();

                    while !stop_flag.load(Ordering::SeqCst) {
                        thread::sleep(Duration::from_millis(200));
                        if stop_flag.load(Ordering::SeqCst) {
                            break;
                        }

                        // A. SafeGuard scan (C7): title/keyword rules judge only
                        //    the foreground window; learning apps warn only;
                        //    forgiven rule+title and cooldown suppress repeats;
                        //    only the single offending process is terminated.
                        if execute_os
                            && run_safeguard
                            && last_scan.elapsed() >= Duration::from_millis(1200)
                        {
                            last_scan = Instant::now();
                            let procs = win_os::enumerate_live_processes();
                            if !procs.is_empty() {
                                let visible_apps = extract_visible_app_names(&procs);
                                let foreground = win_os::get_foreground_app();
                                let foreground_pid = win_os::get_foreground_pid();
                                let student_now = if let Ok(mut st) = bg_shared.lock() {
                                    st.running_apps = visible_apps;
                                    if let Some((exe, title)) = &foreground {
                                        st.active_app = exe.clone();
                                        st.window_title = title.clone();
                                    }
                                    st.student_name.clone()
                                } else {
                                    String::new()
                                };

                                for proc_info in &procs {
                                    if proc_info.pid == own_pid
                                        || proc_info.exe_name.eq_ignore_ascii_case("maytram.exe")
                                        || actions::is_protected_process(&proc_info.exe_name)
                                    {
                                        continue;
                                    }
                                    let is_foreground = foreground_pid == Some(proc_info.pid);
                                    // For the foreground process judge its real
                                    // foreground title, not the concatenation of
                                    // every window/tab title of that PID.
                                    let snapshot;
                                    let proc_ref = if is_foreground {
                                        if let Some((_, title)) = &foreground {
                                            snapshot = crate::safeguard::ProcessSnapshot {
                                                window_title: title.clone(),
                                                ..proc_info.clone()
                                            };
                                            &snapshot
                                        } else {
                                            proc_info
                                        }
                                    } else {
                                        proc_info
                                    };
                                    let Some(finding) = sg.inspect_process_classified(
                                        proc_ref,
                                        is_foreground,
                                        &bg_machine_id,
                                        &student_now,
                                        &win_os::current_unix_secs().to_string(),
                                    ) else {
                                        continue;
                                    };
                                    let now = Instant::now();
                                    if bg_forgiven
                                        .lock()
                                        .map(|mut f| {
                                            f.is_forgiven(&finding.rule_key, &finding.title_key, now)
                                        })
                                        .unwrap_or(false)
                                    {
                                        continue; // teacher already forgave this
                                    }
                                    if !cooldowns.check_and_mark(
                                        &finding.rule_key,
                                        &finding.title_key,
                                        now,
                                    ) {
                                        continue; // anti-spam cooldown (180 s)
                                    }
                                    if let Ok(mut recent) = bg_recent.lock() {
                                        recent.push((
                                            finding.rule_key.clone(),
                                            finding.title_key.clone(),
                                        ));
                                        if recent.len() > 32 {
                                            recent.remove(0);
                                        }
                                    }

                                    let mut ev = finding.event;
                                    match finding.action {
                                        GuardAction::WarnOnly => {
                                            // Learning app / browser title:
                                            // report only, never kill or lock.
                                            ev.auto_locked = false;
                                            ev.process_terminated = false;
                                        }
                                        GuardAction::Block => {
                                            ev.process_terminated =
                                                win_os::kill_pid(proc_info.pid).is_ok();
                                            ev.auto_locked = if auto_lock
                                                && !bg_lock.desired_locked()
                                            {
                                                // Refused when no emergency
                                                // password is configured (C12).
                                                bg_lock
                                                    .set_locked(true, &ev.detail)
                                                    .is_ok()
                                            } else {
                                                bg_lock.desired_locked()
                                            };
                                        }
                                    }
                                    let _ = write_packet(
                                        &bg_writer,
                                        &AgentPacket::SafetyViolation {
                                            category_code: violation_code(&ev.category),
                                            matched_rule: ev.matched_rule,
                                            detail: ev.detail,
                                            auto_locked: ev.auto_locked,
                                        },
                                    );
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

    // 7. Command loop: every frame is opened (authenticated + decrypted);
    //    a 30 s silence, EOF, or an unauthentic frame ends the session and
    //    the worker returns to discovery with backoff (C12).
    let mut commands_handled = 0usize;
    let safeguard = SafeGuardEngine::default();

    'command_loop: loop {
        if let Some(limit) = max_commands {
            if commands_handled >= limit {
                break;
            }
        }

        let packet = match read_frame(&mut read_stream) {
            Ok(sealed) => match recv_session.open(&sealed) {
                Ok(plaintext) => match TeacherPacket::decode(&plaintext) {
                    Ok(p) => p,
                    Err(e) => {
                        push_log(
                            &mut log_lines,
                            format!("Dừng phiên do gói tin không hợp lệ: {e}"),
                        );
                        break 'command_loop;
                    }
                },
                Err(e) => {
                    push_log(
                        &mut log_lines,
                        format!("Dừng phiên do khung không xác thực được: {e}"),
                    );
                    break 'command_loop;
                }
            },
            Err(e) => {
                push_log(
                    &mut log_lines,
                    format!(
                        "Phiên kết nối đã kết thúc hoặc quá {} giây không nhận khung nào: {e}",
                        SESSION_READ_DEADLINE.as_secs()
                    ),
                );
                break 'command_loop;
            }
        };

        match packet {
            TeacherPacket::Challenge { .. } | TeacherPacket::Welcome { .. } => {
                push_log(
                    &mut log_lines,
                    "Bỏ qua gói Challenge/Welcome bất ngờ giữa phiên.".to_string(),
                );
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
                push_log(&mut log_lines, format!("[#{request_id}] RequestThumb -> {summary}"));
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
                push_log(&mut log_lines, format!("[#{request_id}] SetStreamMode -> {summary}"));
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
                push_log(&mut log_lines, format!("[#{request_id}] RequestCheckIn -> {summary}"));
                commands_handled += 1;
            }

            TeacherPacket::LaunchApp {
                request_id,
                program,
                args,
                maximize,
            } => {
                // C8: allowlist validation, absolute existing path, direct
                // ShellExecuteW — no cmd /C start, no shell anywhere.
                let launch_res = actions::validate_launch_request(&program, &args, maximize)
                    .and_then(|spec| {
                        if options.execute_os_actions {
                            let path = actions::resolve_launch_path(&spec)?;
                            win_os::launch_app_direct(&path, &spec.args, spec.maximize)?;
                            Ok((spec.exe_name.clone(), path.display().to_string()))
                        } else {
                            Ok((spec.exe_name.clone(), spec.exe_name.clone()))
                        }
                    });
                match launch_res {
                    Ok((resolved, launched)) => {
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
                        let summary = format!("Đã mở ứng dụng '{resolved}' ({launched})");
                        write_packet(
                            &writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: true,
                                summary: summary.clone(),
                            },
                        )?;
                        push_log(&mut log_lines, format!("[#{request_id}] LaunchApp -> {summary}"));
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
                        push_log(
                            &mut log_lines,
                            format!("[#{request_id}] LaunchApp FAILED -> {err}"),
                        );
                    }
                }
                commands_handled += 1;
            }

            TeacherPacket::CloseApp {
                request_id,
                process_name,
                force,
            } => {
                // C8: alias or plain .exe name only; protected/MayTram refused;
                // taskkill exit code is checked and reported honestly.
                let alias_resolved = actions::resolve_teaching_app_alias(&process_name);
                let close_res = actions::build_close_app_command(&alias_resolved, force)
                    .and_then(|cmd| {
                        if options.execute_os_actions {
                            win_os::run_hidden_command(&cmd[0], &cmd[1..])
                                .map(|_| cmd.join(" "))
                        } else {
                            Ok(cmd.join(" "))
                        }
                    });
                match close_res {
                    Ok(cmd_text) => {
                        let alias_low = alias_resolved.to_ascii_lowercase();
                        let (removed, app, title, apps) = {
                            let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                            let before = st.running_apps.len();
                            st.running_apps
                                .retain(|p| p.to_ascii_lowercase() != alias_low);
                            let removed = before.saturating_sub(st.running_apps.len());
                            if st.active_app.to_ascii_lowercase() == alias_low {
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
                                st.window_title =
                                    format!("{} — {}", st.active_app, st.student_name);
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
                            "Đã đóng '{alias_resolved}' (gỡ {removed} mục đang chạy; lệnh: {cmd_text})"
                        );
                        write_packet(
                            &writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: true,
                                summary: summary.clone(),
                            },
                        )?;
                        push_log(&mut log_lines, format!("[#{request_id}] CloseApp -> {summary}"));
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
                        push_log(
                            &mut log_lines,
                            format!("[#{request_id}] CloseApp FAILED -> {err}"),
                        );
                    }
                }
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

                let mut close_failures: Vec<String> = Vec::new();
                if options.execute_os_actions {
                    for cmd in &plan.commands {
                        if let Err(e) = win_os::run_hidden_command(&cmd[0], &cmd[1..]) {
                            // taskkill 128 = process already gone: not a failure.
                            if !e.contains("128") {
                                close_failures.push(e);
                            }
                        }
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

                let summary = if close_failures.is_empty() {
                    format!(
                        "Đã đóng {} ứng dụng học sinh, giữ lại {} tiến trình hệ thống ({})",
                        closed_count,
                        apps.len(),
                        apps.join(", ")
                    )
                } else {
                    format!(
                        "Đóng ứng dụng học sinh một phần: {} lệnh, {} lỗi: {}",
                        closed_count,
                        close_failures.len(),
                        close_failures.join("; ")
                    )
                };
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok: close_failures.is_empty(),
                        summary: summary.clone(),
                    },
                )?;
                push_log(&mut log_lines, format!("[#{request_id}] CloseAllStudentApps -> {summary}"));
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
                        push_log(&mut log_lines, format!("[#{request_id}] ClearDesktop -> {summary}"));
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
                        push_log(&mut log_lines, format!("[#{request_id}] ClearDesktop FAILED -> {err}"));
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
                        push_log(&mut log_lines, format!("[#{request_id}] PushFile -> {summary}"));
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
                        push_log(&mut log_lines, format!("[#{request_id}] PushFile FAILED -> {err}"));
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
                            push_log(&mut log_lines, format!("[#{request_id}] CollectFiles FAILED -> {err}"));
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
                            push_log(&mut log_lines, format!("[#{request_id}] CollectFiles -> {summary}"));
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
                        push_log(&mut log_lines, format!("[#{request_id}] CollectFiles FAILED -> {err}"));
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
                                push_log(&mut log_lines, format!("[#{request_id}] Power -> {summary}"));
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
                                push_log(&mut log_lines, format!("[#{request_id}] Power FAILED -> {err}"));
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
                        push_log(&mut log_lines, format!("[#{request_id}] Power FAILED -> {err}"));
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
                // C8/C9: subnet strictly validated; apply/rollback check every
                // netsh/reg exit code and report real failures.
                let result = build_coccoc_lock_plan(&safeguard.blocked_domains, &subnet, enabled)
                    .and_then(|plan| {
                        if options.execute_os_actions {
                            if enabled {
                                apply_lock_plan(&plan)
                            } else {
                                rollback_firewall_lock(&plan)
                            }
                        } else if enabled {
                            Ok(format!(
                                "[Dry-run] Sẵn sàng áp dụng khóa Internet cứng ({} policy kèm sao lưu, {} rule firewall chặn ngoài subnet {}, đóng {} trình duyệt).",
                                plan.registry_policies.len(),
                                plan.firewall_add_commands.len(),
                                plan.teacher_lan_subnet,
                                plan.kill_image_names.len()
                            ))
                        } else {
                            Ok(format!(
                                "[Dry-run] Sẵn sàng gỡ {} rule firewall và khôi phục policy registry từ bản sao lưu.",
                                plan.firewall_delete_commands.len()
                            ))
                        }
                    });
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
                        push_log(&mut log_lines, format!("[#{request_id}] SetHardInternetLock -> {summary}"));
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
                        push_log(&mut log_lines, format!(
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
                // C12: locking without an emergency password hash is refused
                // with an error ACK. C7: a teacher unlock forgives recent
                // SafeGuard rule+title pairs for 10 minutes.
                let lock_res = screen_lock.set_locked(new_locked, &message);
                if lock_res.is_ok() && !new_locked {
                    forgive_recent();
                }
                let actual_locked = screen_lock.is_locked();
                let (app, title, apps, cfg) = {
                    let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                    st.window_title = if actual_locked && !message.trim().is_empty() {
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
                    actual_locked,
                    &apps,
                    options.execute_os_actions,
                )?;
                let _ = send_screen_jpeg(
                    &writer,
                    &app,
                    actual_locked,
                    &cfg,
                    options.execute_os_actions,
                )?;

                let (ok, summary) = match lock_res {
                    Ok(()) => (
                        true,
                        if new_locked {
                            format!("Đã khóa màn hình máy trạm: {message}")
                        } else {
                            format!("Đã mở khóa màn hình máy trạm: {message}")
                        },
                    ),
                    Err(err) => (false, err),
                };
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok,
                        summary: summary.clone(),
                    },
                )?;
                push_log(&mut log_lines, format!("[#{request_id}] SetScreenLock -> {summary}"));
                commands_handled += 1;
            }
        }
    }

    stop_bg.store(true, Ordering::SeqCst);
    if let Some(h) = bg_handle {
        let _ = h.join();
    }
    // Detach the emergency-unlock callback and close the writer queue so the
    // writer thread exits; shutdown wakes it even mid-write (bounded by the
    // 10 s write timeout regardless).
    screen_lock.clear_on_emergency_unlock();
    let _ = read_stream.shutdown(std::net::Shutdown::Both);
    drop(writer);
    let _ = writer_handle.join();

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

    const TEST_SECRET: &str = "test-room-secret-0123456789abcdef";

    /// Minimal authenticated teacher stub: Challenge -> verify Hello proof ->
    /// Welcome with teacher proof -> sealed frames both ways.
    struct StubTeacher {
        conn: TcpStream,
        session: SecureSession,
    }

    impl StubTeacher {
        fn handshake(mut conn: TcpStream, accepted: bool) -> Self {
            let server_nonce = hex_encode(&random_bytes(16));
            TeacherPacket::Challenge {
                server_nonce: server_nonce.clone(),
            }
            .write_to(&mut conn)
            .unwrap();
            let (machine_id, agent_nonce) = match AgentPacket::read_from(&mut conn).unwrap() {
                AgentPacket::Hello {
                    machine_id,
                    agent_nonce,
                    proof,
                    ..
                } => {
                    assert_eq!(
                        proof,
                        agent_proof(TEST_SECRET, &agent_nonce, &server_nonce, &machine_id),
                        "agent proof must verify"
                    );
                    (machine_id, agent_nonce)
                }
                other => panic!("Expected Hello, got {other:?}"),
            };
            TeacherPacket::Welcome {
                accepted,
                message: if accepted {
                    "Chào mừng vào phòng máy".to_string()
                } else {
                    "Sai mã phòng".to_string()
                },
                thumb_interval_ms: 2500,
                proof: teacher_proof(TEST_SECRET, &agent_nonce, &server_nonce, &machine_id),
                server_nonce: server_nonce.clone(),
            }
            .write_to(&mut conn)
            .unwrap();
            let session = SecureSession::new(TEST_SECRET, &agent_nonce, &server_nonce, true);
            Self { conn, session }
        }

        fn send(&mut self, packet: TeacherPacket) {
            let sealed = self.session.seal(&packet.encode());
            write_frame(&mut self.conn, &sealed).unwrap();
            self.conn.flush().unwrap();
        }

        fn read(&mut self) -> AgentPacket {
            let sealed = read_frame(&mut self.conn).unwrap();
            let plaintext = self.session.open(&sealed).unwrap();
            AgentPacket::decode(&plaintext).unwrap()
        }
    }

    fn fresh_beacon(nonce_byte: u8) -> TeacherBeacon {
        TeacherBeacon {
            tcp_port: 45450,
            teacher_label: "Phòng Tin học A1".to_string(),
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            nonce_hex: hex_encode(&[nonce_byte; 16]),
        }
    }

    #[test]
    fn discover_only_trusts_signed_fresh_non_replayed_beacons() {
        // Some sandboxes forbid UDP sends entirely; skip there (the test
        // still runs on Windows/CI where discovery actually operates).
        {
            let probe_rx = UdpSocket::bind("127.0.0.1:0").unwrap();
            let probe_port = probe_rx.local_addr().unwrap().port();
            let probe_tx = UdpSocket::bind("127.0.0.1:0").unwrap();
            if probe_tx.send_to(b"probe", ("127.0.0.1", probe_port)).is_err() {
                eprintln!("skipping discovery test: UDP send not permitted here");
                return;
            }
        }
        let probe = UdpSocket::bind("127.0.0.1:0").unwrap();
        let udp_port = probe.local_addr().unwrap().port();
        drop(probe);

        // Phase 1: unsigned/wrong-secret noise, then the real signed beacon.
        let sender_handle = thread::spawn(move || {
            let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
            let wrong_secret =
                fresh_beacon(1).encode_with_secret("another-secret-0123456789abcdef");
            let target = fresh_beacon(2).encode_with_secret(TEST_SECRET);
            for _ in 0..300 {
                thread::sleep(Duration::from_millis(15));
                let _ = sender.send_to(b"QLPM-AI-TEACHER-V1|phongmay|45450|Fake", ("127.0.0.1", udp_port));
                let _ = sender.send_to(wrong_secret.as_bytes(), ("127.0.0.1", udp_port));
                let _ = sender.send_to(target.as_bytes(), ("127.0.0.1", udp_port));
            }
        });

        let mut seen = HashSet::new();
        let discovered =
            discover_teacher_lan(TEST_SECRET, udp_port, Duration::from_secs(5), &mut seen)
                .unwrap();
        assert_eq!(discovered.0, "127.0.0.1");
        assert_eq!(discovered.1, 45450);
        assert_eq!(seen.len(), 1);
        let _ = sender_handle.join();

        // Phase 2: replaying the exact same beacon (same nonce) is rejected.
        let replay_handle = thread::spawn(move || {
            let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
            let replay = fresh_beacon(2).encode_with_secret(TEST_SECRET);
            for _ in 0..60 {
                thread::sleep(Duration::from_millis(15));
                let _ = sender.send_to(replay.as_bytes(), ("127.0.0.1", udp_port));
            }
        });
        let replayed =
            discover_teacher_lan(TEST_SECRET, udp_port, Duration::from_millis(400), &mut seen);
        assert!(replayed.is_err(), "replayed beacon nonce must be rejected");
        let _ = replay_handle.join();
    }

    #[test]
    fn run_agent_session_returns_err_when_teacher_rejects_welcome() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let workdir = temp_session_dir("reject");

        let server = thread::spawn(move || {
            let (conn, _) = listener.accept().unwrap();
            let _teacher = StubTeacher::handshake(conn, false);
        });

        let err = run_agent_session(
            &addr,
            TEST_SECRET,
            "MAY-09",
            "Học Sinh Test",
            "AA:BB:CC:DD:EE:09",
            &workdir,
            None,
        )
        .unwrap_err();
        assert!(err.contains("Sai mã phòng"), "unexpected error: {err}");

        server.join().unwrap();
        let _ = fs::remove_dir_all(&workdir);
    }

    #[test]
    fn run_agent_session_rejects_fake_teacher_with_bad_proof() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let workdir = temp_session_dir("fake_teacher");

        let server = thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            let server_nonce = hex_encode(&random_bytes(16));
            TeacherPacket::Challenge {
                server_nonce: server_nonce.clone(),
            }
            .write_to(&mut conn)
            .unwrap();
            let _hello = AgentPacket::read_from(&mut conn).unwrap();
            // Impostor does not know the secret: proof is garbage.
            TeacherPacket::Welcome {
                accepted: true,
                message: "Tin tôi đi".to_string(),
                thumb_interval_ms: 2500,
                server_nonce,
                proof: "00".repeat(32),
            }
            .write_to(&mut conn)
            .unwrap();
        });

        let err = run_agent_session(
            &addr,
            TEST_SECRET,
            "MAY-09",
            "Học Sinh Test",
            "AA:BB:CC:DD:EE:09",
            &workdir,
            None,
        )
        .unwrap_err();
        assert!(err.contains("Xác thực máy giáo viên thất bại"), "unexpected: {err}");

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
            let (conn, _) = listener.accept().unwrap();
            // 1. Authenticated handshake (Challenge/Hello/Welcome + proofs),
            //    then every frame is sealed.
            let mut teacher = StubTeacher::handshake(conn, true);

            // 2. Initial Heartbeat + JPEG ScreenThumb (320x180)
            assert!(matches!(
                teacher.read(),
                AgentPacket::Heartbeat { locked: false, .. }
            ));
            let initial_thumb = match teacher.read() {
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
            teacher.send(TeacherPacket::RequestThumb { request_id: 1 });
            assert!(matches!(
                teacher.read(),
                AgentPacket::ScreenThumb { .. }
            ));
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 1, ok: true, .. }
            ));

            // 4. LaunchApp (Scratch)
            teacher.send(TeacherPacket::LaunchApp {
                request_id: 2,
                program: "scratch".to_string(),
                args: vec![],
                maximize: true,
            });
            match teacher.read() {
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
            let scratch_thumb = match teacher.read() {
                AgentPacket::ScreenThumb { image_bytes, .. } => image_bytes,
                other => panic!("Expected ScreenThumb after LaunchApp, got {other:?}"),
            };
            assert!(
                scratch_thumb != initial_thumb,
                "Scratch thumbnail should differ from initial desktop thumbnail"
            );
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 2, ok: true, .. }
            ));

            // 5. LaunchApp (Word) + CloseApp (winword.exe)
            teacher.send(TeacherPacket::LaunchApp {
                request_id: 3,
                program: "word".to_string(),
                args: vec![],
                maximize: false,
            });
            let _ = teacher.read();
            let _ = teacher.read();
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 3, ok: true, .. }
            ));

            teacher.send(TeacherPacket::CloseApp {
                request_id: 4,
                process_name: "winword.exe".to_string(),
                force: true,
            });
            match teacher.read() {
                AgentPacket::Heartbeat { running_apps, .. } => {
                    assert!(!running_apps.iter().any(|p| p.eq_ignore_ascii_case("winword.exe")));
                }
                other => panic!("Expected Heartbeat after CloseApp, got {other:?}"),
            }
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 4, ok: true, .. }
            ));

            // 6. CloseAllStudentApps
            teacher.send(TeacherPacket::CloseAllStudentApps {
                request_id: 5,
                extra_preserve: vec![],
                force: true,
            });
            match teacher.read() {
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
                teacher.read(),
                AgentPacket::ScreenThumb { .. }
            ));
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 5, ok: true, .. }
            ));

            // 7. ClearDesktop
            teacher.send(TeacherPacket::ClearDesktop {
                request_id: 6,
                archive_first: true,
                preserve_shortcuts: true,
            });
            match teacher.read() {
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
            teacher.send(TeacherPacket::PushFile {
                request_id: 7,
                dest_subdir: "BaiTap".to_string(),
                filename: "De_Thi.txt".to_string(),
                data: b"Cau 1: Lap trinh Rust".to_vec(),
            });
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 7, ok: true, .. }
            ));

            // 9. CollectFiles
            teacher.send(TeacherPacket::CollectFiles {
                request_id: 8,
                source_dir: "NopBai".to_string(),
                max_bytes: 1024 * 1024,
            });
            match teacher.read() {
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
            match teacher.read() {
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
            teacher.send(TeacherPacket::Power {
                request_id: 9,
                mode: 1,
                delay_secs: 30,
                reason: "Hết giờ thực hành".to_string(),
            });
            match teacher.read() {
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
            teacher.send(TeacherPacket::SetHardInternetLock {
                request_id: 10,
                enabled: true,
                teacher_lan_subnet: "AUTO".to_string(),
            });
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 10, ok: true, .. }
            ));

            teacher.send(TeacherPacket::SetHardInternetLock {
                request_id: 11,
                enabled: false,
                teacher_lan_subnet: "AUTO".to_string(),
            });
            match teacher.read() {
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
            teacher.send(TeacherPacket::SetScreenLock {
                request_id: 12,
                locked: true,
                message: "Tập trung nghe giảng".to_string(),
            });
            assert!(matches!(
                teacher.read(),
                AgentPacket::Heartbeat { locked: true, .. }
            ));
            let locked_thumb = match teacher.read() {
                AgentPacket::ScreenThumb { image_bytes, .. } => image_bytes,
                other => panic!("Expected ScreenThumb after SetScreenLock, got {other:?}"),
            };
            assert!(
                locked_thumb != initial_thumb,
                "Locked thumbnail should differ from initial desktop thumbnail"
            );
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 12, ok: true, .. }
            ));

            // 13. SetStreamMode -> HD 1280x720
            teacher.send(TeacherPacket::SetStreamMode {
                request_id: 13,
                hd: true,
                width: 1280,
                height: 720,
                interval_ms: 700,
                quality: 72,
            });
            match teacher.read() {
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
                teacher.read(),
                AgentPacket::ActionAck { request_id: 13, ok: true, .. }
            ));

            // 14. RequestCheckIn
            teacher.send(TeacherPacket::RequestCheckIn {
                request_id: 14,
                prompt: "Nhập tên học sinh".to_string(),
            });
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 14, ok: true, .. }
            ));

            drop(teacher);
        });

        let result = run_agent_session(
            &addr,
            TEST_SECRET,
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
