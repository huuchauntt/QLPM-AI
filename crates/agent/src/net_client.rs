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
use crate::classroom_ui;
use crate::remote_input;
use crate::capture::{capture_screen_jpeg, capture_state_jpeg};
use crate::coccoc_lock::{
    apply_lock_plan, build_browser_lock_plan, build_browser_lock_rollback_plan,
    derive_lan_subnet_from_ip, rollback_firewall_lock, BrowserLockScope,
};
use crate::safeguard::{
    safeguard_execution_decision, ForgivenRules, GuardAction, SafeGuardEngine,
    SafeGuardRuleToggles, ViolationCooldowns,
};
use crate::screen_lock::{shared_controller, ScreenLockController};
use crate::usb_lock;
use crate::win_os::{self, StudentPaths};
use qlpm_common::crypto::{ct_eq, hex_encode, random_bytes};
#[cfg(test)]
use qlpm_common::discovery::TeacherBeacon;
use qlpm_common::protocol::{
    is_safe_path_component, read_frame, write_frame, ClearDesktopOptions, PowerAction,
    ViolationCategory, MAX_FRAME_BYTES,
};
use qlpm_common::wire::{
    agent_proof, encode_hello_with_capabilities, teacher_proof, AgentPacket, SecureSession,
    TeacherPacket, AGENT_CAPABILITIES_CURRENT, PUSH_OPEN_FILE, PUSH_OPEN_FOLDER, PUSH_OPEN_NONE,
};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::net::{TcpStream, ToSocketAddrs};
#[cfg(test)]
use std::net::UdpSocket;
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

#[derive(Clone)]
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

/// Bốn quy tắc lớp học giáo viên mong muốn trong phiên này. Mặc định khớp
/// teacher-core (`internet_lock=false`, ba quy tắc còn lại `true`).
///
/// Đây là trạng thái *mong muốn*: riêng khóa trình duyệt còn có trạng thái
/// *đã áp dụng thật* ở vòng lệnh, vì firewall/policy có thể lỗi. Khi lỗi,
/// trạng thái mong muốn vẫn được giữ để lần gửi `SetRules` sau thử lại,
/// nhưng ACK phải nói rõ phần chưa áp dụng được.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassroomRules {
    pub internet_lock: bool,
    pub app_lock: bool,
    pub sensitive_keywords: bool,
    pub coccoc_lock: bool,
}

impl Default for ClassroomRules {
    fn default() -> Self {
        Self {
            internet_lock: false,
            app_lock: true,
            sensitive_keywords: true,
            coccoc_lock: true,
        }
    }
}

impl ClassroomRules {
    fn safeguard_toggles(self) -> SafeGuardRuleToggles {
        SafeGuardRuleToggles {
            app_lock: self.app_lock,
            sensitive_keywords: self.sensitive_keywords,
        }
    }
}

/// Trạng thái khóa trình duyệt đã áp dụng thật trong phiên. `None` ở vòng
/// lệnh nghĩa là chưa biết (đầu phiên mới: firewall/policy của phiên trước
/// có thể còn tồn tại), nên gói `SetRules`/`SetHardInternetLock` đầu tiên
/// phải reconcile thật thay vì giả định đang tắt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AppliedBrowserLock {
    pub internet_lock: bool,
    pub coccoc_lock: bool,
}

impl AppliedBrowserLock {
    fn effective_scope(self) -> Option<BrowserLockScope> {
        effective_browser_scope(self.internet_lock, self.coccoc_lock)
    }
}

fn effective_browser_scope(
    internet_lock: bool,
    coccoc_lock: bool,
) -> Option<BrowserLockScope> {
    if internet_lock {
        // Internet scope is a superset of Cốc Cốc scope.
        Some(BrowserLockScope::Internet)
    } else if coccoc_lock {
        Some(BrowserLockScope::CocCoc)
    } else {
        None
    }
}

type BrowserLockReconcileResult =
    Result<(Option<AppliedBrowserLock>, String), (Option<AppliedBrowserLock>, String)>;

/// Reconcile desired Internet/Cốc Cốc flags with the applied effective scope.
///
/// The operation closures are injected so transition/failure recovery can be
/// unit-tested without touching Windows firewall/registry:
/// - same effective scope: no OS operation (e.g. adding `coccoc_lock` while
///   Internet lock already covers Cốc Cốc, or removing it while Internet
///   lock remains on);
/// - Cốc Cốc -> Internet: apply the superset plan;
/// - Internet -> Cốc Cốc: full rollback, then apply Cốc Cốc-only;
/// - any scope -> off: full rollback;
/// - unknown initial state: always apply/rollback once, so a lock left by a
///   previous session cannot survive an "all off" packet unnoticed.
/// On apply failure after a known scope was active, the previous scope is
/// re-applied; if that also fails the applied state becomes unknown (`None`)
/// rather than claiming a state we cannot prove.
fn reconcile_browser_lock_with_ops(
    current: Option<AppliedBrowserLock>,
    desired_internet_lock: bool,
    desired_coccoc_lock: bool,
    // True when the teacher LAN subnet changed under an unchanged scope:
    // the firewall complement must be rebuilt for the new subnet.
    force_reapply: bool,
    mut apply_scope: impl FnMut(BrowserLockScope) -> Result<String, String>,
    mut rollback: impl FnMut() -> Result<String, String>,
) -> BrowserLockReconcileResult {
    let desired = AppliedBrowserLock {
        internet_lock: desired_internet_lock,
        coccoc_lock: desired_coccoc_lock,
    };
    let target_scope = desired.effective_scope();

    let Some(current_applied) = current else {
        return match target_scope {
            None => match rollback() {
                Ok(msg) => Ok((
                    Some(AppliedBrowserLock::default()),
                    format!(
                        "Đầu phiên chưa rõ trạng thái khóa trình duyệt cũ nên đã rollback để chắc chắn tắt cả Internet/Cốc Cốc: {msg}"
                    ),
                )),
                Err(err) => Err((None, err)),
            },
            Some(scope) => {
                // Unknown start state may hide a previous session's wider
                // Internet lock (Chrome/Edge policies). Roll back first,
                // then apply exactly the desired scope, so narrowing to
                // Cốc Cốc-only never leaves other browsers' policies behind.
                let rb_msg = match rollback() {
                    Ok(msg) => msg,
                    Err(err) => return Err((None, err)),
                };
                match apply_scope(scope) {
                    Ok(msg) => Ok((
                        Some(desired),
                        format!(
                            "Đầu phiên chưa rõ trạng thái khóa cũ nên đã rollback trước ({rb_msg}) rồi áp dụng {}: {msg}",
                            scope.label()
                        ),
                    )),
                    Err(err) => Err((
                        Some(AppliedBrowserLock::default()),
                        format!(
                            "Đã rollback khóa cũ ({rb_msg}) nhưng áp dụng {} thất bại: {err}",
                            scope.label()
                        ),
                    )),
                }
            }
        };
    };

    let current_scope = current_applied.effective_scope();
    if current_scope == target_scope && !force_reapply {
        return Ok((
            Some(desired),
            match target_scope {
                None => {
                    "Khóa Internet và khóa Cốc Cốc đều đang tắt; không cần rollback lại."
                        .to_string()
                }
                Some(scope) => format!(
                    "Giữ nguyên {} đang áp dụng; không ghi lại policy/firewall và không đóng lại trình duyệt.",
                    scope.label()
                ),
            },
        ));
    }

    match (current_scope, target_scope) {
        // Same scope, new teacher subnet: rebuild firewall complement.
        (Some(scope), Some(target)) if scope == target => match apply_scope(scope) {
            Ok(msg) => Ok((
                Some(desired),
                format!("Subnet máy giáo viên đã đổi nên áp dụng lại {}: {msg}", scope.label()),
            )),
            Err(err) => Err((Some(current_applied), err)),
        },
        // Off -> scope, or Cốc Cốc -> Internet superset.
        (None, Some(scope)) | (Some(BrowserLockScope::CocCoc), Some(scope))
            if scope == BrowserLockScope::Internet || current_scope.is_none() =>
        {
            match apply_scope(scope) {
                Ok(msg) => Ok((Some(desired), msg)),
                Err(err) => {
                    if let Some(previous_scope) = current_scope {
                        match apply_scope(previous_scope) {
                            Ok(restored) => Err((
                                Some(current_applied),
                                format!(
                                    "{err}; đã áp dụng lại {} trước đó: {restored}",
                                    previous_scope.label()
                                ),
                            )),
                            Err(restore_err) => Err((
                                None,
                                format!(
                                    "{err}; áp dụng lại {} trước đó cũng lỗi: {restore_err}",
                                    previous_scope.label()
                                ),
                            )),
                        }
                    } else {
                        Err((Some(current_applied), err))
                    }
                }
            }
        }
        // Internet -> Cốc Cốc-only: the superset must be rolled back first,
        // otherwise Chrome/Edge/Firefox rules and policies would remain.
        (Some(BrowserLockScope::Internet), Some(BrowserLockScope::CocCoc)) => {
            let rollback_msg = match rollback() {
                Ok(msg) => msg,
                Err(err) => return Err((Some(current_applied), err)),
            };
            match apply_scope(BrowserLockScope::CocCoc) {
                Ok(msg) => Ok((
                    Some(desired),
                    format!(
                        "Đã gỡ khóa Internet cứng nhưng giữ khóa Cốc Cốc riêng. Rollback: {rollback_msg} Áp dụng Cốc Cốc: {msg}"
                    ),
                )),
                Err(err) => match apply_scope(BrowserLockScope::Internet) {
                    Ok(restored) => Err((
                        Some(current_applied),
                        format!(
                            "Gỡ Internet xong nhưng áp dụng khóa Cốc Cốc riêng thất bại ({err}); đã áp dụng lại khóa Internet cứng trước đó: {restored}"
                        ),
                    )),
                    Err(restore_err) => Err((
                        None,
                        format!(
                            "Gỡ Internet xong nhưng áp dụng khóa Cốc Cốc riêng thất bại ({err}); áp dụng lại khóa Internet trước đó cũng lỗi: {restore_err}"
                        ),
                    )),
                },
            }
        }
        // Any scope -> off.
        (Some(_), None) => match rollback() {
            Ok(msg) => Ok((Some(AppliedBrowserLock::default()), msg)),
            Err(err) => Err((Some(current_applied), err)),
        },
        _ => Err((
            Some(current_applied),
            "Chuyển trạng thái khóa trình duyệt không hợp lệ.".to_string(),
        )),
    }
}

/// Production browser-lock reconciliation using the existing firewall +
/// registry-policy mechanism. In dry-run mode no OS state is touched, but
/// the returned applied state still follows the same transition rules so
/// session tests can verify sequencing and ACK wording.
fn reconcile_browser_lock(
    current: Option<AppliedBrowserLock>,
    desired_internet_lock: bool,
    desired_coccoc_lock: bool,
    blocked_domains: &[String],
    subnet: &str,
    execute_os_actions: bool,
    // Automatic default application (agent startup / connect, no teacher
    // action) passes `false`: policy + firewall apply immediately, but an
    // already-open browser is NOT killed, so unsaved student work is not
    // destroyed blindly. An explicit teacher SetRules/SetHardInternetLock
    // transition passes `true` (existing behaviour: close the browser so
    // background mode / Sidebar / PiP cannot keep running). Honest limit of
    // the no-kill path: connections the open browser already established
    // may continue until it is closed; new outside-LAN connections are
    // firewall-blocked and policies govern every new launch.
    terminate_running_browsers: bool,
    force_reapply: bool,
) -> BrowserLockReconcileResult {
    reconcile_browser_lock_with_ops(
        current,
        desired_internet_lock,
        desired_coccoc_lock,
        force_reapply,
        |scope| {
            let mut plan = build_browser_lock_plan(blocked_domains, subnet, scope)?;
            if !terminate_running_browsers {
                plan.kill_image_names.clear();
            }
            if execute_os_actions {
                let msg = apply_lock_plan(&plan)?;
                Ok(if terminate_running_browsers {
                    msg
                } else {
                    format!(
                        "{msg} Áp dụng mặc định tự động: không đóng trình duyệt đang mở để tránh mất bài chưa lưu; policy/firewall đã chặn kết nối mới ngoài LAN và chạy nền khi mở lại (kết nối đã thiết lập từ trước có thể còn tới khi đóng trình duyệt)."
                    )
                })
            } else {
                Ok(format!(
                    "[Dry-run] Sẵn sàng áp dụng {}: {} policy registry kèm sao lưu, {} rule firewall chặn ngoài subnet {}, đóng {}.",
                    scope.label(),
                    plan.registry_policies.len(),
                    plan.firewall_add_commands.len(),
                    plan.teacher_lan_subnet,
                    if plan.kill_image_names.is_empty() {
                        "không trình duyệt nào (áp dụng mặc định tự động, giữ phiên đang mở)".to_string()
                    } else {
                        plan.kill_image_names.join(", ")
                    }
                ))
            }
        },
        || {
            let plan = build_browser_lock_rollback_plan(blocked_domains, subnet)?;
            if execute_os_actions {
                rollback_firewall_lock(&plan)
            } else {
                Ok(format!(
                    "[Dry-run] Sẵn sàng gỡ {} rule firewall của cả khóa Internet/Cốc Cốc và khôi phục {} policy registry từ bản sao lưu.",
                    plan.firewall_delete_commands.len(),
                    plan.registry_policies.len()
                ))
            }
        },
    )
}

fn on_off(value: bool) -> &'static str {
    if value {
        "bật"
    } else {
        "tắt"
    }
}

/// Build the per-rule `SetRules` ACK. Desired and actually-applied browser
/// states are spelled out separately; a browser/firewall/policy failure or a
/// SafeGuard scanner that is not actually running makes the ACK `ok=false`
/// with the real reason instead of a fake success. The legacy
/// `always_on_safeguard` config flag no longer gates enforcement: default
/// locks are always on and only this teacher packet may turn them off.
fn set_rules_ack_summary(
    rules: ClassroomRules,
    applied: Option<AppliedBrowserLock>,
    browser_detail: &str,
    browser_ok: bool,
    _always_on_safeguard_legacy: bool,
    background_scanner_running: bool,
    execute_os_actions: bool,
) -> (bool, String) {
    let internet_part = match (rules.internet_lock, applied) {
        (true, Some(a)) if a.internet_lock => {
            "internet_lock=bật (đã áp dụng khóa mọi trình duyệt ngoài LAN)".to_string()
        }
        (true, Some(_)) => {
            "internet_lock=bật theo yêu cầu nhưng CHƯA áp dụng được".to_string()
        }
        (true, None) => {
            "internet_lock=bật theo yêu cầu nhưng trạng thái áp dụng chưa rõ do lỗi".to_string()
        }
        (false, Some(a)) if !a.internet_lock => {
            "internet_lock=tắt (không khóa mọi trình duyệt)".to_string()
        }
        (false, Some(_)) => {
            "internet_lock=tắt theo yêu cầu nhưng vẫn đang áp dụng do lỗi gỡ/chuyển trạng thái"
                .to_string()
        }
        (false, None) => {
            "internet_lock=tắt theo yêu cầu nhưng trạng thái áp dụng chưa rõ do lỗi".to_string()
        }
    };
    let coccoc_part = match (rules.coccoc_lock, applied) {
        (true, Some(a)) if a.coccoc_lock && a.internet_lock => {
            "coccoc_lock=bật (đã áp dụng, nằm trong khóa Internet cứng)".to_string()
        }
        (true, Some(a)) if a.coccoc_lock => {
            "coccoc_lock=bật (đã áp dụng riêng cho Cốc Cốc/browser.exe: policy tắt chạy nền + firewall chặn ngoài LAN; không đóng trình duyệt khác hay app học tập; phiên Cốc Cốc mở từ trước khi áp dụng mặc định không bị giết tự động nên kết nối đã thiết lập có thể còn tới khi đóng)"
                .to_string()
        }
        (true, Some(_)) => {
            "coccoc_lock=bật theo yêu cầu nhưng CHƯA áp dụng được".to_string()
        }
        (true, None) => {
            "coccoc_lock=bật theo yêu cầu nhưng trạng thái áp dụng chưa rõ do lỗi".to_string()
        }
        (false, Some(a)) if !a.coccoc_lock && a.internet_lock => {
            "coccoc_lock=tắt riêng, nhưng Cốc Cốc vẫn bị chặn bởi internet_lock".to_string()
        }
        (false, Some(a)) if !a.coccoc_lock => {
            "coccoc_lock=tắt (đã rollback khóa Cốc Cốc riêng)".to_string()
        }
        (false, Some(_)) => {
            "coccoc_lock=tắt theo yêu cầu nhưng vẫn đang áp dụng do lỗi gỡ/chuyển trạng thái"
                .to_string()
        }
        (false, None) => {
            "coccoc_lock=tắt theo yêu cầu nhưng trạng thái áp dụng chưa rõ do lỗi".to_string()
        }
    };
    let app_part = if rules.app_lock && execute_os_actions && !background_scanner_running {
        "app_lock=bật theo yêu cầu nhưng CHƯA thực thi vì background scanner không chạy trong phiên này"
            .to_string()
    } else if rules.app_lock {
        "app_lock=bật (background scanner chặn game/giả lập/phần mềm cấm; app học tập chỉ cảnh báo, không giết/khóa)"
            .to_string()
    } else {
        "app_lock=tắt (background scanner không chặn ứng dụng/phần mềm cấm)".to_string()
    };
    let sensitive_part = if rules.sensitive_keywords && execute_os_actions && !background_scanner_running {
        "sensitive_keywords=bật theo yêu cầu nhưng CHƯA thực thi vì background scanner không chạy trong phiên này"
            .to_string()
    } else if rules.sensitive_keywords {
        "sensitive_keywords=bật (quét từ khóa nhạy cảm trên tiêu đề foreground; app học tập chỉ cảnh báo, không giết/khóa)"
            .to_string()
    } else {
        "sensitive_keywords=tắt (không quét từ khóa nhạy cảm trên tiêu đề foreground)".to_string()
    };
    let safeguard_ok = (!rules.app_lock && !rules.sensitive_keywords)
        || !execute_os_actions
        || background_scanner_running;
    let ok = browser_ok && safeguard_ok;
    let summary = format!(
        "{}SetRules: {}; {}; {}; {}; {} trình duyệt: {}",
        if execute_os_actions { "" } else { "[Dry-run] " },
        internet_part,
        app_part,
        sensitive_part,
        coccoc_part,
        if browser_ok { "chi tiết" } else { "lỗi" },
        browser_detail
    );
    (ok, summary)
}


/// One SafeGuard finding queued while no teacher session is connected
/// (scanner runs from agent startup, before discovery succeeds). Drained
/// and reported at the start of the next session; capped so a long
/// teacher-offline period cannot grow memory without bound.
#[derive(Debug, Clone)]
pub struct QueuedViolation {
    pub category_code: u8,
    pub matched_rule: String,
    pub detail: String,
    pub auto_locked: bool,
}

const MAX_QUEUED_VIOLATIONS: usize = 64;

/// Process-wide classroom-rules state: desired rules (default locks ON),
/// actually-applied browser lock, the Always-On SafeGuard scanner flag,
/// forgiven/cooldown bookkeeping and queued violations. One instance lives
/// for the whole worker process, so enforcement starts at agent startup —
/// before/without a teacher connection — survives reconnects (a teacher
/// turning a rule off stays off across a dropped session until they turn
/// it back on), and only a teacher `SetRules` packet changes the desired
/// state. Nothing here asks the student anything.
pub struct SharedRulesState {
    desired: Mutex<ClassroomRules>,
    applied_browser: Mutex<Option<AppliedBrowserLock>>,
    applied_subnet: Mutex<String>,
    /// Serializes browser-lock OS transitions (startup default apply vs a
    /// teacher packet) so firewall/registry operations never interleave.
    reconcile_lock: Mutex<()>,
    safeguard_running: AtomicBool,
    forgiven: Mutex<ForgivenRules>,
    recent_violations: Mutex<Vec<(String, String)>>,
    queued_violations: Mutex<Vec<QueuedViolation>>,
    student_name: Mutex<String>,
}

impl SharedRulesState {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            desired: Mutex::new(ClassroomRules::default()),
            applied_browser: Mutex::new(None),
            applied_subnet: Mutex::new(String::new()),
            reconcile_lock: Mutex::new(()),
            safeguard_running: AtomicBool::new(false),
            forgiven: Mutex::new(ForgivenRules::new()),
            recent_violations: Mutex::new(Vec::new()),
            queued_violations: Mutex::new(Vec::new()),
            student_name: Mutex::new(String::new()),
        })
    }

    pub fn desired_rules(&self) -> ClassroomRules {
        *self.desired.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_desired_rules(&self, rules: ClassroomRules) {
        *self.desired.lock().unwrap_or_else(|e| e.into_inner()) = rules;
    }

    pub fn set_desired_internet_lock(&self, enabled: bool) {
        self.desired
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .internet_lock = enabled;
    }

    pub fn applied_browser_lock(&self) -> Option<AppliedBrowserLock> {
        *self.applied_browser.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn safeguard_running(&self) -> bool {
        self.safeguard_running.load(Ordering::SeqCst)
    }

    pub fn set_student_name(&self, name: &str) {
        *self.student_name.lock().unwrap_or_else(|e| e.into_inner()) = name.to_string();
    }

    fn student_name(&self) -> String {
        self.student_name
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Teacher unlock forgives recent rule+title pairs for 10 minutes (C7).
    pub fn forgive_recent(&self) {
        let now = Instant::now();
        if let (Ok(mut forgiven), Ok(recent)) = (
            self.forgiven.lock(),
            self.recent_violations.lock(),
        ) {
            for (rule, title) in recent.iter() {
                forgiven.forgive(rule, title, now);
            }
        }
    }

    pub fn drain_queued_violations(&self) -> Vec<QueuedViolation> {
        std::mem::take(&mut *self.queued_violations.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Đưa violation chưa gửi được (hàng đợi ghi đầy) trở lại đầu hàng
    /// đợi để nhịp sau gửi tiếp, thay vì mất cảnh báo.
    fn requeue_violations(&self, violations: Vec<QueuedViolation>) {
        if violations.is_empty() {
            return;
        }
        let mut queue = self
            .queued_violations
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut merged = violations;
        merged.append(&mut queue);
        if merged.len() > MAX_QUEUED_VIOLATIONS {
            let excess = merged.len() - MAX_QUEUED_VIOLATIONS;
            merged.drain(..excess);
        }
        *queue = merged;
    }

    fn queue_violation(&self, violation: QueuedViolation) {
        let mut queue = self
            .queued_violations
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if queue.len() >= MAX_QUEUED_VIOLATIONS {
            queue.remove(0);
        }
        queue.push(violation);
    }

    /// Reconcile the desired browser locks (Internet/Cốc Cốc) with the OS.
    /// Used for the automatic default application at startup/connect
    /// (`terminate_running_browsers=false`) and for explicit teacher
    /// packets (`true`). Returns `(ok, detail)`; on failure the applied
    /// state is updated to whatever could be proven, never faked, and the
    /// desired state is kept so the next call retries.
    pub fn reconcile_desired_browser_lock(
        &self,
        subnet: &str,
        execute_os_actions: bool,
        terminate_running_browsers: bool,
    ) -> (bool, String) {
        let _guard = self.reconcile_lock.lock().unwrap_or_else(|e| e.into_inner());
        let desired = self.desired_rules();
        let current = self.applied_browser_lock();
        let applied_subnet = self
            .applied_subnet
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let force_reapply = current
            .map(|a| a.effective_scope().is_some())
            .unwrap_or(false)
            && !applied_subnet.is_empty()
            && applied_subnet != subnet;
        let safeguard = SafeGuardEngine::default();
        let result = reconcile_browser_lock(
            current,
            desired.internet_lock,
            desired.coccoc_lock,
            &safeguard.blocked_domains,
            subnet,
            execute_os_actions,
            terminate_running_browsers,
            force_reapply,
        );
        match result {
            Ok((applied, msg)) => {
                *self.applied_browser.lock().unwrap_or_else(|e| e.into_inner()) = applied;
                *self.applied_subnet.lock().unwrap_or_else(|e| e.into_inner()) =
                    subnet.to_string();
                (true, msg)
            }
            Err((applied, err)) => {
                // If the proven applied scope already equals the desired
                // scope, the (re)apply ran against this subnet; record it
                // so a retry does not force-reapply and re-kill browsers.
                if applied.map(|a| a.effective_scope())
                    == Some(desired_scope(desired))
                {
                    *self.applied_subnet.lock().unwrap_or_else(|e| e.into_inner()) =
                        subnet.to_string();
                }
                *self.applied_browser.lock().unwrap_or_else(|e| e.into_inner()) = applied;
                (false, err)
            }
        }
    }
}

fn desired_scope(rules: ClassroomRules) -> Option<BrowserLockScope> {
    effective_browser_scope(rules.internet_lock, rules.coccoc_lock)
}

/// Start the Always-On SafeGuard scanner thread exactly once per
/// [`SharedRulesState`]. It runs from agent startup — before discovery and
/// independently of any teacher session — enforcing the desired toggles
/// (default: app_lock + sensitive_keywords ON): known game/emulator
/// executables are terminated by name even in the background, sensitive
/// keywords judge only the foreground title, and learning applications
/// are warn-only (never killed or locked). Findings are queued for the
/// next teacher session. Returns true when the scanner is running.
pub fn start_always_on_safeguard(
    shared_rules: &Arc<SharedRulesState>,
    screen_lock: Arc<ScreenLockController>,
    machine_id: String,
    auto_lock_on_violation: bool,
) -> bool {
    if shared_rules
        .safeguard_running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return true; // already running
    }
    let state = Arc::clone(shared_rules);
    let spawned = thread::Builder::new()
        .name("qlpm-agent-safeguard".to_string())
        .spawn(move || {
            let sg = SafeGuardEngine::default();
            let mut cooldowns = ViolationCooldowns::new();
            let own_pid = std::process::id();
            let own_exe_path = actions::own_exe_path_normalized();
            let own_exe_name = actions::own_exe_name();
            loop {
                let toggles = state.desired_rules().safeguard_toggles();
                if toggles.app_lock || toggles.sensitive_keywords {
                    let procs = win_os::enumerate_live_processes();
                    let foreground = win_os::get_foreground_app();
                    let foreground_pid = win_os::get_foreground_pid();
                    let student_now = state.student_name();
                    for proc_info in &procs {
                        // Bảo vệ theo đường dẫn: exe giả mạo tên hệ
                        // thống/MayTram ở thư mục học sinh vẫn bị quét.
                        // Nhưng own PID và mọi tiến trình trùng exe
                        // đang chạy (watchdog/worker) không bao giờ bị
                        // quét/giết, kể cả khi cài trong hồ sơ người dùng.
                        if proc_info.pid == own_pid
                            || own_exe_path.as_ref().is_some_and(|own| {
                                !proc_info.exe_path.trim().is_empty()
                                    && actions::normalize_windows_path(&proc_info.exe_path)
                                        == *own
                            })
                            || (proc_info.exe_path.trim().is_empty()
                                && own_exe_name.as_ref().is_some_and(|own| {
                                    proc_info.exe_name.eq_ignore_ascii_case(own)
                                }))
                            || actions::is_protected_process_at(
                                &proc_info.exe_name,
                                &proc_info.exe_path,
                            )
                        {
                            continue;
                        }
                        let is_foreground = foreground_pid == Some(proc_info.pid);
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
                        let Some(finding) = sg.inspect_process_classified_with_rules(
                            proc_ref,
                            is_foreground,
                            toggles,
                            &machine_id,
                            &student_now,
                            &win_os::current_unix_secs().to_string(),
                        ) else {
                            continue;
                        };
                        let now = Instant::now();
                        if state
                            .forgiven
                            .lock()
                            .map(|mut f| f.is_forgiven(&finding.rule_key, &finding.title_key, now))
                            .unwrap_or(false)
                        {
                            continue;
                        }
                        // Cooldown chỉ giới hạn cảnh báo/khóa màn hình:
                        // tiến trình Block mở lại trong thời gian cooldown
                        // vẫn bị kill ngay, chỉ không spam cảnh báo/khóa lại.
                        let cooldown_allows_alert =
                            cooldowns.check_and_mark(&finding.rule_key, &finding.title_key, now);
                        let (should_kill, should_alert) =
                            safeguard_execution_decision(finding.action, cooldown_allows_alert);
                        if should_alert {
                            if let Ok(mut recent) = state.recent_violations.lock() {
                                recent.push((finding.rule_key.clone(), finding.title_key.clone()));
                                if recent.len() > 32 {
                                    recent.remove(0);
                                }
                            }
                        }
                        let mut ev = finding.event;
                        ev.process_terminated =
                            should_kill && win_os::kill_pid(proc_info.pid).is_ok();
                        ev.auto_locked = if should_alert
                            && finding.action == GuardAction::Block
                            && auto_lock_on_violation
                            && !screen_lock.desired_locked()
                        {
                            screen_lock.set_locked(true, &ev.detail).is_ok()
                        } else {
                            finding.action == GuardAction::Block
                                && screen_lock.desired_locked()
                        };
                        if should_alert {
                            state.queue_violation(QueuedViolation {
                                category_code: violation_code(&ev.category),
                                matched_rule: ev.matched_rule,
                                detail: ev.detail,
                                auto_locked: ev.auto_locked,
                            });
                        }
                    }
                }
                thread::sleep(Duration::from_millis(1200));
            }
        });
    match spawned {
        Ok(_) => true,
        Err(_) => {
            shared_rules.safeguard_running.store(false, Ordering::SeqCst);
            false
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
fn safe_resolve_subdir(base: &Path, subdir: &str) -> Result<PathBuf, String> {
    let trimmed = subdir.trim();
    if trimmed.is_empty() || trimmed == "." {
        return Ok(base.to_path_buf());
    }
    if trimmed.contains('\\') {
        return Err(format!(
            "Đường dẫn thư mục con không an toàn (chặn path traversal): '{subdir}'"
        ));
    }
    let rel = Path::new(trimmed);
    let mut resolved = base.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => {
                if !is_safe_path_component(&seg.to_string_lossy()) {
                    return Err(format!(
                        "Tên thư mục con không an toàn: '{}' trong '{subdir}'",
                        seg.to_string_lossy()
                    ));
                }
                resolved.push(seg)
            }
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
    // Đoạn đầu BaiTap/NopBai khớp không phân biệt hoa/thường và được
    // chuẩn hóa về đúng thư mục gốc: "baitap/BaiTapTin7" không tạo thư
    // mục "baitap" riêng (trên hệ tệp phân biệt hoa/thường) và không
    // lệch gốc kiểm tra ensure_dir_under.
    let (first, rest) = match trimmed.split_once('/') {
        Some((first, rest)) => (first, Some(rest)),
        None => (trimmed, None),
    };
    let known_root = if first.eq_ignore_ascii_case("BaiTap") {
        Some(&paths.baitap)
    } else if first.eq_ignore_ascii_case("NopBai") {
        Some(&paths.nopbai)
    } else {
        None
    };
    if let Some(root) = known_root {
        return match rest {
            None | Some("") => Ok(root.clone()),
            Some(rest) => safe_resolve_subdir(root, rest),
        };
    }
    if paths.is_override {
        let base = paths.desktop.parent().unwrap_or(&paths.desktop);
        safe_resolve_subdir(base, trimmed)
    } else {
        safe_resolve_subdir(&paths.desktop, trimmed)
    }
}

/// The allowed root a resolved student folder must stay under (after
/// symlink resolution): `BaiTap/...` -> the BaiTap folder, `NopBai/...`
/// -> NopBai, anything else -> Desktop (or the override base).
fn student_folder_root(paths: &StudentPaths, subdir: &str) -> PathBuf {
    let first = subdir.trim().split('/').next().unwrap_or_default();
    if first.eq_ignore_ascii_case("BaiTap") {
        paths.baitap.clone()
    } else if first.eq_ignore_ascii_case("NopBai") {
        paths.nopbai.clone()
    } else if paths.is_override {
        paths
            .desktop
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| paths.desktop.clone())
    } else {
        paths.desktop.clone()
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
    // Queue plaintext, seal in the writer thread: sealing before enqueue
    // consumed an AEAD counter even when try_send failed on a full queue,
    // desynchronising every following frame and killing the session.
    inner: Mutex<mpsc::SyncSender<Vec<u8>>>,
}

/// Lỗi ghi gói đã phân loại: `Full` là tạm thời (hàng đợi 64 khung đang
/// đầy vì thu nhiều tệp — bỏ qua nhịp heartbeat/ảnh này, luồng nền
/// không được chết), `Closed` là phiên đã mất thật.
#[derive(Debug, Clone, PartialEq, Eq)]
enum WriteQueueError {
    Full,
    Closed(String),
}

impl WriteQueueError {
    fn into_string(self) -> String {
        match self {
            WriteQueueError::Full => {
                "Hàng đợi ghi TCP đầy hoặc đã đóng (mất phiên)".to_string()
            }
            WriteQueueError::Closed(msg) => msg,
        }
    }
}

impl SessionWriter {
    fn sender(&self) -> Result<mpsc::SyncSender<Vec<u8>>, String> {
        self.inner
            .lock()
            .map(|guard| guard.clone())
            .map_err(|_| "Khóa luồng ghi TCP bị lỗi (poisoned)".to_string())
    }

    fn encode_checked(packet: &AgentPacket) -> Result<Vec<u8>, String> {
        let plaintext = packet.encode();
        // Khung đã mã hóa = plaintext + 16 byte thẻ AEAD; vượt giới hạn
        // khung thì từ chối ngay tại đây thay vì để writer chết giữa
        // chừng và shutdown socket (đứt phiên không ack).
        if plaintext.len() + 16 > MAX_FRAME_BYTES {
            return Err(format!(
                "Gói tin {} bytes vượt giới hạn khung {} bytes nên không gửi được",
                plaintext.len(),
                MAX_FRAME_BYTES
            ));
        }
        Ok(plaintext)
    }

    fn write_packet(&self, packet: &AgentPacket) -> Result<(), String> {
        self.write_packet_classified(packet)
            .map_err(WriteQueueError::into_string)
    }

    fn write_packet_classified(
        &self,
        packet: &AgentPacket,
    ) -> Result<(), WriteQueueError> {
        let plaintext = Self::encode_checked(packet).map_err(WriteQueueError::Closed)?;
        let sender = self.sender().map_err(WriteQueueError::Closed)?;
        match sender.try_send(plaintext) {
            Ok(()) => Ok(()),
            Err(mpsc::TrySendError::Full(_)) => Err(WriteQueueError::Full),
            Err(mpsc::TrySendError::Disconnected(_)) => Err(WriteQueueError::Closed(
                "Hàng đợi ghi TCP đã đóng (mất phiên)".to_string(),
            )),
        }
    }

    /// Gửi có backpressure: hàng đợi đầy thì chờ (có hạn) thay vì lỗi
    /// ngay. Dùng cho FileCollected/ack thu bài để >64 tệp không rớt
    /// kết nối. Không giữ mutex hàng đợi trong lúc chờ.
    fn write_packet_blocking(
        &self,
        packet: &AgentPacket,
        timeout: Duration,
    ) -> Result<(), String> {
        let mut plaintext = Self::encode_checked(packet)?;
        let sender = self.sender()?;
        let deadline = Instant::now() + timeout;
        loop {
            match sender.try_send(plaintext) {
                Ok(()) => return Ok(()),
                Err(mpsc::TrySendError::Full(returned)) => {
                    plaintext = returned;
                    if Instant::now() >= deadline {
                        return Err(
                            "Hàng đợi ghi TCP đầy quá lâu khi gửi tệp thu bài (mất phiên)"
                                .to_string(),
                        );
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    return Err("Hàng đợi ghi TCP đã đóng (mất phiên)".to_string());
                }
            }
        }
    }
}

fn write_packet_blocking(
    writer: &Arc<SessionWriter>,
    packet: &AgentPacket,
) -> Result<(), String> {
    writer.write_packet_blocking(packet, COLLECT_SEND_TIMEOUT)
}

/// Spawn the writer thread owning the write half of the socket. On write
/// error it shuts the socket down so the reader wakes up immediately.
fn spawn_writer(
    mut write_stream: TcpStream,
    mut session: SecureSession,
) -> (Arc<SessionWriter>, thread::JoinHandle<()>) {
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(WRITER_QUEUE_CAPACITY);
    let handle = thread::Builder::new()
        .name("qlpm-agent-writer".to_string())
        .spawn(move || {
            while let Ok(plaintext) = rx.recv() {
                let sealed = session.seal(&plaintext);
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
            inner: Mutex::new(tx),
        }),
        handle,
    )
}

/// RAII dọn phiên: mọi đường thoát của `run_agent_session_with_options`
/// (kể cả `?` khi ghi TCP lỗi giữa vòng lệnh) đều dừng luồng nền, gỡ
/// callback điểm danh/bong bóng + mở khóa khẩn cấp, thả phím/chuột điều
/// khiển từ xa và đóng writer — học sinh không bị kẹt cửa sổ/callback
/// trỏ vào socket đã chết. Khai báo TRƯỚC `writer` để bản sao writer
/// của hàm được thả trước khi guard join luồng writer.
struct SessionCleanupGuard {
    execute_os_actions: bool,
    stop_bg: Option<Arc<AtomicBool>>,
    bg_handle: Option<thread::JoinHandle<()>>,
    screen_lock: Option<Arc<ScreenLockController>>,
    writer: Option<Arc<SessionWriter>>,
    writer_handle: Option<thread::JoinHandle<()>>,
    read_stream: Option<TcpStream>,
}

impl SessionCleanupGuard {
    fn new(execute_os_actions: bool) -> Self {
        Self {
            execute_os_actions,
            stop_bg: None,
            bg_handle: None,
            screen_lock: None,
            writer: None,
            writer_handle: None,
            read_stream: None,
        }
    }
}

impl Drop for SessionCleanupGuard {
    fn drop(&mut self) {
        if let Some(stop_bg) = &self.stop_bg {
            stop_bg.store(true, Ordering::SeqCst);
        }
        if let Some(handle) = self.bg_handle.take() {
            let _ = handle.join();
        }
        if let Some(screen_lock) = &self.screen_lock {
            screen_lock.clear_on_emergency_unlock();
        }
        classroom_ui::clear_session_callbacks(self.execute_os_actions);
        if self.execute_os_actions {
            // Tránh kẹt phím bổ trợ/nút chuột nếu mất kết nối giữa tổ hợp phím.
            remote_input::release_all_inputs();
        }
        if let Some(read_stream) = &self.read_stream {
            let _ = read_stream.shutdown(std::net::Shutdown::Both);
        }
        // Thả bản sao writer của guard (callback đã gỡ, luồng nền đã
        // join, bản sao của hàm đã thả trước guard) để hàng đợi đóng
        // và luồng writer kết thúc.
        drop(self.writer.take());
        if let Some(handle) = self.writer_handle.take() {
            let _ = handle.join();
        }
    }
}

fn write_packet(writer: &Arc<SessionWriter>, packet: &AgentPacket) -> Result<(), String> {
    writer.write_packet(packet)
}

/// Callback cho bong bóng/panel: gửi StudentEvent qua writer của phiên này.
fn event_sender(writer: &Arc<SessionWriter>) -> classroom_ui::EventSender {
    let writer = Arc::clone(writer);
    Arc::new(move |kind: u8, text: String| {
        let (kind, text) = classroom_ui::validate_student_event(kind, &text)?;
        // Giáo viên chưa mở/đã đóng chat thì agent từ chối gửi tin nhắn,
        // kể cả khi panel cũ còn mở trên máy học sinh. Giơ tay luôn được.
        classroom_ui::ensure_can_send_event(kind)?;
        write_packet(&writer, &AgentPacket::StudentEvent { kind, text })
    })
}

/// Callback điểm danh: chỉ Ok khi StudentCheckIn đã vào hàng đợi ghi thành
/// công — cửa sổ điểm danh dựa vào đó để quyết định đóng hay giữ lại.
fn submit_checkin(
    writer: &Arc<SessionWriter>,
    shared: &Arc<Mutex<SharedSessionState>>,
    shared_rules: &Arc<SharedRulesState>,
) -> classroom_ui::SubmitCheckIn {
    let writer = Arc::clone(writer);
    let shared = Arc::clone(shared);
    let shared_rules = Arc::clone(shared_rules);
    Arc::new(move |student_name: String, class_name: String| {
        // Chờ hàng đợi ghi có hạn: cửa sổ điểm danh chỉ đóng khi gói đã
        // thật vào hàng đợi gửi, không tự tắt vì hàng đợi đầy nhất thời.
        writer.write_packet_blocking(
            &AgentPacket::StudentCheckIn {
                student_name: student_name.clone(),
                class_name: class_name.clone(),
            },
            Duration::from_secs(10),
        )?;
        if let Ok(mut st) = shared.lock() {
            st.student_name = format!("{student_name} ({class_name})");
            st.window_title = format!("{} — {}", st.active_app, st.student_name);
            shared_rules.set_student_name(&st.student_name);
        }
        Ok(())
    })
}

fn send_heartbeat(
    writer: &Arc<SessionWriter>,
    active_app: &str,
    window_title: &str,
    locked: bool,
    running_apps: &[String],
    use_real_metrics: bool,
) -> Result<(), String> {
    send_heartbeat_classified(writer, active_app, window_title, locked, running_apps, use_real_metrics)
        .map_err(WriteQueueError::into_string)
}

fn send_heartbeat_classified(
    writer: &Arc<SessionWriter>,
    active_app: &str,
    window_title: &str,
    locked: bool,
    running_apps: &[String],
    use_real_metrics: bool,
) -> Result<(), WriteQueueError> {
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
    writer.write_packet_classified(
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
    send_screen_jpeg_classified(writer, active_app, locked, stream_cfg, use_real_capture)
        .map_err(WriteQueueError::into_string)
}

fn send_screen_jpeg_classified(
    writer: &Arc<SessionWriter>,
    active_app: &str,
    locked: bool,
    stream_cfg: &StreamConfig,
    use_real_capture: bool,
) -> Result<usize, WriteQueueError> {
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
    writer.write_packet_classified(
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
    let hello_student_name = student_name.chars().take(128).collect::<String>();
    let mac_address = if !mac_address.is_empty()
        && mac_address.len() <= 32
        && mac_address.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'-' | b'.'))
    {
        mac_address.to_string()
    } else {
        "00:00:00:00:00:00".to_string()
    };
    let hello = AgentPacket::Hello {
        machine_id: machine_id.to_string(),
        hostname,
        student_name: hello_student_name,
        mac_address,
        proof: agent_proof(room_secret, &agent_nonce, &server_nonce, machine_id),
        agent_nonce: agent_nonce.clone(),
    };
    // Quảng bá khả năng (hiểu checks của DeleteCollectedFiles) để
    // teacher mới gửi gói xóa kèm kiểm chứng size/SHA-256; teacher cũ
    // bỏ qua 4 byte cuối, proof giữ nguyên công thức cũ.
    let hello_frame = encode_hello_with_capabilities(&hello, AGENT_CAPABILITIES_CURRENT)
        .ok_or_else(|| "Không mã hóa được gói Hello kèm cờ khả năng".to_string())?;
    write_frame(&mut read_stream, &hello_frame)?;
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
            if let Some(callback) = &options.on_authenticated {
                callback(server_addr);
            }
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
    let mut cleanup_guard = SessionCleanupGuard::new(options.execute_os_actions);
    cleanup_guard.read_stream = read_stream.try_clone().ok();
    let (writer, writer_handle) = spawn_writer(write_stream, session);
    cleanup_guard.writer = Some(Arc::clone(&writer));
    cleanup_guard.writer_handle = Some(writer_handle);
    read_stream
        .set_read_timeout(Some(SESSION_READ_DEADLINE))
        .map_err(|e| format!("Không đặt được read timeout phiên: {e}"))?;

    // 2. Initialize real student paths (`Desktop`, `Desktop\BaiTap`, `Desktop\NopBai`, `Archive`).
    let paths = StudentPaths::resolve(options.workdir_override.as_deref());
    for dir in [&paths.desktop, &paths.baitap, &paths.nopbai, &paths.archive] {
        let _ = fs::create_dir_all(dir);
    }

    // Khóa USB đã lưu bền vững: áp lại ngay khi kết nối (agent khởi động
    // lại/học sinh khác đăng nhập có HKCU khác). Trạng thái thật được gửi
    // về máy giáo viên sau Heartbeat/ảnh đầu tiên ở dưới.
    let usb_state_path = usb_lock::usb_state_path(options.workdir_override.as_deref());
    if let Some(outcome) = usb_lock::reapply_saved_usb_lock(
        &usb_state_path,
        options.execute_os_actions,
    ) {
        push_log(
            &mut log_lines,
            format!(
                "Áp lại khóa USB đã lưu{}: {}",
                if outcome.ok { "" } else { " LỖI" },
                outcome.summary
            ),
        );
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
    cleanup_guard.screen_lock = Some(Arc::clone(&screen_lock));
    // Process-wide rules state (default locks ON): desired/applied rules,
    // SafeGuard scanner, forgiven bookkeeping (C7) and queued violations
    // all survive reconnects; the worker also starts enforcement from
    // this same state before any teacher connection exists.
    let shared_rules = options
        .shared_rules
        .clone()
        .unwrap_or_else(SharedRulesState::new);
    shared_rules.set_student_name(student_name);
    if !options.always_on_safeguard {
        push_log(
            &mut log_lines,
            "always_on_safeguard=false trong cấu hình cũ bị bỏ qua: khóa mặc định luôn bật, chỉ giáo viên tắt được qua SetRules."
                .to_string(),
        );
    }
    // Default locks apply immediately on connect, without waiting for a
    // teacher SetRules packet and without asking the student: SafeGuard
    // scanner (real OS mode) + desired browser lock policy/firewall for
    // the now-known teacher subnet. The automatic path never kills an
    // already-open browser (unsaved work); see reconcile_browser_lock.
    let background_scanner_running = if options.execute_os_actions {
        start_always_on_safeguard(
            &shared_rules,
            Arc::clone(&screen_lock),
            machine_id.to_string(),
            options.auto_lock_on_violation,
        )
    } else {
        shared_rules.safeguard_running()
    };
    {
        let desired = shared_rules.desired_rules();
        let (ok, detail) = shared_rules.reconcile_desired_browser_lock(
            &derived_subnet,
            options.execute_os_actions,
            false,
        );
        push_log(
            &mut log_lines,
            format!(
                "Khóa mặc định khi kết nối{}: internet_lock={}, app_lock={}, sensitive_keywords={}, coccoc_lock={} (mong muốn); scanner SafeGuard chạy={}; trình duyệt: {detail}",
                if ok { "" } else { " LỖI" },
                on_off(desired.internet_lock),
                on_off(desired.app_lock),
                on_off(desired.sensitive_keywords),
                on_off(desired.coccoc_lock),
                background_scanner_running,
            ),
        );
    }
    let forgive_recent: Arc<dyn Fn() + Send + Sync> = {
        let shared_rules = Arc::clone(&shared_rules);
        Arc::new(move || shared_rules.forgive_recent())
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
    // Trạng thái khóa USB thật (đọc lại registry trên Windows) để lưới máy
    // giáo viên hiện đúng ngay khi máy kết nối, không chờ lệnh khóa/mở.
    {
        let (usb_locked, usb_error) =
            usb_lock::current_status(&usb_state_path, options.execute_os_actions);
        write_packet(
            &writer,
            &AgentPacket::UsbLockStatus {
                locked: usb_locked,
                error: usb_error,
            },
        )?;
    }
    // Report SafeGuard findings queued while no teacher was connected.
    for violation in shared_rules.drain_queued_violations() {
        write_packet(
            &writer,
            &AgentPacket::SafetyViolation {
                category_code: violation.category_code,
                matched_rule: violation.matched_rule,
                detail: violation.detail,
                auto_locked: violation.auto_locked,
            },
        )?;
    }

    // 6. Optional background streaming thread. SafeGuard itself is NOT
    // here anymore: the process-wide Always-On scanner (started at agent
    // startup / above on connect) enforces app_lock + sensitive_keywords
    // independently of this session; this thread only refreshes the
    // visible-app list, forwards queued violations and streams.
    let stop_bg = Arc::new(AtomicBool::new(false));
    let bg_handle = if options.enable_background_loop && max_commands.is_none() {
        let stop_flag = Arc::clone(&stop_bg);
        let bg_writer = Arc::clone(&writer);
        let bg_shared = Arc::clone(&shared);
        let bg_rules = Arc::clone(&shared_rules);
        let bg_lock = Arc::clone(&screen_lock);
        let execute_os = options.execute_os_actions;

        thread::Builder::new()
            .name("qlpm-agent-bg".to_string())
            .spawn(move || {
                let mut last_refresh = Instant::now() - Duration::from_secs(5);
                let mut last_stream = Instant::now();

                while !stop_flag.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(200));
                    if stop_flag.load(Ordering::SeqCst) {
                        break;
                    }

                    if execute_os && last_refresh.elapsed() >= Duration::from_millis(1200) {
                        last_refresh = Instant::now();
                        let procs = win_os::enumerate_live_processes();
                        if !procs.is_empty() {
                            let visible_apps = extract_visible_app_names(&procs);
                            let foreground = win_os::get_foreground_app();
                            if let Ok(mut st) = bg_shared.lock() {
                                st.running_apps = visible_apps;
                                if let Some((exe, title)) = &foreground {
                                    st.active_app = exe.clone();
                                    st.window_title = title.clone();
                                }
                            }
                        }
                        // Forward SafeGuard findings as they are queued.
                        // Hàng đợi ghi đầy (đang thu >64 tệp) thì đưa
                        // cảnh báo chưa gửi trở lại hàng đợi, không mất
                        // và không giết luồng nền.
                        let mut pending = bg_rules.drain_queued_violations().into_iter();
                        while let Some(violation) = pending.next() {
                            match bg_writer.write_packet_classified(
                                &AgentPacket::SafetyViolation {
                                    category_code: violation.category_code,
                                    matched_rule: violation.matched_rule.clone(),
                                    detail: violation.detail.clone(),
                                    auto_locked: violation.auto_locked,
                                },
                            ) {
                                Ok(()) => {}
                                Err(WriteQueueError::Full) => {
                                    let mut rest = vec![violation];
                                    rest.extend(pending);
                                    bg_rules.requeue_violations(rest);
                                    break;
                                }
                                Err(WriteQueueError::Closed(_)) => break,
                            }
                        }
                    }

                    // Periodic JPEG screen stream + Heartbeat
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
                        // Hàng đợi đầy tạm thời (thu >64 tệp đang chiếm
                        // 64 khung): bỏ qua nhịp này, nhịp sau gửi tiếp
                        // heartbeat/ảnh. Chỉ dừng luồng nền khi hàng đợi
                        // đã đóng thật (phiên mất).
                        match send_heartbeat_classified(
                            &bg_writer,
                            &app,
                            &title,
                            locked_now,
                            &apps,
                            execute_os,
                        ) {
                            Ok(()) => {}
                            Err(WriteQueueError::Full) => continue,
                            Err(WriteQueueError::Closed(_)) => break,
                        }
                        match send_screen_jpeg_classified(
                            &bg_writer,
                            &app,
                            locked_now,
                            &cfg,
                            execute_os,
                        ) {
                            Ok(_) | Err(WriteQueueError::Full) => {}
                            Err(WriteQueueError::Closed(_)) => break,
                        }
                    }
                }
            })
            .ok()
    } else {
        None
    };

    cleanup_guard.stop_bg = Some(Arc::clone(&stop_bg));
    cleanup_guard.bg_handle = bg_handle;

    // 7. Command loop: every frame is opened (authenticated + decrypted);
    //    a 30 s silence, EOF, or an unauthentic frame ends the session and
    //    the worker returns to discovery with backoff (C12).
    let mut commands_handled = 0usize;
    // Desired + applied rules live in the process-wide shared state; the
    // default browser lock was already reconciled above on connect, so a
    // teacher packet only performs a real OS transition when it actually
    // changes the effective scope (or retries a failed default apply).
    let mut browser_lock_subnet = derived_subnet.clone();

    'command_loop: loop {
        if let Some(limit) = max_commands {
            if commands_handled >= limit {
                break;
            }
        }
        // Forward SafeGuard findings queued since the last packet (the
        // background thread also drains these in live sessions).
        for violation in shared_rules.drain_queued_violations() {
            write_packet(
                &writer,
                &AgentPacket::SafetyViolation {
                    category_code: violation.category_code,
                    matched_rule: violation.matched_rule,
                    detail: violation.detail,
                    auto_locked: violation.auto_locked,
                },
            )?;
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
                // Điểm danh native Win32 (classroom_ui), không PowerShell,
                // không chặn command loop. Giáo viên chủ động yêu cầu nên
                // cửa sổ hiện cả khi màn hình đang khóa (timer đưa lên trước).
                let (ok, summary) = match classroom_ui::request_checkin(
                    &prompt,
                    submit_checkin(&writer, &shared, &shared_rules),
                    event_sender(&writer),
                    options.execute_os_actions,
                ) {
                    Ok(summary) => (true, summary),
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
                push_log(&mut log_lines, format!("[#{request_id}] RequestCheckIn -> {summary}"));
                commands_handled += 1;
            }

            TeacherPacket::CancelCheckIn { request_id } => {
                let (ok, summary) = match classroom_ui::cancel_checkin(options.execute_os_actions)
                {
                    Ok(summary) => (true, summary),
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
                push_log(&mut log_lines, format!("[#{request_id}] CancelCheckIn -> {summary}"));
                commands_handled += 1;
            }

            TeacherPacket::RemoteInput {
                request_id,
                kind,
                x,
                y,
                button,
                wheel,
                key_code,
                modifiers,
                text,
            } => {
                // Move không ack (request_id=0) để tránh ngập; down/up/wheel/
                // key/text ack khi có request_id. Đang khóa màn hình: từ chối
                // mọi thao tác, ack nêu rõ lý do (move chỉ ghi log).
                let (ok, summary) =
                    match remote_input::plan_remote_input(
                        kind, x, y, button, wheel, key_code, modifiers, &text,
                    ) {
                        Err(err) => (false, err),
                        Ok(plan) => {
                            // Xét desired HOẶC actual, chụp một lần:
                            // SafeGuard/giáo viên vừa khóa (desired
                            // bật đồng bộ) mà overlay chưa kịp hiện
                            // (is_locked còn false) thì gói này vẫn
                            // phải bị từ chối, không chui qua
                            // SendInput xuống ứng dụng bên dưới.
                            let screen_locked = remote_input::screen_locked_for_remote(
                                screen_lock.desired_locked(),
                                screen_lock.is_locked(),
                            );
                            if screen_locked || options.execute_os_actions {
                                match remote_input::execute_remote_input_checked(&plan, || {
                                    remote_input::screen_locked_for_remote(
                                        screen_lock.desired_locked(),
                                        screen_lock.is_locked(),
                                    )
                                }) {
                                    Ok(summary) => (true, summary),
                                    Err(err) => (false, err),
                                }
                            } else {
                                (true, format!("{} (chế độ mô phỏng)", plan.summary()))
                            }
                        }
                    };
                if remote_input::ack_needed(kind, request_id) {
                    write_packet(
                        &writer,
                        &AgentPacket::ActionAck {
                            request_id,
                            ok,
                            summary: summary.clone(),
                        },
                    )?;
                }
                push_log(
                    &mut log_lines,
                    format!("[#{request_id}] RemoteInput kind={kind} ok={ok} -> {summary}"),
                );
                commands_handled += 1;
            }

            TeacherPacket::SetBubble {
                request_id,
                enabled,
                locked,
                machine_number,
                chat_enabled,
            } => {
                let (ok, summary) = match classroom_ui::set_bubble(
                    enabled,
                    locked,
                    &machine_number,
                    chat_enabled,
                    event_sender(&writer),
                    options.execute_os_actions,
                ) {
                    Ok(summary) => (true, summary),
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
                push_log(&mut log_lines, format!("[#{request_id}] SetBubble -> {summary}"));
                commands_handled += 1;
            }

            TeacherPacket::ShowMessage {
                request_id,
                title,
                text,
            } => {
                let (ok, summary) = match classroom_ui::show_message(
                    &title,
                    &text,
                    event_sender(&writer),
                    options.execute_os_actions,
                ) {
                    Ok(summary) => (true, summary),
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
                push_log(&mut log_lines, format!("[#{request_id}] ShowMessage -> {summary}"));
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
                let candidates: Vec<actions::CloseCandidate> =
                    if options.execute_os_actions {
                        let live = win_os::enumerate_live_processes();
                        if live.is_empty() {
                            shared
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .running_apps
                                .iter()
                                .map(|name| actions::CloseCandidate {
                                    pid: None,
                                    exe_name: name.clone(),
                                    exe_path: String::new(),
                                })
                                .collect()
                        } else {
                            live.into_iter()
                                .filter(|p| !p.window_title.trim().is_empty())
                                .map(|p| actions::CloseCandidate {
                                    pid: Some(p.pid),
                                    exe_name: p.exe_name,
                                    exe_path: p.exe_path,
                                })
                                .collect()
                        }
                    } else {
                        shared
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .running_apps
                            .iter()
                            .map(|name| actions::CloseCandidate {
                                pid: None,
                                exe_name: name.clone(),
                                exe_path: String::new(),
                            })
                            .collect()
                    };

                let plan = actions::plan_close_all_student_apps_at(
                    &candidates,
                    &extra_preserve,
                    force,
                );
                let closed_count = plan.processes_to_close.len();

                let mut close_failures: Vec<String> = Vec::new();
                if options.execute_os_actions {
                    for cmd in &plan.commands {
                        // Phòng thủ tầng thực thi: không bao giờ chạy
                        // lệnh chạm own PID / tên exe đang chạy, kể cả
                        // khi kế hoạch có lỗi.
                        if actions::command_targets_own_process(
                            cmd,
                            Some(std::process::id()),
                            actions::own_exe_name().as_deref(),
                        ) {
                            close_failures.push(
                                "đã chặn một lệnh đóng chạm chính MayTram đang chạy"
                                    .to_string(),
                            );
                            continue;
                        }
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
                open_mode,
                open_subdir,
            } => {
                // Bảo đảm Desktop\BaiTap + Desktop\NopBai tồn tại, kiểm
                // tra thư mục đích không thoát gốc cho phép qua
                // symlink/junction, rồi lưu tệp (thư mục con lồng nhau
                // khi gửi cả thư mục). Sau khi lưu, theo open_mode của
                // giáo viên: none = chỉ lưu lặng lẽ; folder = mở thư mục
                // chứa chọn sẵn tệp (gói cuối của gửi thư mục mở thư mục
                // gốc trong open_subdir); file = mở chính tệp bằng ứng
                // dụng mặc định. Lỗi mở ghi vào ack, không coi gửi thất
                // bại khi tệp đã lưu. Ack ghi đường dẫn đầy đủ.
                let res = win_os::ensure_student_folders(&paths).and_then(|()| {
                    let dest_dir = resolve_student_folder(&paths, &dest_subdir)?;
                    let root = student_folder_root(&paths, &dest_subdir);
                    actions::ensure_dir_under(&root, &dest_dir)?;
                    actions::receive_teacher_file(&dest_dir, &filename, &data)
                });
                match res {
                    Ok(saved_path) => {
                        let mut notes: Vec<String> = Vec::new();
                        // Gói cuối của một lần gửi cả thư mục: open_subdir
                        // trỏ thư mục gốc đã gửi, khác thư mục chứa tệp cuối.
                        let folder_root = if open_subdir.trim().is_empty() {
                            None
                        } else {
                            Some(open_subdir.trim().to_string())
                        };
                        if options.execute_os_actions {
                            win_os::notify_explorer_changed(&paths.desktop);
                            win_os::notify_explorer_changed(&paths.baitap);
                            win_os::notify_explorer_changed(&paths.nopbai);
                            win_os::notify_explorer_changed(&saved_path);
                            if open_mode == PUSH_OPEN_NONE {
                                notes.push("chỉ lưu, không mở".to_string());
                            } else if screen_lock.is_locked() {
                                notes.push(
                                    "màn hình đang khóa nên chưa mở thư mục/tệp và chưa hiện thông báo"
                                        .to_string(),
                                );
                            } else {
                                let mut opened_file = false;
                                match open_mode {
                                    PUSH_OPEN_FILE => {
                                        match win_os::open_file_default(&saved_path) {
                                            Ok(msg) => {
                                                opened_file = true;
                                                notes.push(msg);
                                            }
                                            Err(err) => notes.push(err),
                                        }
                                    }
                                    PUSH_OPEN_FOLDER => {
                                        let open_res = match &folder_root {
                                            Some(sub) => resolve_student_folder(&paths, sub)
                                                .and_then(|dir| {
                                                    let root =
                                                        student_folder_root(&paths, sub);
                                                    actions::ensure_dir_under(&root, &dir)?;
                                                    win_os::open_folder(&dir)
                                                }),
                                            None => {
                                                win_os::open_folder_select_file(&saved_path)
                                            }
                                        };
                                        match open_res {
                                            Ok(msg) => notes.push(msg),
                                            Err(err) => notes.push(err),
                                        }
                                    }
                                    _ => {}
                                }
                                // Thông báo cho học sinh, trừ khi tệp đã mở
                                // thẳng bằng ứng dụng mặc định (hộp thông
                                // báo sẽ che ứng dụng vừa mở). Mở tệp lỗi
                                // thì vẫn thông báo để học sinh biết tệp
                                // đã tới.
                                if !opened_file {
                                    let notice = match &folder_root {
                                        Some(sub) => {
                                            let root_name = sub
                                                .rsplit('/')
                                                .next()
                                                .unwrap_or(sub.as_str());
                                            format!(
                                                "Giáo viên vừa gửi thư mục '{}' vào Desktop\\BaiTap\\{}. Em mở thư mục để làm bài, làm xong đặt file vào Desktop\\NopBai ({}) để giáo viên thu bài.",
                                                root_name,
                                                root_name,
                                                paths.nopbai.display()
                                            )
                                        }
                                        None => format!(
                                            "Giáo viên vừa gửi tệp '{}' vào {}. Em mở tệp để làm bài, làm xong đặt file vào Desktop\\NopBai ({}) để giáo viên thu bài.",
                                            filename,
                                            saved_path.display(),
                                            paths.nopbai.display()
                                        ),
                                    };
                                    if let Err(err) = classroom_ui::show_message(
                                        "Bài tập mới từ giáo viên",
                                        &notice,
                                        event_sender(&writer),
                                        true,
                                    ) {
                                        notes.push(format!("chưa hiện được thông báo: {err}"));
                                    }
                                }
                            }
                        } else if open_mode == PUSH_OPEN_NONE {
                            notes.push("chỉ lưu, không mở".to_string());
                        }
                        let summary = format!(
                            "Đã nhận tệp '{}' ({} bytes) vào '{}'{}",
                            filename,
                            data.len(),
                            saved_path.display(),
                            if notes.is_empty() {
                                String::new()
                            } else {
                                format!("; {}", notes.join("; "))
                            }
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
                // Bảo đảm Desktop\NopBai (và BaiTap) tồn tại trước khi thu.
                let res = win_os::ensure_student_folders(&paths).and_then(|()| {
                    resolve_student_folder(&paths, &source_dir).and_then(|src_path| {
                        actions::collect_student_files(&src_path, max_bytes)
                            .map(|report| (src_path, report))
                    })
                });
                match res {
                    Ok((src_path, report)) if report.files.is_empty() => {
                        // 0 tệp: ack ok=false cảnh báo rõ, đồng thời nhắc học
                        // sinh đặt file vào Desktop\NopBai.
                        let is_nopbai = src_path == paths.nopbai;
                        let summary = if is_nopbai {
                            format!(
                                "Học sinh chưa đặt file vào Desktop\\NopBai (thư mục '{}' đang trống) — chưa thu được tệp nào",
                                src_path.display()
                            )
                        } else {
                            format!(
                                "Thư mục thu bài '{}' đang trống — chưa thu được tệp nào",
                                src_path.display()
                            )
                        };
                        if options.execute_os_actions && !screen_lock.is_locked() {
                            win_os::notify_explorer_changed(&paths.nopbai);
                            let notice = if is_nopbai {
                                format!(
                                    "Giáo viên đang thu bài nhưng thư mục Desktop\\NopBai ({}) đang trống.                                      Em đặt file bài làm vào thư mục đó rồi báo giáo viên thu lại nhé.",
                                    paths.nopbai.display()
                                )
                            } else {
                                format!(
                                    "Giáo viên đang thu bài nhưng thư mục {} đang trống.                                      Em đặt file bài làm vào đó rồi báo giáo viên thu lại nhé.",
                                    src_path.display()
                                )
                            };
                            let _ = classroom_ui::show_message(
                                "Giáo viên đang thu bài",
                                &notice,
                                event_sender(&writer),
                                true,
                            );
                        }
                        write_packet(
                            &writer,
                            &AgentPacket::ActionAck {
                                request_id,
                                ok: false,
                                summary: summary.clone(),
                            },
                        )?;
                        push_log(&mut log_lines, format!("[#{request_id}] CollectFiles EMPTY -> {summary}"));
                    }
                    Ok((src_path, mut report)) => {
                        report.files.sort_by(|a, b| a.0.cmp(&b.0));
                        let mut sent_files = 0usize;
                        let mut sent_bytes = 0u64;
                        let mut problems: Vec<String> = Vec::new();
                        if report.skipped_link_count > 0 {
                            problems.push(format!(
                                "bỏ qua {} liên kết/junction trong thư mục thu bài (không thu theo liên kết)",
                                report.skipped_link_count
                            ));
                        }

                        // Fail-closed: không canonicalize được gốc
                        // thu bài thì không gửi tệp nào, ack báo rõ.
                        let canon_src = match fs::canonicalize(&src_path) {
                            Ok(canon) => Some(canon),
                            Err(e) => {
                                problems.push(format!(
                                    "không xác định được thư mục thu bài '{}' nên không thu tệp nào (fail-closed): {e}",
                                    src_path.display()
                                ));
                                None
                            }
                        };
                        let mut send_failed = false;
                        for (file_path, sz) in &report.files {
                            let relative_path = file_path
                                .strip_prefix(&src_path)
                                .unwrap_or(file_path.as_path())
                                .to_string_lossy()
                                .replace('\\', "/");
                            // Tệp quá lớn cho một khung TCP: bỏ qua tệp đó,
                            // báo rõ trong ack, phiên vẫn sống để thu các
                            // tệp còn lại (trước đây writer chết, đứt socket).
                            if *sz > MAX_COLLECT_FILE_BYTES {
                                problems.push(format!(
                                    "tệp '{relative_path}' quá lớn ({sz} bytes, giới hạn gửi {MAX_COLLECT_FILE_BYTES} bytes/tệp) nên chưa thu được"
                                ));
                                continue;
                            }
                            // Đọc có kiểm chứng: canonicalize/identity
                            // lỗi, tệp tráo thành liên kết ra ngoài
                            // giữa quét và đọc đều là fail-closed,
                            // không gửi tệp đó.
                            let read_res = match &canon_src {
                                Some(canon_root) => {
                                    actions::read_collected_file_under_root(
                                        canon_root,
                                        file_path,
                                        MAX_COLLECT_FILE_BYTES,
                                    )
                                }
                                None => Err(
                                    "không xác định được thư mục thu bài nên không thu (fail-closed)"
                                        .to_string(),
                                ),
                            };
                            match read_res {
                                Ok(bytes) => {
                                    if bytes.len() as u64 > MAX_COLLECT_FILE_BYTES {
                                        problems.push(format!(
                                            "tệp '{relative_path}' quá lớn ({} bytes, giới hạn gửi {MAX_COLLECT_FILE_BYTES} bytes/tệp) nên chưa thu được",
                                            bytes.len()
                                        ));
                                        continue;
                                    }
                                    let byte_len = bytes.len() as u64;
                                    // Backpressure: >64 tệp chờ hàng đợi
                                    // thay vì try_send lỗi làm rớt phiên.
                                    // Chỉ đếm sau khi gói đã vào hàng đợi;
                                    // gửi lỗi thì dừng thu, báo trong ack
                                    // thay vì `?` giết cả phiên.
                                    match write_packet_blocking(
                                        &writer,
                                        &AgentPacket::FileCollected {
                                            request_id,
                                            relative_path: relative_path.clone(),
                                            data: bytes,
                                        },
                                    ) {
                                        Ok(()) => {
                                            sent_bytes =
                                                sent_bytes.saturating_add(byte_len);
                                            sent_files += 1;
                                        }
                                        Err(e) => {
                                            problems.push(format!(
                                                "không gửi được tệp thu bài '{relative_path}': {e}"
                                            ));
                                            send_failed = true;
                                            break;
                                        }
                                    }
                                }
                                Err(e) => {
                                    problems.push(format!(
                                        "chưa thu được tệp '{relative_path}': {e}"
                                    ));
                                }
                            }
                        }

                        let collect_ok =
                            !report.truncated_by_500mb_cap && problems.is_empty();
                        let mut summary = format!(
                            "Đã thu {} tệp ({} bytes) từ '{}'{}",
                            sent_files,
                            sent_bytes,
                            src_path.display(),
                            if report.truncated_by_500mb_cap {
                                " (một số tệp bị bỏ qua do vượt giới hạn dung lượng thu bài)"
                            } else {
                                ""
                            }
                        );
                        if !problems.is_empty() {
                            summary.push_str(&format!(
                                "; chưa thu đủ: {}",
                                problems
                                    .iter()
                                    .take(5)
                                    .cloned()
                                    .collect::<Vec<_>>()
                                    .join("; ")
                            ));
                            if problems.len() > 5 {
                                summary.push_str(&format!(
                                    "; và {} vấn đề nữa",
                                    problems.len() - 5
                                ));
                            }
                        }
                        // Thu thiếu (vượt giới hạn/tệp quá lớn/lỗi đọc) là
                        // thất bại một phần (ok=false): máy giáo viên
                        // không được coi là đã nhận đủ bài, nhất là
                        // không xóa bài trên máy học sinh ở chế độ kiểm tra.
                        if send_failed {
                            // Hàng đợi vừa đầy/đóng: ack thử một lần,
                            // không chờ thêm COLLECT_SEND_TIMEOUT nữa.
                            let _ = write_packet(
                                &writer,
                                &AgentPacket::ActionAck {
                                    request_id,
                                    ok: collect_ok,
                                    summary: summary.clone(),
                                },
                            );
                        } else {
                            write_packet_blocking(
                                &writer,
                                &AgentPacket::ActionAck {
                                    request_id,
                                    ok: collect_ok,
                                    summary: summary.clone(),
                                },
                            )?;
                        }
                        push_log(&mut log_lines, format!("[#{request_id}] CollectFiles{} -> {summary}", if collect_ok { "" } else { " PARTIAL" }));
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
                browser_lock_subnet = subnet.clone();
                // Legacy packet only changes Internet lock. Preserve the
                // desired Cốc Cốc state (default ON, or whatever the
                // teacher last set via SetRules), so disabling Internet
                // downgrades to Cốc Cốc-only instead of silently removing
                // it, and a failed default Cốc Cốc apply is retried here.
                // Desired state is stored before reconciling so a failure
                // is retried by the next packet; the ACK reports it for real.
                let preserve_coccoc = shared_rules.desired_rules().coccoc_lock;
                shared_rules.set_desired_internet_lock(enabled);
                let (ok, detail) = shared_rules.reconcile_desired_browser_lock(
                    &subnet,
                    options.execute_os_actions,
                    true,
                );
                let summary = if ok {
                    format!(
                        "HardInternetLock(enabled={enabled}, subnet={subnet}): {detail} coccoc_lock đã áp dụng={} (được giữ nguyên).",
                        on_off(preserve_coccoc)
                    )
                } else {
                    format!(
                        "HardInternetLock(enabled={enabled}, subnet={subnet}) thất bại: {detail} coccoc_lock mong muốn={}.",
                        on_off(preserve_coccoc)
                    )
                };
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    &mut log_lines,
                    format!(
                        "[#{request_id}] SetHardInternetLock{} -> {summary}",
                        if ok { "" } else { " FAILED" }
                    ),
                );
                commands_handled += 1;
            }

            TeacherPacket::SetRules {
                request_id,
                internet_lock,
                app_lock,
                sensitive_keywords,
                coccoc_lock,
            } => {
                let rules = ClassroomRules {
                    internet_lock,
                    app_lock,
                    sensitive_keywords,
                    coccoc_lock,
                };
                // Store desired state first: the Always-On scanner picks
                // up app_lock/sensitive_keywords on its next scan even if
                // the browser firewall/policy transition below fails.
                // Turning a rule off here is the ONLY off-switch for the
                // default locks; turning it back on applies immediately
                // (explicit teacher transition closes the browser), with
                // no confirmation asked on the student machine.
                shared_rules.set_desired_rules(rules);
                let (browser_ok, browser_detail) = shared_rules
                    .reconcile_desired_browser_lock(
                        &browser_lock_subnet,
                        options.execute_os_actions,
                        true,
                    );
                let (ok, summary) = set_rules_ack_summary(
                    rules,
                    shared_rules.applied_browser_lock(),
                    &browser_detail,
                    browser_ok,
                    options.always_on_safeguard,
                    shared_rules.safeguard_running(),
                    options.execute_os_actions,
                );
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    &mut log_lines,
                    format!(
                        "[#{request_id}] SetRules{} -> {summary}",
                        if ok { "" } else { " FAILED" }
                    ),
                );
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

            TeacherPacket::SetUsbLock { request_id, locked } => {
                // Khóa/mở USB thật: ghi policy + sao lưu + đọc lại kiểm
                // chứng trong usb_lock; lỗi/thiếu quyền ack ok=false kèm
                // lý do thật, trạng thái gửi về là trạng thái đã kiểm chứng.
                let outcome = usb_lock::apply_usb_lock(
                    &usb_state_path,
                    locked,
                    options.execute_os_actions,
                );
                write_packet(
                    &writer,
                    &AgentPacket::UsbLockStatus {
                        locked: outcome.locked,
                        error: outcome.error.clone(),
                    },
                )?;
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok: outcome.ok,
                        summary: outcome.summary.clone(),
                    },
                )?;
                push_log(
                    &mut log_lines,
                    format!(
                        "[#{request_id}] SetUsbLock(locked={locked}){} -> {}",
                        if outcome.ok { "" } else { " FAILED" },
                        outcome.summary
                    ),
                );
                commands_handled += 1;
            }

            TeacherPacket::DeleteCollectedFiles {
                request_id,
                source_dir,
                relative_paths,
                checks,
            } => {
                // Pha 2 chế độ kiểm tra: máy giáo viên chỉ gửi gói này sau
                // khi đã lưu + kiểm chứng đủ bài thu. Agent vẫn tự chặn:
                // chỉ xóa trong Desktop\NopBai, đúng danh sách đã liệt kê.
                let (ok, summary) = if !source_dir.trim().eq_ignore_ascii_case("NopBai") {
                    (
                        false,
                        format!(
                            "Chế độ kiểm tra: từ chối xóa vì thư mục nguồn '{source_dir}' không phải Desktop\\NopBai; chưa xóa tệp nào"
                        ),
                    )
                } else {
                    match win_os::ensure_student_folders(&paths) {
                        Ok(()) => {
                            let report = actions::delete_collected_files(
                                &paths.nopbai,
                                &relative_paths,
                                &checks,
                            );
                            let total = relative_paths.len();
                            let mut summary = format!(
                                "Chế độ kiểm tra: đã xóa {}/{} tệp đã thu trong Desktop\\NopBai ('{}')",
                                report.deleted.len(),
                                total,
                                paths.nopbai.display()
                            );
                            if !report.failed.is_empty() {
                                let details: Vec<String> = report
                                    .failed
                                    .iter()
                                    .take(5)
                                    .map(|(p, why)| format!("'{p}': {why}"))
                                    .collect();
                                summary.push_str(&format!(
                                    "; chưa xóa được {} tệp: {}",
                                    report.failed.len(),
                                    details.join("; ")
                                ));
                            }
                            (report.failed.is_empty(), summary)
                        }
                        Err(err) => (
                            false,
                            format!(
                                "Chế độ kiểm tra: không mở được Desktop\\NopBai để xóa bài đã thu: {err}; chưa xóa tệp nào"
                            ),
                        ),
                    }
                };
                write_packet(
                    &writer,
                    &AgentPacket::ActionAck {
                        request_id,
                        ok,
                        summary: summary.clone(),
                    },
                )?;
                push_log(
                    &mut log_lines,
                    format!(
                        "[#{request_id}] DeleteCollectedFiles{} -> {summary}",
                        if ok { "" } else { " FAILED" }
                    ),
                );
                commands_handled += 1;
            }
        }
    }

    // Dọn phiên qua RAII guard (cùng đường với mọi lỗi `?` ở trên):
    // thả bản sao writer của hàm trước để guard join được luồng writer.
    drop(writer);
    drop(cleanup_guard);

    Ok(AgentSessionResult {
        commands_handled,
        log_lines,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// `classroom_ui` state (check-in window, bubble, chat toggle) is a
    /// process-wide global, and every finished agent session resets it via
    /// `clear_session_callbacks`. Session e2e tests therefore must not run
    /// in parallel: a neighbouring test ending its session between two
    /// packets would clear check-in/chat state mid-assertion (timing
    /// dependent, far more likely on a multi-core Windows CI runner than
    /// on a dev box). Serialize the session tests; assertions unchanged.
    static SESSION_TEST_LOCK: Mutex<()> = Mutex::new(());

    fn session_test_guard() -> std::sync::MutexGuard<'static, ()> {
        SESSION_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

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
            let hello_raw = read_frame(&mut conn).unwrap();
            assert_eq!(
                qlpm_common::wire::hello_capabilities(&hello_raw),
                AGENT_CAPABILITIES_CURRENT,
                "agent must advertise current capabilities in Hello"
            );
            let (machine_id, agent_nonce) = match AgentPacket::decode(&hello_raw).unwrap() {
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
        let _session_guard = session_test_guard();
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

            // Trạng thái khóa USB thật ban đầu (chưa khóa ở workdir mới).
            assert!(matches!(
                teacher.read(),
                AgentPacket::UsbLockStatus { locked: false, .. }
            ));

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
                open_mode: PUSH_OPEN_NONE,
                open_subdir: String::new(),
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

            // 15. SetUsbLock khóa rồi mở (dry-run: trạng thái bền vững +
            // gói UsbLockStatus trước ack).
            teacher.send(TeacherPacket::SetUsbLock {
                request_id: 15,
                locked: true,
            });
            assert!(matches!(
                teacher.read(),
                AgentPacket::UsbLockStatus { locked: true, .. }
            ));
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 15, ok: true, .. }
            ));

            // 16. DeleteCollectedFiles (pha 2 kiểm tra): xóa đúng tệp đã
            // thu, traversal bị từ chối nên ack ok=false một phần.
            teacher.send(TeacherPacket::DeleteCollectedFiles {
                request_id: 16,
                source_dir: "NopBai".to_string(),
                relative_paths: vec![
                    "bai_lam.py".to_string(),
                    "../Desktop/Word.lnk".to_string(),
                ],
                checks: vec![
                    (
                        b"print('xin chao')".len() as u64,
                        hex_encode(&qlpm_common::crypto::sha256(b"print('xin chao')")),
                    ),
                    (0, hex_encode(&qlpm_common::crypto::sha256(b""))),
                ],
            });
            match teacher.read() {
                AgentPacket::ActionAck {
                    request_id: 16,
                    ok: false,
                    summary,
                } => {
                    assert!(summary.contains("đã xóa 1/2 tệp"), "{summary}");
                }
                other => panic!("Expected DeleteCollectedFiles partial ack, got {other:?}"),
            }

            // 17. Mở khóa USB.
            teacher.send(TeacherPacket::SetUsbLock {
                request_id: 17,
                locked: false,
            });
            assert!(matches!(
                teacher.read(),
                AgentPacket::UsbLockStatus { locked: false, .. }
            ));
            assert!(matches!(
                teacher.read(),
                AgentPacket::ActionAck { request_id: 17, ok: true, .. }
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

        assert_eq!(result.commands_handled, 17);
        assert!(workdir.join("Desktop").join("Word.lnk").exists());
        assert!(
            !workdir.join("NopBai").join("bai_lam.py").exists(),
            "pha 2 kiểm tra phải xóa đúng tệp đã thu"
        );
        assert!(!workdir.join("Desktop").join("rac_game.txt").exists());
        assert!(workdir.join("Archive").join("rac_game.txt").exists());
        assert_eq!(
            fs::read(workdir.join("BaiTap").join("De_Thi.txt")).unwrap(),
            b"Cau 1: Lap trinh Rust"
        );

        let _ = fs::remove_dir_all(&workdir);
    }

    #[test]
    fn classroom_callbacks_and_new_teacher_packets_e2e() {
        let _session_guard = session_test_guard();
        // --- Callback điểm danh / StudentEvent qua writer (logic thuần) ---
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(8);
        let writer = Arc::new(SessionWriter {
            inner: Mutex::new(tx),
        });
        let shared = Arc::new(Mutex::new(SharedSessionState {
            active_app: "Desktop sạch".to_string(),
            window_title: String::new(),
            student_name: "Học sinh".to_string(),
            running_apps: vec![],
            stream_cfg: StreamConfig::default(),
        }));
        let submit = submit_checkin(&writer, &shared, &SharedRulesState::new());
        submit("Nguyễn Minh Anh".to_string(), "7A9".to_string()).unwrap();
        assert_eq!(
            AgentPacket::decode(&rx.recv().unwrap()).unwrap(),
            AgentPacket::StudentCheckIn {
                student_name: "Nguyễn Minh Anh".to_string(),
                class_name: "7A9".to_string(),
            }
        );
        assert_eq!(shared.lock().unwrap().student_name, "Nguyễn Minh Anh (7A9)");

        let send_event = event_sender(&writer);
        // Chat đang đóng (mặc định): tin nhắn bị agent từ chối, giơ tay được.
        classroom_ui::set_bubble(true, false, "07", false, event_sender(&writer), false)
            .unwrap();
        assert!(send_event(4, "Thầy ơi".to_string()).is_err());
        assert!(rx.try_recv().is_err(), "rejected message must not be sent");
        send_event(1, String::new()).unwrap();
        assert_eq!(
            AgentPacket::decode(&rx.recv().unwrap()).unwrap(),
            AgentPacket::StudentEvent { kind: 1, text: String::new() }
        );
        // Giáo viên mở chat: tin nhắn gửi được; đóng lại: khóa ngay.
        classroom_ui::set_bubble(true, false, "07", true, event_sender(&writer), false)
            .unwrap();
        send_event(4, "Thầy ơi, em chưa hiểu".to_string()).unwrap();
        assert!(matches!(
            AgentPacket::decode(&rx.recv().unwrap()).unwrap(),
            AgentPacket::StudentEvent { kind: 4, .. }
        ));
        classroom_ui::set_bubble(true, false, "07", false, event_sender(&writer), false)
            .unwrap();
        assert!(send_event(4, "nữa ạ".to_string()).is_err());
        classroom_ui::clear_session_callbacks(false);

        // --- Phiên thật với các gói mới ---
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let workdir = temp_session_dir("classroom_e2e");
        let teacher_workdir = workdir.clone();

        let server = thread::spawn(move || {
            let (conn, _) = listener.accept().unwrap();
            let mut teacher = StubTeacher::handshake(conn, true);
            assert!(matches!(teacher.read(), AgentPacket::Heartbeat { .. }));
            assert!(matches!(teacher.read(), AgentPacket::ScreenThumb { .. }));
            assert!(matches!(
                teacher.read(),
                AgentPacket::UsbLockStatus { locked: false, .. }
            ));

            let ack = |teacher: &mut StubTeacher, id: u64| match teacher.read() {
                AgentPacket::ActionAck { request_id, ok, summary } => {
                    assert_eq!(request_id, id);
                    (ok, summary)
                }
                other => panic!("Expected ActionAck #{id}, got {other:?}"),
            };

            // Điểm danh: mở, mở lại (refresh), hủy từ xa, hủy khi không mở.
            teacher.send(TeacherPacket::RequestCheckIn {
                request_id: 20,
                prompt: "Nhập họ tên và lớp".into(),
            });
            assert!(ack(&mut teacher, 20).0);
            teacher.send(TeacherPacket::RequestCheckIn {
                request_id: 21,
                prompt: "Nhập lại nhé".into(),
            });
            let (ok, summary) = ack(&mut teacher, 21);
            assert!(ok && summary.contains("đã mở sẵn"), "{summary}");
            teacher.send(TeacherPacket::CancelCheckIn { request_id: 22 });
            let (ok, summary) = ack(&mut teacher, 22);
            assert!(ok && summary.contains("Đã đóng"), "{summary}");
            teacher.send(TeacherPacket::CancelCheckIn { request_id: 23 });
            let (ok, summary) = ack(&mut teacher, 23);
            assert!(ok && summary.contains("Không có"), "{summary}");

            // Bong bóng số máy, chat đóng rồi mở rồi đóng; thông báo giáo viên.
            teacher.send(TeacherPacket::SetBubble {
                request_id: 24,
                enabled: true,
                locked: true,
                machine_number: "07".into(),
                chat_enabled: false,
            });
            let (ok, summary) = ack(&mut teacher, 24);
            assert!(ok && summary.contains("07") && summary.contains("chỉ giơ tay"), "{summary}");
            teacher.send(TeacherPacket::ShowMessage {
                request_id: 25,
                title: "Thầy thông báo".into(),
                text: "Cả lớp mở bài 3 nhé".into(),
            });
            assert!(ack(&mut teacher, 25).0);
            teacher.send(TeacherPacket::SetBubble {
                request_id: 26,
                enabled: true,
                locked: true,
                machine_number: "07".into(),
                chat_enabled: true,
            });
            let (ok, summary) = ack(&mut teacher, 26);
            assert!(ok && summary.contains("đã mở"), "{summary}");

            // RemoteInput: move không ack (ack tiếp theo phải là của down).
            teacher.send(TeacherPacket::RemoteInput {
                request_id: 0, kind: 1, x: 500, y: 500, button: 0,
                wheel: 0, key_code: 0, modifiers: 0, text: String::new(),
            });
            teacher.send(TeacherPacket::RemoteInput {
                request_id: 27, kind: 2, x: 500, y: 500, button: 0,
                wheel: 0, key_code: 0, modifiers: 0, text: String::new(),
            });
            assert!(ack(&mut teacher, 27).0);
            teacher.send(TeacherPacket::RemoteInput {
                request_id: 28, kind: 3, x: 500, y: 500, button: 0,
                wheel: 0, key_code: 0, modifiers: 0, text: String::new(),
            });
            assert!(ack(&mut teacher, 28).0);
            teacher.send(TeacherPacket::RemoteInput {
                request_id: 29, kind: 4, x: 500, y: 500, button: 0,
                wheel: -3, key_code: 0, modifiers: 0, text: String::new(),
            });
            assert!(ack(&mut teacher, 29).0);
            teacher.send(TeacherPacket::RemoteInput {
                request_id: 30, kind: 5, x: 0, y: 0, button: 0,
                wheel: 0, key_code: 0x0D, modifiers: 0, text: String::new(),
            });
            assert!(ack(&mut teacher, 30).0);
            teacher.send(TeacherPacket::RemoteInput {
                request_id: 31, kind: 7, x: 0, y: 0, button: 0,
                wheel: 0, key_code: 0, modifiers: 0, text: "Xin chào".into(),
            });
            assert!(ack(&mut teacher, 31).0);
            // key_code=0 không hợp lệ -> ack ok=false.
            teacher.send(TeacherPacket::RemoteInput {
                request_id: 32, kind: 5, x: 0, y: 0, button: 0,
                wheel: 0, key_code: 0, modifiers: 0, text: String::new(),
            });
            assert!(!ack(&mut teacher, 32).0);

            // Thu bài khi NopBai trống: ack ok=false cảnh báo rõ.
            teacher.send(TeacherPacket::CollectFiles {
                request_id: 33,
                source_dir: "NopBai".into(),
                max_bytes: 1024 * 1024,
            });
            let (ok, summary) = ack(&mut teacher, 33);
            assert!(!ok && summary.contains("chưa đặt file vào Desktop\\NopBai"), "{summary}");
            assert!(teacher_workdir.join("NopBai").is_dir());
            assert!(teacher_workdir.join("BaiTap").is_dir());

            // Gửi bài vào BaiTap, chỉ lưu không mở: ack đường dẫn đầy đủ
            // và ghi rõ không mở.
            teacher.send(TeacherPacket::PushFile {
                request_id: 34,
                dest_subdir: "BaiTap".into(),
                filename: "De_Bai.txt".into(),
                data: b"Lam bai 3".to_vec(),
                open_mode: PUSH_OPEN_NONE,
                open_subdir: String::new(),
            });
            let (ok, summary) = ack(&mut teacher, 34);
            assert!(ok && summary.contains("BaiTap") && summary.contains("De_Bai.txt"), "{summary}");
            assert!(summary.contains("chỉ lưu, không mở"), "{summary}");
            assert_eq!(
                fs::read(teacher_workdir.join("BaiTap").join("De_Bai.txt")).unwrap(),
                b"Lam bai 3"
            );

            // Gửi cả thư mục: tệp lồng thư mục con giữ cấu trúc dưới
            // BaiTap/<gốc>/...; gói cuối mở thư mục gốc (execute_os_actions
            // tắt trong test nên không mở thật, nhưng đường dẫn/ack đúng).
            teacher.send(TeacherPacket::PushFile {
                request_id: 340,
                dest_subdir: "BaiTap/BaiTapTin7/HinhAnh".into(),
                filename: "Hinh1.txt".into(),
                data: b"hinh".to_vec(),
                open_mode: PUSH_OPEN_NONE,
                open_subdir: String::new(),
            });
            assert!(ack(&mut teacher, 340).0);
            teacher.send(TeacherPacket::PushFile {
                request_id: 341,
                dest_subdir: "BaiTap/BaiTapTin7".into(),
                filename: "De.txt".into(),
                data: b"de".to_vec(),
                open_mode: PUSH_OPEN_FOLDER,
                open_subdir: "BaiTap/BaiTapTin7".into(),
            });
            let (ok, summary) = ack(&mut teacher, 341);
            assert!(ok && summary.contains("BaiTapTin7"), "{summary}");
            assert_eq!(
                fs::read(
                    teacher_workdir
                        .join("BaiTap")
                        .join("BaiTapTin7")
                        .join("HinhAnh")
                        .join("Hinh1.txt")
                )
                .unwrap(),
                b"hinh"
            );

            // Traversal trong dest_subdir bị chặn, không ghi ra ngoài.
            teacher.send(TeacherPacket::PushFile {
                request_id: 342,
                dest_subdir: "BaiTap/../NopBai".into(),
                filename: "evil.txt".into(),
                data: b"evil".to_vec(),
                open_mode: PUSH_OPEN_NONE,
                open_subdir: String::new(),
            });
            assert!(!ack(&mut teacher, 342).0);
            assert!(!teacher_workdir.join("NopBai").join("evil.txt").exists());

            // Học sinh đặt file vào NopBai rồi thu lại: ok, số tệp/dung lượng/nguồn.
            fs::write(teacher_workdir.join("NopBai").join("bai_lam.txt"), b"bai lam").unwrap();
            teacher.send(TeacherPacket::CollectFiles {
                request_id: 35,
                source_dir: "NopBai".into(),
                max_bytes: 1024 * 1024,
            });
            assert!(matches!(
                teacher.read(),
                AgentPacket::FileCollected { request_id: 35, .. }
            ));
            let (ok, summary) = ack(&mut teacher, 35);
            assert!(ok && summary.contains("1 tệp") && summary.contains("7 bytes")
                && summary.contains("NopBai"), "{summary}");

            // Khóa màn hình: RemoteInput bị từ chối kèm lý do; move không ack.
            teacher.send(TeacherPacket::SetScreenLock {
                request_id: 36,
                locked: true,
                message: "Nghe giảng".into(),
            });
            assert!(matches!(teacher.read(), AgentPacket::Heartbeat { locked: true, .. }));
            assert!(matches!(teacher.read(), AgentPacket::ScreenThumb { .. }));
            assert!(ack(&mut teacher, 36).0);
            teacher.send(TeacherPacket::RemoteInput {
                request_id: 0, kind: 1, x: 100, y: 100, button: 0,
                wheel: 0, key_code: 0, modifiers: 0, text: String::new(),
            });
            teacher.send(TeacherPacket::RemoteInput {
                request_id: 37, kind: 2, x: 100, y: 100, button: 0,
                wheel: 0, key_code: 0, modifiers: 0, text: String::new(),
            });
            let (ok, summary) = ack(&mut teacher, 37);
            assert!(!ok && summary.contains("đang bị khóa"), "{summary}");
            teacher.send(TeacherPacket::SetScreenLock {
                request_id: 38,
                locked: false,
                message: String::new(),
            });
            assert!(matches!(teacher.read(), AgentPacket::Heartbeat { locked: false, .. }));
            assert!(matches!(teacher.read(), AgentPacket::ScreenThumb { .. }));
            assert!(ack(&mut teacher, 38).0);

            drop(teacher);
        });

        let result = run_agent_session(
            &addr,
            TEST_SECRET,
            "MAY-07",
            "Học Sinh Test",
            "AA:BB:CC:DD:EE:07",
            &workdir,
            None,
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(result.commands_handled, 24); // 22 ack (gồm 3 PushFile gửi thư mục/traversal) + 2 move không ack
        let _ = fs::remove_dir_all(&workdir);
    }

    #[test]
    fn browser_lock_reconcile_distinguishes_scopes_and_recovers_from_failures() {
        use std::cell::RefCell;

        // Unknown initial state + all off must rollback once: a lock left by
        // a previous session cannot survive unnoticed.
        let ops = RefCell::new(Vec::new());
        let (applied, msg) = reconcile_browser_lock_with_ops(
            None,
            false,
            false,
            false,
            |scope| {
                ops.borrow_mut().push(format!("apply:{scope:?}"));
                Ok("applied".into())
            },
            || {
                ops.borrow_mut().push("rollback".into());
                Ok("rolled back".into())
            },
        )
        .unwrap();
        assert_eq!(applied, Some(AppliedBrowserLock::default()));
        assert!(msg.contains("chưa rõ"), "{msg}");
        assert_eq!(ops.borrow().as_slice(), ["rollback"]);

        // Same effective scope: toggling the covered Cốc Cốc flag while
        // Internet lock is on performs no OS operation and does not re-kill
        // browsers.
        let ops = RefCell::new(Vec::new());
        let (applied, msg) = reconcile_browser_lock_with_ops(
            Some(AppliedBrowserLock {
                internet_lock: true,
                coccoc_lock: false,
            }),
            true,
            true,
            false,
            |scope| {
                ops.borrow_mut().push(format!("apply:{scope:?}"));
                Ok("applied".into())
            },
            || {
                ops.borrow_mut().push("rollback".into());
                Ok("rolled back".into())
            },
        )
        .unwrap();
        assert_eq!(
            applied,
            Some(AppliedBrowserLock {
                internet_lock: true,
                coccoc_lock: true
            })
        );
        assert!(msg.contains("không đóng lại trình duyệt"), "{msg}");
        assert!(ops.borrow().is_empty());

        // Cốc Cốc -> Internet upgrade failure re-applies Cốc Cốc-only.
        let ops = RefCell::new(Vec::new());
        let (applied, err) = reconcile_browser_lock_with_ops(
            Some(AppliedBrowserLock {
                internet_lock: false,
                coccoc_lock: true,
            }),
            true,
            true,
            false,
            |scope| {
                ops.borrow_mut().push(format!("apply:{scope:?}"));
                if scope == BrowserLockScope::Internet {
                    Err("netsh add Internet failed".into())
                } else {
                    Ok("coccoc restored".into())
                }
            },
            || Ok("rolled back".into()),
        )
        .unwrap_err();
        assert_eq!(
            applied,
            Some(AppliedBrowserLock {
                internet_lock: false,
                coccoc_lock: true
            })
        );
        assert!(err.contains("netsh add Internet failed"), "{err}");
        assert!(err.contains("coccoc restored"), "{err}");
        assert_eq!(ops.borrow().as_slice(), ["apply:Internet", "apply:CocCoc"]);

        // Internet -> Cốc Cốc: rollback, then Cốc Cốc apply failure restores
        // the previous Internet scope instead of leaving no lock.
        let ops = RefCell::new(Vec::new());
        let (applied, err) = reconcile_browser_lock_with_ops(
            Some(AppliedBrowserLock {
                internet_lock: true,
                coccoc_lock: true,
            }),
            false,
            true,
            false,
            |scope| {
                ops.borrow_mut().push(format!("apply:{scope:?}"));
                if scope == BrowserLockScope::CocCoc {
                    Err("reg add CocCoc failed".into())
                } else {
                    Ok("internet restored".into())
                }
            },
            || {
                ops.borrow_mut().push("rollback".into());
                Ok("rolled back".into())
            },
        )
        .unwrap_err();
        assert_eq!(
            applied,
            Some(AppliedBrowserLock {
                internet_lock: true,
                coccoc_lock: true
            })
        );
        assert!(err.contains("reg add CocCoc failed"), "{err}");
        assert!(err.contains("internet restored"), "{err}");
        assert_eq!(
            ops.borrow().as_slice(),
            ["rollback", "apply:CocCoc", "apply:Internet"]
        );

        // Rollback failure keeps the previous applied state for a later retry.
        let (applied, err) = reconcile_browser_lock_with_ops(
            Some(AppliedBrowserLock {
                internet_lock: true,
                coccoc_lock: true,
            }),
            false,
            false,
            false,
            |_| Ok("applied".into()),
            || Err("netsh delete failed".into()),
        )
        .unwrap_err();
        assert_eq!(
            applied,
            Some(AppliedBrowserLock {
                internet_lock: true,
                coccoc_lock: true
            })
        );
        assert!(err.contains("netsh delete failed"), "{err}");

        // Unknown initial state: rollback any previous (possibly wider)
        // lock first, then apply exactly the desired scope.
        let ops = RefCell::new(Vec::new());
        let (applied, msg) = reconcile_browser_lock_with_ops(
            None,
            false,
            true,
            false,
            |scope| {
                ops.borrow_mut().push(format!("apply:{scope:?}"));
                Ok("coccoc applied".into())
            },
            || {
                ops.borrow_mut().push("rollback".into());
                Ok("rolled back".into())
            },
        )
        .unwrap();
        assert_eq!(
            applied,
            Some(AppliedBrowserLock {
                internet_lock: false,
                coccoc_lock: true
            })
        );
        assert!(msg.contains("rollback trước"), "{msg}");
        assert_eq!(ops.borrow().as_slice(), ["rollback", "apply:CocCoc"]);

        // Unknown initial state + apply failure after rollback reports the
        // real error and the proven all-off applied state, never success.
        let (applied, err) = reconcile_browser_lock_with_ops(
            None,
            false,
            true,
            false,
            |_| Err("apply coccoc failed".into()),
            || Ok("cleanup rollback".into()),
        )
        .unwrap_err();
        assert_eq!(applied, Some(AppliedBrowserLock::default()));
        assert!(err.contains("apply coccoc failed"), "{err}");
        assert!(err.contains("cleanup rollback"), "{err}");
    }

    #[test]
    fn set_rules_ack_reports_each_rule_and_real_errors() {
        assert_eq!(
            ClassroomRules::default(),
            ClassroomRules {
                internet_lock: false,
                app_lock: true,
                sensitive_keywords: true,
                coccoc_lock: true,
            }
        );
        let (ok, summary) = set_rules_ack_summary(
            ClassroomRules::default(),
            Some(AppliedBrowserLock {
                internet_lock: false,
                coccoc_lock: true,
            }),
            "applied coccoc",
            true,
            true,
            true,
            false,
        );
        assert!(ok, "{summary}");
        for expected in [
            "[Dry-run] SetRules:",
            "internet_lock=tắt",
            "app_lock=bật",
            "app học tập chỉ cảnh báo",
            "sensitive_keywords=bật",
            "tiêu đề foreground",
            "coccoc_lock=bật",
            "riêng cho Cốc Cốc/browser.exe",
            "applied coccoc",
        ] {
            assert!(summary.contains(expected), "missing {expected}: {summary}");
        }

        let (ok, summary) = set_rules_ack_summary(
            ClassroomRules {
                internet_lock: true,
                app_lock: true,
                sensitive_keywords: false,
                coccoc_lock: false,
            },
            Some(AppliedBrowserLock::default()),
            "netsh.exe add rule failed: Access is denied",
            false,
            false,
            true,
            true,
        );
        assert!(!ok, "{summary}");
        for expected in [
            "internet_lock=bật theo yêu cầu nhưng CHƯA áp dụng được",
            // Legacy always_on_safeguard=false no longer disables the
            // default lock while the scanner really is running.
            "app_lock=bật (background scanner",
            "sensitive_keywords=tắt",
            "coccoc_lock=tắt",
            "lỗi trình duyệt: netsh.exe add rule failed: Access is denied",
        ] {
            assert!(summary.contains(expected), "missing {expected}: {summary}");
        }

        // Scanner not actually running in real OS mode: honest failure.
        let (ok, summary) = set_rules_ack_summary(
            ClassroomRules::default(),
            Some(AppliedBrowserLock {
                internet_lock: false,
                coccoc_lock: true,
            }),
            "applied coccoc",
            true,
            true,
            false,
            true,
        );
        assert!(!ok, "{summary}");
        assert!(summary.contains("app_lock=bật theo yêu cầu nhưng CHƯA thực thi"), "{summary}");
        assert!(
            summary.contains("sensitive_keywords=bật theo yêu cầu nhưng CHƯA thực thi"),
            "{summary}"
        );
    }

    #[test]
    fn default_locks_apply_without_teacher_packet_and_toggle_via_desired_state() {
        // Fresh process state: default locks ON, nothing applied yet,
        // SafeGuard toggles ON — no teacher packet involved.
        let state = SharedRulesState::new();
        assert_eq!(state.desired_rules(), ClassroomRules::default());
        assert_eq!(
            state.desired_rules().safeguard_toggles(),
            SafeGuardRuleToggles::default()
        );
        assert_eq!(state.applied_browser_lock(), None);
        assert!(!state.safeguard_running());

        // Automatic default application (startup/connect, dry-run here):
        // Cốc Cốc policy/firewall apply, open browser is not killed.
        let (ok, detail) =
            state.reconcile_desired_browser_lock("192.168.1.0/24", false, false);
        assert!(ok, "{detail}");
        assert!(detail.contains("không trình duyệt nào"), "{detail}");
        assert_eq!(
            state.applied_browser_lock(),
            Some(AppliedBrowserLock {
                internet_lock: false,
                coccoc_lock: true
            })
        );

        // Reconnect with same subnet/scope: no re-apply, no re-kill.
        let (ok, detail) =
            state.reconcile_desired_browser_lock("192.168.1.0/24", false, false);
        assert!(ok && detail.contains("Giữ nguyên"), "{detail}");

        // Teacher subnet changed: firewall complement rebuilt, still no kill.
        let (ok, detail) =
            state.reconcile_desired_browser_lock("10.0.5.0/24", false, false);
        assert!(ok && detail.contains("Subnet máy giáo viên đã đổi"), "{detail}");
        assert!(detail.contains("không trình duyệt nào"), "{detail}");

        // Teacher turns everything off via SetRules desired state: real
        // rollback of both scopes.
        state.set_desired_rules(ClassroomRules {
            internet_lock: false,
            app_lock: false,
            sensitive_keywords: false,
            coccoc_lock: false,
        });
        let (ok, detail) =
            state.reconcile_desired_browser_lock("10.0.5.0/24", false, true);
        assert!(ok && detail.contains("Sẵn sàng gỡ"), "{detail}");
        assert_eq!(
            state.applied_browser_lock(),
            Some(AppliedBrowserLock::default())
        );

        // Teacher turns the defaults back on: applies immediately and the
        // explicit transition closes browser.exe.
        state.set_desired_rules(ClassroomRules::default());
        let (ok, detail) =
            state.reconcile_desired_browser_lock("10.0.5.0/24", false, true);
        assert!(ok, "{detail}");
        assert!(detail.contains("đóng browser.exe"), "{detail}");
        assert_eq!(
            state.applied_browser_lock(),
            Some(AppliedBrowserLock {
                internet_lock: false,
                coccoc_lock: true
            })
        );

        // Violations queued while offline drain exactly once.
        state.queue_violation(QueuedViolation {
            category_code: 3,
            matched_rule: "robloxplayerbeta.exe".into(),
            detail: "offline finding".into(),
            auto_locked: false,
        });
        assert_eq!(state.drain_queued_violations().len(), 1);
        assert!(state.drain_queued_violations().is_empty());
    }

    #[test]
    fn set_rules_session_e2e_transitions_and_legacy_preserves_coccoc() {
        let _session_guard = session_test_guard();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let workdir = temp_session_dir("set_rules_e2e");

        let server = thread::spawn(move || {
            let (conn, _) = listener.accept().unwrap();
            let mut teacher = StubTeacher::handshake(conn, true);
            assert!(matches!(teacher.read(), AgentPacket::Heartbeat { .. }));
            assert!(matches!(teacher.read(), AgentPacket::ScreenThumb { .. }));
            assert!(matches!(
                teacher.read(),
                AgentPacket::UsbLockStatus { locked: false, .. }
            ));

            let ack = |teacher: &mut StubTeacher, id: u64| match teacher.read() {
                AgentPacket::ActionAck {
                    request_id,
                    ok,
                    summary,
                } => {
                    assert_eq!(request_id, id);
                    (ok, summary)
                }
                other => panic!("Expected ActionAck #{id}, got {other:?}"),
            };
            let rules = |request_id, internet_lock, app_lock, sensitive_keywords, coccoc_lock| {
                TeacherPacket::SetRules {
                    request_id,
                    internet_lock,
                    app_lock,
                    sensitive_keywords,
                    coccoc_lock,
                }
            };

            // Default Cốc Cốc lock was already applied on connect, before
            // any teacher packet; the first SetRules only confirms it.
            teacher.send(rules(40, false, true, true, true));
            let (ok, summary) = ack(&mut teacher, 40);
            assert!(ok, "{summary}");
            assert!(summary.contains("internet_lock=tắt"), "{summary}");
            assert!(summary.contains("app_lock=bật"), "{summary}");
            assert!(summary.contains("sensitive_keywords=bật"), "{summary}");
            assert!(summary.contains("coccoc_lock=bật"), "{summary}");
            assert!(summary.contains("browser.exe"), "{summary}");
            assert!(summary.contains("Giữ nguyên"), "{summary}");
            assert!(summary.contains("[Dry-run]"), "{summary}");

            // Same rules again: no re-apply / no browser re-kill.
            teacher.send(rules(41, false, true, true, true));
            let (ok, summary) = ack(&mut teacher, 41);
            assert!(ok && summary.contains("Giữ nguyên"), "{summary}");
            assert!(summary.contains("không đóng lại trình duyệt"), "{summary}");

            // Upgrade to Internet while turning SafeGuard toggles off.
            teacher.send(rules(42, true, false, false, true));
            let (ok, summary) = ack(&mut teacher, 42);
            assert!(ok, "{summary}");
            assert!(summary.contains("internet_lock=bật (đã áp dụng"), "{summary}");
            assert!(summary.contains("app_lock=tắt"), "{summary}");
            assert!(summary.contains("sensitive_keywords=tắt"), "{summary}");
            assert!(summary.contains("nằm trong khóa Internet"), "{summary}");

            // Internet off + Cốc Cốc on downgrades instead of full unlock.
            teacher.send(rules(43, false, true, false, true));
            let (ok, summary) = ack(&mut teacher, 43);
            assert!(ok, "{summary}");
            assert!(
                summary.contains("Đã gỡ khóa Internet cứng nhưng giữ khóa Cốc Cốc riêng"),
                "{summary}"
            );
            assert!(summary.contains("app_lock=bật"), "{summary}");
            assert!(summary.contains("sensitive_keywords=tắt"), "{summary}");

            // Both browser locks off: full rollback.
            teacher.send(rules(44, false, true, true, false));
            let (ok, summary) = ack(&mut teacher, 44);
            assert!(ok, "{summary}");
            assert!(summary.contains("coccoc_lock=tắt"), "{summary}");
            assert!(summary.contains("Sẵn sàng gỡ"), "{summary}");

            // Legacy hard lock on, then SetRules adds Cốc Cốc under it.
            teacher.send(TeacherPacket::SetHardInternetLock {
                request_id: 45,
                enabled: true,
                teacher_lan_subnet: "AUTO".into(),
            });
            let (ok, summary) = ack(&mut teacher, 45);
            assert!(ok, "{summary}");
            assert!(summary.contains("coccoc_lock đã áp dụng=tắt"), "{summary}");

            teacher.send(rules(46, true, true, true, true));
            let (ok, summary) = ack(&mut teacher, 46);
            assert!(ok && summary.contains("Giữ nguyên"), "{summary}");
            assert!(summary.contains("nằm trong khóa Internet"), "{summary}");

            // Legacy Internet off must preserve applied Cốc Cốc lock.
            teacher.send(TeacherPacket::SetHardInternetLock {
                request_id: 47,
                enabled: false,
                teacher_lan_subnet: "AUTO".into(),
            });
            let (ok, summary) = ack(&mut teacher, 47);
            assert!(ok, "{summary}");
            assert!(
                summary.contains("giữ khóa Cốc Cốc riêng"),
                "{summary}"
            );
            assert!(summary.contains("coccoc_lock đã áp dụng=bật"), "{summary}");

            // Final all-off rollback.
            teacher.send(rules(48, false, false, false, false));
            let (ok, summary) = ack(&mut teacher, 48);
            assert!(ok, "{summary}");
            assert!(summary.contains("internet_lock=tắt"), "{summary}");
            assert!(summary.contains("app_lock=tắt"), "{summary}");
            assert!(summary.contains("sensitive_keywords=tắt"), "{summary}");
            assert!(summary.contains("coccoc_lock=tắt"), "{summary}");
            assert!(summary.contains("Sẵn sàng gỡ"), "{summary}");

            drop(teacher);
        });

        let result = run_agent_session(
            &addr,
            TEST_SECRET,
            "MAY-08",
            "Học Sinh Test",
            "AA:BB:CC:DD:EE:08",
            &workdir,
            None,
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(result.commands_handled, 9);
        // The connect-time default application is in the session log and
        // did not kill an already-open browser.
        let log = result.log_lines.join("\n");
        assert!(log.contains("Khóa mặc định khi kết nối"), "{log}");
        assert!(log.contains("coccoc_lock=bật"), "{log}");
        assert!(log.contains("không trình duyệt nào"), "{log}");
        let _ = fs::remove_dir_all(&workdir);
    }

    #[test]
    fn writer_queue_full_is_classified_not_fatal() {
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(1);
        let writer = SessionWriter {
            inner: Mutex::new(tx),
        };
        let packet = AgentPacket::Heartbeat {
            active_app: "Desktop".into(),
            window_title: "Desktop".into(),
            cpu_pct: 1,
            ram_pct: 1,
            locked: false,
            running_apps: vec![],
        };
        assert!(writer.write_packet_classified(&packet).is_ok());
        // Hàng đợi đầy: Full (bỏ nhịp), không phải mất phiên.
        assert_eq!(
            writer.write_packet_classified(&packet),
            Err(WriteQueueError::Full)
        );
        drop(rx);
        assert!(matches!(
            writer.write_packet_classified(&packet),
            Err(WriteQueueError::Closed(_))
        ));
    }

    #[test]
    fn resolve_student_folder_canonicalizes_baitap_case() {
        let base = std::env::temp_dir().join("qlpm_case_test");
        let paths = StudentPaths {
            desktop: base.join("Desktop"),
            baitap: base.join("Desktop").join("BaiTap"),
            nopbai: base.join("Desktop").join("NopBai"),
            archive: base.join("Archive"),
            is_override: false,
        };
        assert_eq!(
            resolve_student_folder(&paths, "baitap/BaiTapTin7").unwrap(),
            paths.baitap.join("BaiTapTin7")
        );
        assert_eq!(
            resolve_student_folder(&paths, "NOPBAI").unwrap(),
            paths.nopbai
        );
        assert!(resolve_student_folder(&paths, "baitap/../NopBai").is_err());
    }

}
