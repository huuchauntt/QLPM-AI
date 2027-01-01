//! Workstation Screen & Keyboard Lock Controller.
//! - On Windows (when `enable_os_ui == true`), shows a full-screen topmost lock overlay,
//!   installs a low-level keyboard hook (`WH_KEYBOARD_LL`) blocking Alt+Tab / Alt+F4 / Win / Ctrl+Esc / Alt+Esc,
//!   and supports emergency local unlock via `Ctrl+Alt+Shift+U` + teacher password (verified against SHA-256 hash).
//! - Deliberately DOES NOT touch Task Manager (`DisableTaskMgr`), per classroom policy.
//! - On non-Windows or unit-test mode (`enable_os_ui == false`), manages lock state safely in memory.
//!
//! C6: exactly ONE controller is shared by the whole process (see [`shared_controller`]);
//! every network session reuses it, so a reconnect can never strand the overlay with a
//! controller that has no UI handle. Notifications always go to the global overlay HWND.
//!
//! C12: emergency-unlock attempts are rate-limited (exponential wait 1,2,4,... capped at
//! 60 s; the prompt is locked out after 5 failures within 5 minutes) and every attempt is
//! logged. Locking is refused when no password hash is configured, so the screen can
//! never be locked with no local way back in.

use qlpm_common::password::verify_password;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

type UnlockCallback = Arc<dyn Fn() + Send + Sync + 'static>;

/// Số giây chờ hiển thị/đặt timer: làm tròn LÊN. `as_secs()` làm
/// tròn xuống nên timer mở lại ô nhập sớm tới gần 1 giây trước khi
/// throttle hết hạn — bấm thử ngay lúc đó lại bị throttled và
/// tưởng chừng chờ thêm một vòng nữa.
pub fn wait_secs_ceil(wait: Duration) -> u64 {
    wait.as_secs() + u64::from(wait.subsec_nanos() > 0)
}

/// Scale một kích thước thiết kế ở 96 DPI sang DPI thật của màn
/// hình (hộp thoại mở khóa trên màn hình DPI cao). DPI ngoài
/// khoảng hợp lý bị kẹp để không vỡ bố cục.
pub fn scale_for_dpi(value: i32, dpi: u32) -> i32 {
    let dpi = dpi.clamp(72, 480) as i32;
    // Làm tròn tới số nguyên gần nhất, giữ dấu.
    if value >= 0 {
        (value * dpi + 48) / 96
    } else {
        -((-value * dpi + 48) / 96)
    }
}

/// Chiều cao font (âm = cỡ chữ point) cho hộp thoại mở khóa:
/// Segoe UI 11pt theo DPI thật, thay font hệ thống mặc định nhỏ
/// và không scale khi tiến trình đã per-monitor DPI aware.
pub fn prompt_font_height_for_dpi(dpi: u32) -> i32 {
    let dpi = dpi.clamp(72, 480) as i32;
    -((11 * dpi + 36) / 72)
}

/// Failures allowed inside [`UNLOCK_FAILURE_WINDOW`] before the prompt locks out.
pub const MAX_UNLOCK_FAILURES: usize = 5;
/// Sliding window for counting emergency-unlock failures.
pub const UNLOCK_FAILURE_WINDOW: Duration = Duration::from_secs(300);
/// How long the prompt stays locked out once the failure budget is exhausted.
pub const UNLOCK_LOCKOUT: Duration = Duration::from_secs(300);
/// Upper bound of the exponential wait between failed attempts.
pub const MAX_UNLOCK_WAIT: Duration = Duration::from_secs(60);

/// Pure rate-limit state for emergency-unlock attempts (C12). Time is injected so the
/// policy is unit-testable on any platform.
#[derive(Debug, Default)]
pub struct UnlockThrottle {
    failures: Vec<Instant>,
    consecutive_failures: u32,
    next_allowed: Option<Instant>,
    locked_until: Option<Instant>,
    /// Một lần thử đang chạy PBKDF2: giữ chỗ suốt quá trình kiểm chứng
    /// để đóng/mở lại prompt hay gọi song song không lách được throttle
    /// (trước đây check xong thả khóa, nhiều lần thử cùng qua trước khi
    /// lần đầu ghi nhận thất bại).
    attempt_in_flight: bool,
}

impl UnlockThrottle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Kiểm tra và giữ chỗ cho một lần thử. Chỉ một lần thử tại một
    /// thời điểm; lần thử chồng lên bị từ chối như đang bị throttle.
    /// Caller phải gọi [`UnlockThrottle::finish_attempt`] khi xong
    /// (kể cả khi verify panic — dùng guard ở tầng gọi).
    pub fn check_and_reserve(&mut self, now: Instant) -> Result<(), Duration> {
        if self.attempt_in_flight {
            return Err(Duration::from_secs(1));
        }
        self.check(now)?;
        self.attempt_in_flight = true;
        Ok(())
    }

    pub fn finish_attempt(&mut self) {
        self.attempt_in_flight = false;
    }

    pub fn attempt_in_flight(&self) -> bool {
        self.attempt_in_flight
    }

    /// `Ok(())` when an attempt may proceed now; `Err(wait)` when the caller must wait.
    pub fn check(&mut self, now: Instant) -> Result<(), Duration> {
        if let Some(until) = self.locked_until {
            if now < until {
                return Err(until - now);
            }
            // Lockout served: start with a clean slate.
            self.locked_until = None;
            self.failures.clear();
            self.consecutive_failures = 0;
            self.next_allowed = None;
        }
        if let Some(next) = self.next_allowed {
            if now < next {
                return Err(next - now);
            }
        }
        Ok(())
    }

    /// Record a failed attempt; returns how long the next attempt must wait.
    pub fn record_failure(&mut self, now: Instant) -> Duration {
        self.failures
            .retain(|t| now.duration_since(*t) < UNLOCK_FAILURE_WINDOW);
        self.failures.push(now);
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        if self.failures.len() >= MAX_UNLOCK_FAILURES {
            self.locked_until = Some(now + UNLOCK_LOCKOUT);
            self.next_allowed = self.locked_until;
            return UNLOCK_LOCKOUT;
        }
        // 1, 2, 4, 8, ... capped at MAX_UNLOCK_WAIT.
        let shift = self.consecutive_failures.saturating_sub(1).min(16);
        let wait = Duration::from_secs(1u64 << shift).min(MAX_UNLOCK_WAIT);
        self.next_allowed = Some(now + wait);
        wait
    }

    pub fn record_success(&mut self) {
        self.failures.clear();
        self.consecutive_failures = 0;
        self.next_allowed = None;
        self.locked_until = None;
    }

    pub fn is_locked_out(&self, now: Instant) -> bool {
        self.locked_until.is_some_and(|until| now < until)
    }
}

/// Append an emergency-unlock audit line next to the config file when known
/// (`QLPM_AGENT_CONFIG`), else next to the executable, else the temp dir.
/// Best-effort: logging must never block unlocking.
pub fn log_unlock_event(message: &str) {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let line = format!("[unix {stamp}] {message}\n");
    eprint!("[QLPM-AI screen-lock] {line}");
    let dir = std::env::var_os("QLPM_AGENT_CONFIG")
        .map(std::path::PathBuf::from)
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        })
        .unwrap_or_else(std::env::temp_dir);
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("qlpm_unlock_attempts.log"))
    {
        let _ = f.write_all(line.as_bytes());
    }
}

/// Trạng thái kiểm chứng mật khẩu của prompt mở khóa khẩn cấp
/// (logic thuần, test được ngoài Windows).
///
/// Reset độc lập với HWND: hủy prompt ở bất kỳ đường nào (Hủy, mở
/// khóa từ xa lấy `prompt_hwnd` ra trước `DestroyWindow`, luồng UI
/// kết thúc) đều phải xóa cờ đang-kiểm-chứng và vô hiệu kết quả còn
/// đang bay bằng cách tăng generation. Trước đây `WM_DESTROY` chỉ
/// reset khi `prompt_hwnd` còn trùng HWND, nên mở khóa từ xa trong
/// lúc verify đang chạy để cờ kẹt `true` mãi.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PromptVerifyTracker {
    generation: usize,
    verify_in_flight: bool,
    verify_generation: Option<usize>,
}

impl PromptVerifyTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn generation(&self) -> usize {
        self.generation
    }

    pub fn verify_in_flight(&self) -> bool {
        self.verify_in_flight
    }

    /// Prompt mới mở: generation mới, không còn verify của prompt cũ
    /// được tính là đang chạy cho prompt này.
    pub fn begin_prompt(&mut self) -> usize {
        self.generation = self.generation.wrapping_add(1);
        self.verify_in_flight = false;
        self.verify_generation = None;
        self.generation
    }

    /// Bắt đầu verify cho prompt hiện tại. `false` khi đã có verify
    /// đang chạy (không cho thử chồng).
    pub fn begin_verify(&mut self) -> Option<usize> {
        if self.verify_in_flight {
            return None;
        }
        self.verify_in_flight = true;
        self.verify_generation = Some(self.generation);
        Some(self.generation)
    }

    /// Kết quả verify quay lại: chỉ reset cờ khi đúng generation đã
    /// bắt đầu verify. Kết quả cũ (prompt đã hủy/mở prompt mới) bị bỏ
    /// qua và không xóa cờ của prompt hiện tại. Trả `true` khi kết
    /// quả còn hiệu lực để xử lý tiếp.
    pub fn finish_verify(&mut self, generation: usize) -> bool {
        if self.verify_generation != Some(generation) || generation != self.generation {
            return false;
        }
        self.verify_in_flight = false;
        self.verify_generation = None;
        true
    }

    /// Prompt bị hủy ở bất kỳ đường nào: reset cờ độc lập với HWND và
    /// vô hiệu mọi kết quả verify còn đang bay.
    pub fn destroy_prompt(&mut self) {
        self.verify_in_flight = false;
        self.verify_generation = None;
        self.generation = self.generation.wrapping_add(1);
    }
}

struct LockInner {
    /// Desired lock state (what the teacher last asked for).
    locked: AtomicBool,
    /// Real overlay visibility as reported by the UI thread (Windows).
    #[cfg_attr(not(windows), allow(dead_code))]
    overlay_visible: AtomicBool,
    enable_os_ui: AtomicBool,
    message: Mutex<String>,
    password_hash: Mutex<String>,
    on_emergency_unlock: Mutex<Option<UnlockCallback>>,
    throttle: Mutex<UnlockThrottle>,
}

/// Outcome of one emergency-unlock attempt, shared by the controller API and the
/// Windows password prompt so both enforce identical rate limiting.
pub enum UnlockOutcome {
    Unlocked(Option<UnlockCallback>),
    WrongPassword { wait: Duration },
    Throttled { wait: Duration },
    NoPasswordConfigured,
}

/// Kết quả kiểm chứng mật khẩu cho mở khóa khẩn cấp cục bộ ở bề mặt
/// không phải khóa màn hình (chiếu màn hình/kiosk thi): không tự đổi
/// trạng thái khóa, bề mặt gọi tự thoát an toàn khi `Matched`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmergencyVerify {
    Matched,
    Wrong { wait: Duration },
    Throttled { wait: Duration },
    NoPasswordConfigured,
}

impl LockInner {
    fn password_hash(&self) -> String {
        self.password_hash
            .lock()
            .map(|h| h.clone())
            .unwrap_or_default()
    }

    fn attempt_emergency_unlock(self: &Arc<Self>, candidate: &str) -> UnlockOutcome {
        let hash = self.password_hash();
        if hash.trim().is_empty() {
            log_unlock_event("Mở khóa khẩn cấp bị từ chối: chưa cấu hình mật khẩu giáo viên.");
            return UnlockOutcome::NoPasswordConfigured;
        }
        let now = Instant::now();
        {
            let mut throttle = self.throttle.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(wait) = throttle.check_and_reserve(now) {
                log_unlock_event(&format!(
                    "Mở khóa khẩn cấp bị chặn tạm thời, còn phải chờ {} giây.",
                    wait_secs_ceil(wait).max(1)
                ));
                return UnlockOutcome::Throttled { wait };
            }
        }
        // Giữ chỗ throttle suốt PBKDF2; guard thả chỗ kể cả khi verify
        // panic, và chỉ sau khi record_success/record_failure đã đặt
        // mốc chờ tiếp theo.
        struct AttemptGuard<'a>(&'a LockInner);
        impl Drop for AttemptGuard<'_> {
            fn drop(&mut self) {
                self.0
                    .throttle
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .finish_attempt();
            }
        }
        let _attempt_guard = AttemptGuard(self);
        if verify_password(candidate, &hash) {
            self.throttle
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .record_success();
            log_unlock_event("Mở khóa khẩn cấp thành công bằng mật khẩu giáo viên.");
            self.locked.store(false, Ordering::SeqCst);
            #[cfg(windows)]
            if self.enable_os_ui.load(Ordering::SeqCst) {
                win32::notify_state_changed(self, false);
            }
            crate::classroom_ui::notify_screen_lock_changed();
            // Clone the callback out and drop the mutex before invoking it: the
            // callback does network IO and must never run under our lock.
            let cb = self
                .on_emergency_unlock
                .lock()
                .ok()
                .and_then(|slot| slot.clone());
            UnlockOutcome::Unlocked(cb)
        } else {
            // Wait runs from when verification finished (the KDF is slow),
            // not from when the attempt started.
            let wait = self
                .throttle
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .record_failure(Instant::now());
            log_unlock_event(&format!(
                "Mở khóa khẩn cấp sai mật khẩu; lần thử tiếp theo sau {} giây.",
                wait_secs_ceil(wait)
            ));
            UnlockOutcome::WrongPassword { wait }
        }
    }
}

#[derive(Clone)]
pub struct ScreenLockController {
    inner: Arc<LockInner>,
}

impl std::fmt::Debug for ScreenLockController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScreenLockController")
            .field("locked", &self.is_locked())
            .field("enable_os_ui", &self.is_os_ui_enabled())
            .finish()
    }
}

impl ScreenLockController {
    pub fn new(password_hash: String, enable_os_ui: bool) -> Self {
        let controller = Self {
            inner: Arc::new(LockInner {
                locked: AtomicBool::new(false),
                overlay_visible: AtomicBool::new(false),
                enable_os_ui: AtomicBool::new(enable_os_ui),
                message: Mutex::new("Giáo viên đã khóa màn hình.".to_string()),
                password_hash: Mutex::new(password_hash),
                on_emergency_unlock: Mutex::new(None),
                throttle: Mutex::new(UnlockThrottle::new()),
            }),
        };
        #[cfg(windows)]
        if enable_os_ui {
            win32::ensure_lock_thread(Arc::clone(&controller.inner));
        }
        controller
    }

    /// Refresh password hash / UI enablement on the shared controller (config may be
    /// reloaded between sessions) and re-sync the overlay with the current state.
    pub fn configure(&self, password_hash: &str, enable_os_ui: bool) {
        // Never let an empty hash wipe a configured one (fail-closed config
        // loading already guarantees a real hash in production).
        if !password_hash.trim().is_empty() {
            if let Ok(mut slot) = self.inner.password_hash.lock() {
                *slot = password_hash.to_string();
            }
        }
        self.inner
            .enable_os_ui
            .store(enable_os_ui, Ordering::SeqCst);
        #[cfg(windows)]
        if enable_os_ui {
            win32::ensure_lock_thread(Arc::clone(&self.inner));
        }
        self.sync_to_ui();
    }

    pub fn set_on_emergency_unlock<F>(&self, cb: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        if let Ok(mut slot) = self.inner.on_emergency_unlock.lock() {
            *slot = Some(Arc::new(cb));
        }
    }

    /// Detach the session callback when a network session ends so a stale callback
    /// cannot write to a dead socket (and does not keep the writer alive).
    pub fn clear_on_emergency_unlock(&self) {
        if let Ok(mut slot) = self.inner.on_emergency_unlock.lock() {
            *slot = None;
        }
    }

    pub fn has_password_hash(&self) -> bool {
        !self.inner.password_hash().trim().is_empty()
    }

    /// Verify teacher emergency password reusing the shared rate-limit throttle
    /// and unlock audit log (used by both screen lock and locked broadcast viewer).
    pub fn verify_emergency_password(&self, password: &str) -> Result<bool, Duration> {
        match self.verify_emergency_password_for(password, "chiếu màn hình") {
            EmergencyVerify::Matched => Ok(true),
            EmergencyVerify::Wrong { .. } | EmergencyVerify::NoPasswordConfigured => Ok(false),
            EmergencyVerify::Throttled { wait } => Err(wait),
        }
    }

    /// Kiểm chứng mật khẩu giáo viên cho một bề mặt mở khóa khẩn cấp
    /// cục bộ khác (chiếu màn hình, kiosk thi lý thuyết) mà KHÔNG đổi
    /// trạng thái khóa màn hình: dùng chung bản băm đã lưu trên máy
    /// học sinh, chung throttle tăng dần/khóa tạm và chung nhật ký
    /// `qlpm_unlock_attempts.log` (chỉ ghi sự kiện, không ghi mật
    /// khẩu). `context` là cụm danh từ ngắn cho nhật ký, ví dụ
    /// "chiếu màn hình" hay "kiosk thi". Trả cả thời gian chờ sau lần
    /// sai để giao diện báo đúng, thay vì chỉ đúng/sai.
    pub fn verify_emergency_password_for(&self, password: &str, context: &str) -> EmergencyVerify {
        let hash = self.inner.password_hash();
        if hash.trim().is_empty() {
            log_unlock_event(&format!(
                "Mở khóa khẩn cấp {context} bị từ chối: chưa cấu hình mật khẩu giáo viên."
            ));
            return EmergencyVerify::NoPasswordConfigured;
        }
        {
            let mut throttle = self
                .inner
                .throttle
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Err(wait) = throttle.check_and_reserve(Instant::now()) {
                log_unlock_event(&format!(
                    "Mở khóa khẩn cấp {context} bị chặn tạm thời, còn phải chờ {} giây.",
                    wait_secs_ceil(wait).max(1)
                ));
                return EmergencyVerify::Throttled { wait };
            }
        }
        struct ReserveGuard<'a>(&'a Mutex<UnlockThrottle>);
        impl Drop for ReserveGuard<'_> {
            fn drop(&mut self) {
                if let Ok(mut t) = self.0.lock() {
                    t.finish_attempt();
                }
            }
        }
        let _guard = ReserveGuard(&self.inner.throttle);
        let matched = verify_password(password, &hash);
        let mut throttle = self
            .inner
            .throttle
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if matched {
            throttle.record_success();
            drop(throttle);
            log_unlock_event(&format!("Mở khóa khẩn cấp {context} thành công."));
            EmergencyVerify::Matched
        } else {
            let wait = throttle.record_failure(Instant::now());
            drop(throttle);
            log_unlock_event(&format!(
                "Thử mật khẩu mở khóa khẩn cấp {context} sai (chờ {}s).",
                wait_secs_ceil(wait)
            ));
            EmergencyVerify::Wrong { wait }
        }
    }

    /// Lock or unlock. Locking is refused (C12) when no emergency password hash is
    /// configured: a remote lock with no local way back in must never happen.
    pub fn set_locked(&self, locked: bool, message: &str) -> Result<(), String> {
        if locked && self.inner.password_hash().trim().is_empty() {
            return Err(
                "Từ chối khóa màn hình: máy trạm chưa cấu hình mật khẩu mở khóa khẩn cấp của giáo viên."
                    .to_string(),
            );
        }
        let was_locked = self.inner.locked.swap(locked, Ordering::SeqCst);
        if locked {
            // Thả mọi phím (thường + bổ trợ)/chuột điều khiển từ xa
            // đang giữ để học sinh không bị kẹt phím dưới overlay khóa.
            if !was_locked {
                crate::remote_input::release_all_inputs();
            } else {
                crate::remote_input::release_all_inputs_if_held();
            }
        }
        if !message.trim().is_empty() {
            if let Ok(mut msg) = self.inner.message.lock() {
                *msg = message.trim().to_string();
            }
        }
        #[cfg(windows)]
        if self.inner.enable_os_ui.load(Ordering::SeqCst) {
            win32::ensure_lock_thread(Arc::clone(&self.inner));
            win32::notify_state_changed(&self.inner, locked);
        }
        crate::classroom_ui::notify_screen_lock_changed();
        Ok(())
    }

    /// Re-post the current desired state to the overlay (call when a new network
    /// session starts, C6, so overlay, hook and heartbeat agree after a reconnect).
    pub fn sync_to_ui(&self) {
        #[cfg(windows)]
        if self.inner.enable_os_ui.load(Ordering::SeqCst) {
            win32::ensure_lock_thread(Arc::clone(&self.inner));
            win32::notify_state_changed(&self.inner, self.inner.locked.load(Ordering::SeqCst));
        }
    }

    /// Real lock state for heartbeats: on Windows with the OS UI enabled this is the
    /// overlay's actual visibility, not merely the desired flag.
    pub fn is_locked(&self) -> bool {
        #[cfg(windows)]
        if self.inner.enable_os_ui.load(Ordering::SeqCst) {
            return self.inner.overlay_visible.load(Ordering::SeqCst);
        }
        self.inner.locked.load(Ordering::SeqCst)
    }

    /// Desired state last requested by the teacher / SafeGuard.
    pub fn desired_locked(&self) -> bool {
        self.inner.locked.load(Ordering::SeqCst)
    }

    pub fn has_password(&self) -> bool {
        !self.inner.password_hash().trim().is_empty()
    }

    pub fn current_message(&self) -> String {
        self.inner
            .message
            .lock()
            .map(|m| m.clone())
            .unwrap_or_else(|_| "Giáo viên đã khóa màn hình.".to_string())
    }

    pub fn try_emergency_unlock(&self, candidate_password: &str) -> bool {
        match self.inner.attempt_emergency_unlock(candidate_password) {
            UnlockOutcome::Unlocked(cb) => {
                if let Some(cb) = cb {
                    cb();
                }
                true
            }
            _ => false,
        }
    }

    pub fn is_os_ui_enabled(&self) -> bool {
        self.inner.enable_os_ui.load(Ordering::SeqCst)
    }
}

/// The single process-wide screen-lock controller (C6). The first call creates it;
/// later calls refresh its password hash / UI flag and re-sync the overlay, so every
/// network session drives the same overlay and hook.
static SHARED_CONTROLLER: OnceLock<Arc<ScreenLockController>> = OnceLock::new();

/// Trạng thái khóa mong muốn của controller dùng chung (không tạo mới,
/// không đổi cấu hình): giao diện lớp học dùng để không đẩy cửa sổ
/// điểm danh/bong bóng lên topmost khi màn hình đang khóa.
pub fn shared_desired_locked() -> bool {
    SHARED_CONTROLLER
        .get()
        .map(|controller| controller.desired_locked())
        .unwrap_or(false)
}

/// Controller dùng chung nếu đã tạo (không tạo mới, không đổi cấu
/// hình): kiosk thi/chiếu màn hình mượn bản băm + throttle mở khóa
/// khẩn cấp. Ngoài Windows vẫn trả được để kiểm thử logic.
pub fn existing_shared_controller() -> Option<Arc<ScreenLockController>> {
    SHARED_CONTROLLER.get().map(Arc::clone)
}

pub fn shared_controller(password_hash: &str, enable_os_ui: bool) -> Arc<ScreenLockController> {
    let controller = SHARED_CONTROLLER.get_or_init(|| {
        Arc::new(ScreenLockController::new(
            password_hash.to_string(),
            enable_os_ui,
        ))
    });
    controller.configure(password_hash, enable_os_ui);
    Arc::clone(controller)
}

#[cfg(windows)]
mod win32 {
    use super::{wait_secs_ceil, LockInner, PromptVerifyTracker, UnlockOutcome};
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::thread;

    type HWND = *mut c_void;
    type HDC = *mut c_void;
    type HINSTANCE = *mut c_void;
    type HICON = *mut c_void;
    type HCURSOR = *mut c_void;
    type HBRUSH = *mut c_void;
    type HMENU = *mut c_void;
    type HHOOK = *mut c_void;
    type HFONT = *mut c_void;
    type HGDIOBJ = *mut c_void;
    type WndProc = unsafe extern "system" fn(HWND, u32, usize, isize) -> isize;
    type HookProc = unsafe extern "system" fn(i32, usize, isize) -> isize;

    const WM_DESTROY: u32 = 0x0002;
    const WM_NCDESTROY: u32 = 0x0082;
    const WM_SETFONT: u32 = 0x0030;
    const WM_PAINT: u32 = 0x000F;
    const WM_CLOSE: u32 = 0x0010;
    const WM_COMMAND: u32 = 0x0111;
    const WM_TIMER: u32 = 0x0113;
    const WM_APP: u32 = 0x8000;
    const WM_QLPM_SYNC_LOCK: u32 = WM_APP + 1;
    const WM_QLPM_SHOW_PROMPT: u32 = WM_APP + 2;
    const WM_QLPM_UNLOCK_RESULT: u32 = WM_APP + 3;
    const WM_DISPLAYCHANGE: u32 = 0x007E;
    const WM_DPICHANGED: u32 = 0x02E0;

    const WS_OVERLAPPED: u32 = 0x0000_0000;
    const WS_POPUP: u32 = 0x8000_0000;
    const WS_CHILD: u32 = 0x4000_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const WS_CAPTION: u32 = 0x00C0_0000;
    const WS_BORDER: u32 = 0x0080_0000;
    const WS_TABSTOP: u32 = 0x0001_0000;
    const ES_PASSWORD: u32 = 0x0020;
    const ES_AUTOHSCROLL: u32 = 0x0080;
    const BS_DEFPUSHBUTTON: u32 = 0x0001;

    const WS_EX_TOPMOST: u32 = 0x0000_0008;
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;

    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;
    const HWND_TOPMOST: HWND = (-1isize) as HWND;
    const SWP_SHOWWINDOW: u32 = 0x0040;

    const SM_CXSCREEN: i32 = 0;
    const SM_CYSCREEN: i32 = 1;
    const SM_XVIRTUALSCREEN: i32 = 76;
    const SM_YVIRTUALSCREEN: i32 = 77;
    const SM_CXVIRTUALSCREEN: i32 = 78;
    const SM_CYVIRTUALSCREEN: i32 = 79;

    const WH_KEYBOARD_LL: i32 = 13;
    const HC_ACTION: i32 = 0;
    const WM_KEYDOWN: usize = 0x0100;
    const WM_SYSKEYDOWN: usize = 0x0104;
    const LLKHF_ALTDOWN: u32 = 0x20;

    const VK_TAB: u32 = 0x09;
    const VK_SHIFT: i32 = 0x10;
    const VK_CONTROL: i32 = 0x11;
    const VK_MENU: i32 = 0x12;
    const VK_ESCAPE: u32 = 0x1B;
    const VK_LWIN: u32 = 0x5B;
    const VK_RWIN: u32 = 0x5C;
    const VK_F4: u32 = 0x73;
    const VK_U: u32 = 0x55;

    const DT_CENTER: u32 = 0x0001;
    const DT_WORDBREAK: u32 = 0x0010;
    const TRANSPARENT: i32 = 1;

    const ID_PWD_EDIT: usize = 1001;
    const ID_BTN_OK: usize = 1002;
    const ID_BTN_CANCEL: usize = 1003;
    const ID_LBL_STATUS: usize = 1004;

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: WndProc,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: HINSTANCE,
        h_icon: HICON,
        h_cursor: HCURSOR,
        hbr_background: HBRUSH,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: HICON,
    }

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: HWND,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt: Point,
        l_private: u32,
    }

    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct PaintStruct {
        hdc: HDC,
        f_erase: i32,
        rc_paint: Rect,
        f_restore: i32,
        f_inc_update: i32,
        rgb_reserved: [u8; 32],
    }

    #[repr(C)]
    struct KbdLlHookStruct {
        vk_code: u32,
        scan_code: u32,
        flags: u32,
        time: u32,
        dw_extra_info: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(module_name: *const u16) -> HINSTANCE;
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            hwnd_parent: HWND,
            h_menu: HMENU,
            h_instance: HINSTANCE,
            lp_param: *mut c_void,
        ) -> HWND;
        fn DefWindowProcW(hwnd: HWND, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn ShowWindow(hwnd: HWND, n_cmd_show: i32) -> i32;
        fn UpdateWindow(hwnd: HWND) -> i32;
        fn InvalidateRect(hwnd: HWND, lp_rect: *const Rect, b_erase: i32) -> i32;
        fn SetWindowPos(
            hwnd: HWND,
            hwnd_insert_after: HWND,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            u_flags: u32,
        ) -> i32;
        fn SetForegroundWindow(hwnd: HWND) -> i32;
        fn SetFocus(hwnd: HWND) -> HWND;
        fn DestroyWindow(hwnd: HWND) -> i32;
        fn GetMessageW(lp_msg: *mut Msg, hwnd: HWND, min: u32, max: u32) -> i32;
        fn TranslateMessage(lp_msg: *const Msg) -> i32;
        fn DispatchMessageW(lp_msg: *const Msg) -> isize;
        fn IsDialogMessageW(h_dlg: HWND, lp_msg: *mut Msg) -> i32;
        fn PostMessageW(hwnd: HWND, msg: u32, w_param: usize, l_param: isize) -> i32;
        fn PostQuitMessage(n_exit_code: i32);
        fn GetSystemMetrics(index: i32) -> i32;
        fn BeginPaint(hwnd: HWND, lp_paint: *mut PaintStruct) -> HDC;
        fn EndPaint(hwnd: HWND, lp_paint: *const PaintStruct) -> i32;
        fn FillRect(hdc: HDC, lprc: *const Rect, hbr: HBRUSH) -> i32;
        fn DrawTextW(
            hdc: HDC,
            lpch_text: *const u16,
            cch_text: i32,
            lprc: *mut Rect,
            format: u32,
        ) -> i32;
        fn GetClientRect(hwnd: HWND, lp_rect: *mut Rect) -> i32;
        fn GetWindowTextW(hwnd: HWND, lp_string: *mut u16, n_max_count: i32) -> i32;
        fn GetDlgItem(hwnd_dlg: HWND, n_id_dlg_item: i32) -> HWND;
        fn GetAsyncKeyState(v_key: i32) -> i16;
        fn SetWindowsHookExW(
            id_hook: i32,
            lpfn: HookProc,
            hmod: HINSTANCE,
            dw_thread_id: u32,
        ) -> HHOOK;
        fn UnhookWindowsHookEx(hhk: HHOOK) -> i32;
        fn CallNextHookEx(hhk: HHOOK, n_code: i32, w_param: usize, l_param: isize) -> isize;
        fn EnableWindow(hwnd: HWND, b_enable: i32) -> i32;
        fn SetTimer(
            hwnd: HWND,
            n_id_event: usize,
            u_elapse: u32,
            lp_timer_func: *mut c_void,
        ) -> usize;
        fn KillTimer(hwnd: HWND, n_id_event: usize) -> i32;
        fn SetWindowTextW(hwnd: HWND, lp_string: *const u16) -> i32;
        fn SendMessageW(hwnd: HWND, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn GetDC(hwnd: HWND) -> HDC;
        fn ReleaseDC(hwnd: HWND, hdc: HDC) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateSolidBrush(color: u32) -> HBRUSH;
        fn DeleteObject(ho: HGDIOBJ) -> i32;
        fn SetBkMode(hdc: HDC, mode: i32) -> i32;
        fn SetTextColor(hdc: HDC, color: u32) -> u32;
        fn CreateFontW(
            c_height: i32,
            c_width: i32,
            c_escapement: i32,
            c_orientation: i32,
            c_weight: i32,
            b_italic: u32,
            b_underline: u32,
            b_strike_out: u32,
            i_char_set: u32,
            i_out_precision: u32,
            i_clip_precision: u32,
            i_quality: u32,
            i_pitch_and_family: u32,
            psz_face_name: *const u16,
        ) -> HFONT;
        fn SelectObject(hdc: HDC, h: HGDIOBJ) -> HGDIOBJ;
        fn GetDeviceCaps(hdc: HDC, index: i32) -> i32;
    }

    struct GlobalUiState {
        inner: Arc<LockInner>,
        overlay_hwnd: isize,
        prompt_hwnd: isize,
        /// Font của hộp thoại mở khóa (WM_SETFONT không chuyển quyền
        /// sở hữu): giữ tới WM_NCDESTROY của prompt rồi DeleteObject.
        prompt_font: isize,
        hook_handle: isize,
        /// Đang kiểm chứng mật khẩu + thế hệ prompt: reset độc lập với
        /// HWND khi prompt bị hủy ở bất kỳ đường nào (xem
        /// PromptVerifyTracker).
        prompt_verify: PromptVerifyTracker,
    }

    static GLOBAL_UI: OnceLock<Mutex<GlobalUiState>> = OnceLock::new();
    static THREAD_STARTED: AtomicBool = AtomicBool::new(false);

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn virtual_screen_bounds() -> (i32, i32, i32, i32) {
        unsafe {
            let mut x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let mut y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let mut w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let mut h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            if w <= 0 || h <= 0 {
                x = 0;
                y = 0;
                w = GetSystemMetrics(SM_CXSCREEN).max(1024);
                h = GetSystemMetrics(SM_CYSCREEN).max(768);
            }
            (x, y, w, h)
        }
    }

    unsafe extern "system" fn keyboard_hook_proc(
        n_code: i32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        if n_code == HC_ACTION && (w_param == WM_KEYDOWN || w_param == WM_SYSKEYDOWN) {
            let kb = &*(l_param as *const KbdLlHookStruct);
            let ctrl_down = (GetAsyncKeyState(VK_CONTROL) as u16 & 0x8000) != 0;
            let shift_down = (GetAsyncKeyState(VK_SHIFT) as u16 & 0x8000) != 0;
            let alt_down =
                (kb.flags & LLKHF_ALTDOWN) != 0 || (GetAsyncKeyState(VK_MENU) as u16 & 0x8000) != 0;

            if ctrl_down && alt_down && shift_down && kb.vk_code == VK_U {
                // try_lock: a low-level hook that blocks gets silently removed by
                // Windows. Extract the HWND, drop the lock, then post (async).
                let overlay = GLOBAL_UI
                    .get()
                    .and_then(|cell| cell.try_lock().ok().map(|state| state.overlay_hwnd))
                    .unwrap_or(0);
                if overlay != 0 {
                    PostMessageW(overlay as HWND, WM_QLPM_SHOW_PROMPT, 0, 0);
                }
                return 1;
            }

            let is_win = kb.vk_code == VK_LWIN || kb.vk_code == VK_RWIN;
            let is_alt_tab = alt_down && kb.vk_code == VK_TAB;
            let is_alt_f4 = alt_down && kb.vk_code == VK_F4;
            let is_alt_esc = alt_down && kb.vk_code == VK_ESCAPE;
            let is_ctrl_esc = ctrl_down && kb.vk_code == VK_ESCAPE;
            if is_win || is_alt_tab || is_alt_f4 || is_alt_esc || is_ctrl_esc {
                return 1;
            }
        }
        CallNextHookEx(null_mut(), n_code, w_param, l_param)
    }

    unsafe fn paint_overlay(hwnd: HWND) {
        let mut ps: PaintStruct = std::mem::zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        if hdc.is_null() {
            return;
        }
        let mut rc = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        GetClientRect(hwnd, &mut rc);

        let dpi = prompt_dpi(hwnd);
        let scale = |v: i32| super::scale_for_dpi(v, dpi);

        // BGR: #1f3a4d dark navy-teal background
        let bg = CreateSolidBrush(0x004D_3A1F);
        FillRect(hdc, &rc, bg);
        DeleteObject(bg);

        // BGR: #209fbd top teal accent strip
        let top_bar = Rect {
            left: 0,
            top: 0,
            right: rc.right,
            bottom: scale(14),
        };
        let teal = CreateSolidBrush(0x00BD_9F20);
        FillRect(hdc, &top_bar, teal);
        DeleteObject(teal);

        // BGR: #fdb666 amber center bar
        let card_h = scale(220);
        let margin_v = scale(40);
        let mid_top = (rc.bottom / 2) - (card_h / 2);
        let card = Rect {
            left: (rc.right / 6).max(scale(20)),
            top: mid_top.max(margin_v),
            right: (rc.right - (rc.right / 6)).max(scale(300)),
            bottom: (mid_top + card_h).min(rc.bottom - margin_v),
        };
        let amber = CreateSolidBrush(0x0066_B6FD);
        FillRect(hdc, &card, amber);
        DeleteObject(amber);

        let msg_text = GLOBAL_UI
            .get()
            .and_then(|c| c.lock().ok())
            .and_then(|s| s.inner.message.lock().ok().map(|m| m.clone()))
            .unwrap_or_else(|| "Giáo viên đã khóa màn hình.".to_string());

        let font_name = to_wide("Segoe UI");
        let title_font = CreateFontW(
            scale(38),
            0,
            0,
            0,
            700,
            0,
            0,
            0,
            1,
            0,
            0,
            0,
            0,
            font_name.as_ptr(),
        );
        let body_font = CreateFontW(
            scale(24),
            0,
            0,
            0,
            600,
            0,
            0,
            0,
            1,
            0,
            0,
            0,
            0,
            font_name.as_ptr(),
        );
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, 0x003B_291E);

        let old_font = SelectObject(hdc, title_font);
        let mut title_rc = Rect {
            left: card.left + scale(20),
            top: card.top + scale(28),
            right: card.right - scale(20),
            bottom: card.top + scale(86),
        };
        let title_str = format!("QLPM-AI v{} — MÀN HÌNH ĐÃ KHÓA", env!("CARGO_PKG_VERSION"));
        let title_w = to_wide(&title_str);
        DrawTextW(
            hdc,
            title_w.as_ptr(),
            -1,
            &mut title_rc,
            DT_CENTER | DT_WORDBREAK,
        );

        SelectObject(hdc, body_font);
        let mut body_rc = Rect {
            left: card.left + scale(24),
            top: card.top + scale(96),
            right: card.right - scale(24),
            bottom: card.bottom - scale(52),
        };
        let msg_w = to_wide(&msg_text);
        DrawTextW(
            hdc,
            msg_w.as_ptr(),
            -1,
            &mut body_rc,
            DT_CENTER | DT_WORDBREAK,
        );

        SetTextColor(hdc, 0x0000_4A9A);
        let mut hint_rc = Rect {
            left: card.left + scale(24),
            top: card.bottom - scale(44),
            right: card.right - scale(24),
            bottom: card.bottom - scale(12),
        };
        let hint_w = to_wide("GV mở khóa khẩn cấp: Ctrl+Alt+Shift+U");
        DrawTextW(hdc, hint_w.as_ptr(), -1, &mut hint_rc, DT_CENTER);

        SelectObject(hdc, old_font);
        DeleteObject(title_font);
        DeleteObject(body_font);
        EndPaint(hwnd, &ps);
    }

    unsafe fn set_hook_enabled(enable: bool) {
        let Some(cell) = GLOBAL_UI.get() else {
            return;
        };
        if enable {
            let already = cell
                .lock()
                .map(|state| state.hook_handle != 0)
                .unwrap_or(true);
            if already {
                return;
            }
            // Install WITHOUT holding GLOBAL_UI: the hook proc itself locks it.
            let hmod = GetModuleHandleW(null());
            let hhk = SetWindowsHookExW(WH_KEYBOARD_LL, keyboard_hook_proc, hmod, 0);
            if hhk.is_null() {
                // Hook failed (N9): overlay still shows; emergency unlock via the
                // prompt remains reachable only if the hook works, so log loudly.
                super::log_unlock_event(
                    "CẢNH BÁO: không cài được hook bàn phím khóa màn hình (SetWindowsHookExW trả NULL).",
                );
                return;
            }
            let mut duplicate = 0isize;
            if let Ok(mut state) = cell.lock() {
                if state.hook_handle == 0 {
                    state.hook_handle = hhk as isize;
                } else {
                    duplicate = hhk as isize;
                }
            }
            if duplicate != 0 {
                UnhookWindowsHookEx(duplicate as HHOOK);
            }
        } else {
            // Take the handle out, drop the lock, then unhook.
            let handle = cell
                .lock()
                .map(|mut state| std::mem::take(&mut state.hook_handle))
                .unwrap_or(0);
            if handle != 0 {
                UnhookWindowsHookEx(handle as HHOOK);
            }
        }
    }

    /// DPI của màn hình chứa cửa sổ cha (overlay khóa) qua
    /// `GetDeviceCaps(LOGPIXELSX)` — có trên mọi Windows, không cần
    /// import tĩnh `GetDpiForWindow` (Windows 10 1607+). Tiến trình
    /// đã per-monitor DPI aware nên DC trả DPI thật của màn hình.
    unsafe fn prompt_dpi(parent: HWND) -> u32 {
        const LOGPIXELSX: i32 = 88;
        let hdc = GetDC(parent);
        if hdc.is_null() {
            return 96;
        }
        let dpi = GetDeviceCaps(hdc, LOGPIXELSX);
        ReleaseDC(parent, hdc);
        if dpi > 0 {
            dpi as u32
        } else {
            96
        }
    }

    unsafe fn show_password_prompt(parent: HWND) {
        let Some(cell) = GLOBAL_UI.get() else {
            return;
        };
        let existing = cell.lock().map(|state| state.prompt_hwnd).unwrap_or(0);
        if existing != 0 {
            SetForegroundWindow(existing as HWND);
            return;
        }
        let hinst = GetModuleHandleW(null());
        let cls = to_wide("QLPM_UnlockPromptClass");
        let title = to_wide("Mở khóa khẩn cấp — Mật khẩu GV");
        // Bố cục thiết kế ở 96 DPI, scale theo DPI thật: tiến trình
        // per-monitor DPI aware mà hộp thoại giữ nguyên 460x240 thì
        // trên màn hình 150-200% chữ/nút nhỏ và chật.
        let dpi = prompt_dpi(parent);
        let scale = |value: i32| super::scale_for_dpi(value, dpi);
        let (dlg_w, dlg_h) = (scale(460), scale(240));
        let (vx, vy, vw, vh) = virtual_screen_bounds();
        let px = vx + (vw - dlg_w) / 2;
        let py = vy + (vh - dlg_h) / 2;

        let dlg = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            cls.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED | WS_CAPTION | WS_VISIBLE,
            px,
            py,
            dlg_w,
            dlg_h,
            parent,
            null_mut(),
            hinst,
            null_mut(),
        );
        if dlg.is_null() {
            // Không tạo được prompt: reset cờ verify độc lập để không
            // kẹt trạng thái của prompt trước.
            if let Ok(mut state) = cell.lock() {
                state.prompt_verify.destroy_prompt();
            }
            return;
        }
        // Font Segoe UI theo DPI gắn bằng WM_SETFONT cho từng
        // control (không gắn thì control dùng font hệ thống mặc
        // định nhỏ, không scale). Font sống trong GLOBAL_UI tới
        // WM_NCDESTROY của prompt.
        let font_name = to_wide("Segoe UI");
        let font = CreateFontW(
            super::prompt_font_height_for_dpi(dpi),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            0,
            0,
            font_name.as_ptr(),
        );
        if let Ok(mut state) = cell.lock() {
            state.prompt_hwnd = dlg as isize;
            if state.prompt_font != 0 {
                DeleteObject(state.prompt_font as HGDIOBJ);
            }
            state.prompt_font = font as isize;
            state.prompt_verify.begin_prompt();
        }
        let apply_font = |hwnd: HWND| {
            if !font.is_null() && !hwnd.is_null() {
                SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
            }
        };

        let static_cls = to_wide("STATIC");
        let label = to_wide("Nhập mật khẩu giáo viên để mở khóa tại chỗ:");
        let label_hwnd = CreateWindowExW(
            0,
            static_cls.as_ptr(),
            label.as_ptr(),
            WS_CHILD | WS_VISIBLE,
            scale(18),
            scale(14),
            scale(412),
            scale(54),
            dlg,
            ID_LBL_STATUS as HMENU,
            hinst,
            null_mut(),
        );
        apply_font(label_hwnd);

        let edit_cls = to_wide("EDIT");
        let empty = to_wide("");
        let edit = CreateWindowExW(
            0,
            edit_cls.as_ptr(),
            empty.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | ES_PASSWORD | ES_AUTOHSCROLL,
            scale(18),
            scale(76),
            scale(412),
            scale(30),
            dlg,
            ID_PWD_EDIT as HMENU,
            hinst,
            null_mut(),
        );
        apply_font(edit);

        let btn_cls = to_wide("BUTTON");
        let ok_txt = to_wide("Mở khóa");
        let ok_btn = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            ok_txt.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
            scale(222),
            scale(122),
            scale(100),
            scale(34),
            dlg,
            ID_BTN_OK as HMENU,
            hinst,
            null_mut(),
        );
        apply_font(ok_btn);
        let cancel_txt = to_wide("Hủy");
        let cancel_btn = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            cancel_txt.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            scale(332),
            scale(122),
            scale(98),
            scale(34),
            dlg,
            ID_BTN_CANCEL as HMENU,
            hinst,
            null_mut(),
        );
        apply_font(cancel_btn);
        SetForegroundWindow(dlg);
        SetFocus(edit);
    }

    unsafe extern "system" fn prompt_wnd_proc(
        hwnd: HWND,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        // Kết quả verify đóng gói: w_param = mã | (generation << 3),
        // l_param = số giây chờ. Mã: 0 mở được, 1 sai mật khẩu,
        // 2 chưa cấu hình, 3 đang bị giới hạn thử.
        fn verify_in_flight() -> bool {
            GLOBAL_UI
                .get()
                .and_then(|cell| {
                    cell.lock()
                        .ok()
                        .map(|state| state.prompt_verify.verify_in_flight())
                })
                .unwrap_or(false)
        }
        fn set_controls_enabled(hwnd: HWND, enabled: bool) {
            let flag = if enabled { 1 } else { 0 };
            unsafe {
                EnableWindow(GetDlgItem(hwnd, ID_PWD_EDIT as i32), flag);
                EnableWindow(GetDlgItem(hwnd, ID_BTN_OK as i32), flag);
                EnableWindow(GetDlgItem(hwnd, ID_BTN_CANCEL as i32), flag);
            }
        }
        fn set_status(hwnd: HWND, text: &str) {
            let wide = to_wide(text);
            unsafe {
                SetWindowTextW(GetDlgItem(hwnd, ID_LBL_STATUS as i32), wide.as_ptr());
            }
        }

        match msg {
            WM_COMMAND => {
                let id = w_param & 0xFFFF;
                if id == ID_BTN_CANCEL || id == 2 {
                    // Đang kiểm chứng thì không hủy/đóng được: hủy rồi
                    // mở lại prompt để thử chồng là đường lách throttle.
                    if verify_in_flight() {
                        return 0;
                    }
                    DestroyWindow(hwnd);
                    return 0;
                }
                if id == ID_BTN_OK || id == 1 {
                    if verify_in_flight() {
                        return 0;
                    }
                    let edit = GetDlgItem(hwnd, ID_PWD_EDIT as i32);
                    let mut buf = [0u16; 256];
                    let len = GetWindowTextW(edit, buf.as_mut_ptr(), 255).max(0) as usize;
                    let candidate = String::from_utf16_lossy(&buf[..len]);

                    // Clone the inner Arc out; never hold GLOBAL_UI while verifying
                    // the password or calling any WinAPI (C5). begin_verify
                    // giữ cờ + generation nguyên tử: thử chồng bị từ chối.
                    let (inner, generation) = match GLOBAL_UI.get().and_then(|cell| {
                        cell.lock().ok().and_then(|mut state| {
                            state
                                .prompt_verify
                                .begin_verify()
                                .map(|generation| (Arc::clone(&state.inner), generation))
                        })
                    }) {
                        Some(pair) => pair,
                        None => return 0,
                    };
                    KillTimer(hwnd, 1);
                    set_controls_enabled(hwnd, false);
                    set_status(hwnd, "Đang kiểm tra mật khẩu…");
                    let prompt_hwnd = hwnd as isize;
                    let spawned = thread::Builder::new()
                        .name("qlpm-unlock-verify".to_string())
                        .spawn(move || {
                            let (code, wait_secs) = match inner.attempt_emergency_unlock(&candidate)
                            {
                                UnlockOutcome::Unlocked(cb) => {
                                    if let Some(cb) = cb {
                                        cb();
                                    }
                                    (0usize, 0isize)
                                }
                                UnlockOutcome::WrongPassword { wait } => {
                                    (1usize, wait_secs_ceil(wait).max(1) as isize)
                                }
                                UnlockOutcome::Throttled { wait } => {
                                    (3usize, wait_secs_ceil(wait).max(1) as isize)
                                }
                                UnlockOutcome::NoPasswordConfigured => (2usize, 0isize),
                            };
                            unsafe {
                                PostMessageW(
                                    prompt_hwnd as HWND,
                                    WM_QLPM_UNLOCK_RESULT,
                                    code | (generation << 3),
                                    wait_secs,
                                );
                            }
                        });
                    if spawned.is_err() {
                        if let Some(cell) = GLOBAL_UI.get() {
                            if let Ok(mut state) = cell.lock() {
                                state.prompt_verify.finish_verify(generation);
                            }
                        }
                        set_controls_enabled(hwnd, true);
                        set_status(
                            hwnd,
                            "Không kiểm tra được mật khẩu lúc này. Em chờ một lát rồi thử lại nhé.",
                        );
                    }
                    return 0;
                }
            }
            WM_QLPM_UNLOCK_RESULT => {
                let code = w_param & 0x7;
                let generation = w_param >> 3;
                // Chỉ kết quả đúng generation đang verify mới reset cờ
                // và được xử lý; kết quả của prompt cũ đã bị hủy (mở
                // khóa từ xa, HWND có thể tái dùng) bị bỏ qua và không
                // xóa cờ của prompt hiện tại.
                let still_current = GLOBAL_UI
                    .get()
                    .and_then(|cell| {
                        cell.lock()
                            .ok()
                            .map(|mut state| state.prompt_verify.finish_verify(generation))
                    })
                    .unwrap_or(false);
                if !still_current {
                    return 0;
                }
                match code {
                    0 => {
                        // attempt_emergency_unlock đã đồng bộ overlay và
                        // chạy callback trên luồng verify.
                        DestroyWindow(hwnd);
                    }
                    1 | 3 => {
                        let secs = l_param.max(1);
                        // Khóa ô nhập + nút Mở khóa trong suốt thời gian
                        // chờ throttle (kể cả lockout 300 giây); Hủy vẫn
                        // bấm được vì throttle nằm trong LockInner, đóng/
                        // mở lại prompt không qua mặt được. Hết chờ,
                        // timer mở lại ô nhập ngay trên prompt này.
                        EnableWindow(GetDlgItem(hwnd, ID_PWD_EDIT as i32), 0);
                        EnableWindow(GetDlgItem(hwnd, ID_BTN_OK as i32), 0);
                        EnableWindow(GetDlgItem(hwnd, ID_BTN_CANCEL as i32), 1);
                        SetTimer(hwnd, 1, (secs as u32).saturating_mul(1000), null_mut());
                        if code == 1 {
                            set_status(
                                hwnd,
                                &format!(
                                    "Mật khẩu không đúng. Chờ {secs} giây rồi thử lại. Nếu quên mật khẩu, báo giáo viên mở khóa từ máy chủ."
                                ),
                            );
                        } else {
                            set_status(
                                hwnd,
                                &format!(
                                    "Đã thử sai nhiều lần nên tạm khóa ô nhập. Chờ {secs} giây rồi thử lại, hoặc báo giáo viên mở khóa từ máy chủ."
                                ),
                            );
                        }
                    }
                    _ => {
                        set_controls_enabled(hwnd, true);
                        set_status(
                            hwnd,
                            "Máy chưa cấu hình mật khẩu mở khóa khẩn cấp. Liên hệ giáo viên để mở khóa từ máy chủ.",
                        );
                    }
                }
                return 0;
            }
            WM_TIMER => {
                // Hết thời gian chờ throttle: mở lại ô nhập/nút.
                KillTimer(hwnd, 1);
                if !verify_in_flight() {
                    set_controls_enabled(hwnd, true);
                    set_status(hwnd, "Nhập mật khẩu giáo viên để mở khóa tại chỗ:");
                    SetFocus(GetDlgItem(hwnd, ID_PWD_EDIT as i32));
                }
                return 0;
            }
            WM_CLOSE => {
                if verify_in_flight() {
                    return 0;
                }
                DestroyWindow(hwnd);
                return 0;
            }
            WM_DESTROY => {
                KillTimer(hwnd, 1);
                if let Some(cell) = GLOBAL_UI.get() {
                    if let Ok(mut state) = cell.lock() {
                        if state.prompt_hwnd == hwnd as isize {
                            state.prompt_hwnd = 0;
                        }
                        // Reset độc lập với prompt_hwnd: mở khóa từ xa
                        // đã lấy prompt_hwnd ra (đặt 0) trước
                        // DestroyWindow, nên điều kiện trùng HWND ở
                        // trên không được phép chặn việc reset cờ
                        // verify/vô hiệu kết quả còn đang bay.
                        state.prompt_verify.destroy_prompt();
                    }
                }
                return 0;
            }
            WM_NCDESTROY => {
                // Thông điệp cuối của prompt, control con đã hủy:
                // giải phóng font WM_SETFONT đã gắn. Chỉ xóa font
                // của chính prompt này (prompt_hwnd đã về 0 ở
                // WM_DESTROY hoặc vẫn trùng HWND này).
                let font = GLOBAL_UI
                    .get()
                    .and_then(|cell| {
                        cell.lock().ok().and_then(|mut state| {
                            if state.prompt_hwnd == 0 || state.prompt_hwnd == hwnd as isize {
                                Some(std::mem::take(&mut state.prompt_font))
                            } else {
                                None
                            }
                        })
                    })
                    .unwrap_or(0);
                if font != 0 {
                    DeleteObject(font as HGDIOBJ);
                }
                return DefWindowProcW(hwnd, msg, w_param, l_param);
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, w_param, l_param)
    }

    unsafe extern "system" fn overlay_wnd_proc(
        hwnd: HWND,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        match msg {
            WM_PAINT => {
                paint_overlay(hwnd);
                return 0;
            }
            WM_CLOSE => {
                // Ignore Alt+F4 / close requests while locked.
                return 0;
            }
            WM_QLPM_SYNC_LOCK => {
                let locked = w_param != 0;
                if locked {
                    let (x, y, w, h) = virtual_screen_bounds();
                    SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_SHOWWINDOW);
                    ShowWindow(hwnd, SW_SHOW);
                    InvalidateRect(hwnd, null(), 1);
                    UpdateWindow(hwnd);
                    SetForegroundWindow(hwnd);
                    set_hook_enabled(true);
                    if let Some(cell) = GLOBAL_UI.get() {
                        if let Ok(state) = cell.lock() {
                            state.inner.overlay_visible.store(true, Ordering::SeqCst);
                        }
                    }
                } else {
                    set_hook_enabled(false);
                    // C5: take prompt_hwnd OUT and drop the mutex before
                    // DestroyWindow. DestroyWindow on this thread synchronously
                    // sends WM_DESTROY to prompt_wnd_proc, which locks GLOBAL_UI;
                    // holding it here self-deadlocked the UI thread forever.
                    let prompt = GLOBAL_UI
                        .get()
                        .and_then(|cell| {
                            cell.lock().ok().map(|mut state| {
                                // Reset verify độc lập ngay tại đây,
                                // không chờ WM_DESTROY (DestroyWindow
                                // có thể thất bại/HWND đã chết).
                                state.prompt_verify.destroy_prompt();
                                std::mem::take(&mut state.prompt_hwnd)
                            })
                        })
                        .unwrap_or(0);
                    if prompt != 0 {
                        DestroyWindow(prompt as HWND);
                    }
                    ShowWindow(hwnd, SW_HIDE);
                    if let Some(cell) = GLOBAL_UI.get() {
                        if let Ok(state) = cell.lock() {
                            state.inner.overlay_visible.store(false, Ordering::SeqCst);
                        }
                    }
                }
                return 0;
            }
            WM_QLPM_SHOW_PROMPT => {
                show_password_prompt(hwnd);
                return 0;
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                // Đổi độ phân giải/màn hình/DPI khi đang khóa: overlay
                // phải phủ lại toàn bộ màn hình ảo, không để lộ vùng
                // desktop ngoài overlay.
                let locked = GLOBAL_UI
                    .get()
                    .and_then(|cell| {
                        cell.lock()
                            .ok()
                            .map(|state| state.inner.locked.load(Ordering::SeqCst))
                    })
                    .unwrap_or(false);
                if locked {
                    let (x, y, w, h) = virtual_screen_bounds();
                    SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_SHOWWINDOW);
                    ShowWindow(hwnd, SW_SHOW);
                    InvalidateRect(hwnd, null(), 1);
                    UpdateWindow(hwnd);
                }
                return 0;
            }
            WM_DESTROY => {
                set_hook_enabled(false);
                PostQuitMessage(0);
                return 0;
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, w_param, l_param)
    }

    pub fn ensure_lock_thread(inner: Arc<LockInner>) {
        let cell = GLOBAL_UI.get_or_init(|| {
            Mutex::new(GlobalUiState {
                inner: Arc::clone(&inner),
                overlay_hwnd: 0,
                prompt_hwnd: 0,
                prompt_font: 0,
                hook_handle: 0,
                prompt_verify: PromptVerifyTracker::new(),
            })
        });
        // Always point the UI at the latest (shared) inner and, if the overlay
        // already exists, re-sync it with the current desired state (C6).
        let existing_overlay = cell
            .lock()
            .map(|mut state| {
                state.inner = Arc::clone(&inner);
                state.overlay_hwnd
            })
            .unwrap_or(0);
        if existing_overlay != 0 {
            let locked = inner.locked.load(Ordering::SeqCst);
            unsafe {
                PostMessageW(
                    existing_overlay as HWND,
                    WM_QLPM_SYNC_LOCK,
                    usize::from(locked),
                    0,
                );
            }
        }

        if THREAD_STARTED.swap(true, Ordering::SeqCst) {
            return;
        }

        let spawn_res = thread::Builder::new()
            .name("qlpm-screen-lock-ui".to_string())
            .spawn(move || unsafe {
                let hinst = GetModuleHandleW(null());
                let overlay_cls = to_wide("QLPM_LockOverlayClass");
                let prompt_cls = to_wide("QLPM_UnlockPromptClass");

                let wc_overlay = WndClassExW {
                    cb_size: std::mem::size_of::<WndClassExW>() as u32,
                    style: 0,
                    lpfn_wnd_proc: overlay_wnd_proc,
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance: hinst,
                    h_icon: null_mut(),
                    h_cursor: null_mut(),
                    hbr_background: null_mut(),
                    lpsz_menu_name: null(),
                    lpsz_class_name: overlay_cls.as_ptr(),
                    h_icon_sm: null_mut(),
                };
                RegisterClassExW(&wc_overlay);

                let wc_prompt = WndClassExW {
                    cb_size: std::mem::size_of::<WndClassExW>() as u32,
                    style: 0,
                    lpfn_wnd_proc: prompt_wnd_proc,
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance: hinst,
                    h_icon: null_mut(),
                    h_cursor: null_mut(),
                    hbr_background: CreateSolidBrush(0x00F9_F7F3),
                    lpsz_menu_name: null(),
                    lpsz_class_name: prompt_cls.as_ptr(),
                    h_icon_sm: null_mut(),
                };
                RegisterClassExW(&wc_prompt);

                let (x, y, w, h) = virtual_screen_bounds();
                let title = to_wide("QLPM-AI Lock");
                let hwnd = CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                    overlay_cls.as_ptr(),
                    title.as_ptr(),
                    WS_POPUP,
                    x,
                    y,
                    w,
                    h,
                    null_mut(),
                    null_mut(),
                    hinst,
                    null_mut(),
                );
                if hwnd.is_null() {
                    // Allow a later retry instead of believing a dead thread (N9).
                    inner.overlay_visible.store(false, Ordering::SeqCst);
                    THREAD_STARTED.store(false, Ordering::SeqCst);
                    return;
                }

                if let Some(c) = GLOBAL_UI.get() {
                    if let Ok(mut state) = c.lock() {
                        state.overlay_hwnd = hwnd as isize;
                    }
                }
                // Sync whatever state was requested before the window existed.
                PostMessageW(
                    hwnd,
                    WM_QLPM_SYNC_LOCK,
                    usize::from(inner.locked.load(Ordering::SeqCst)),
                    0,
                );

                let mut msg: Msg = std::mem::zeroed();
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    let prompt = GLOBAL_UI
                        .get()
                        .and_then(|c| c.lock().ok().map(|s| s.prompt_hwnd))
                        .unwrap_or(0);
                    if prompt != 0 && IsDialogMessageW(prompt as HWND, &mut msg) != 0 {
                        continue;
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                // UI thread ended: clear handles so a later ensure can restart it.
                if let Some(c) = GLOBAL_UI.get() {
                    if let Ok(mut state) = c.lock() {
                        state.overlay_hwnd = 0;
                        state.prompt_hwnd = 0;
                        let old_font = std::mem::take(&mut state.prompt_font);
                        if old_font != 0 {
                            DeleteObject(old_font as HGDIOBJ);
                        }
                        state.hook_handle = 0;
                        state.prompt_verify.destroy_prompt();
                    }
                }
                inner.overlay_visible.store(false, Ordering::SeqCst);
                THREAD_STARTED.store(false, Ordering::SeqCst);
            });
        if spawn_res.is_err() {
            THREAD_STARTED.store(false, Ordering::SeqCst);
        }
    }

    /// Notify the GLOBAL overlay window (C6) — never a per-session HWND copy, which
    /// was 0 for every controller created after the first reconnect.
    pub fn notify_state_changed(inner: &Arc<LockInner>, locked: bool) {
        let overlay = GLOBAL_UI
            .get()
            .and_then(|cell| {
                cell.lock().ok().map(|mut state| {
                    state.inner = Arc::clone(inner);
                    state.overlay_hwnd
                })
            })
            .unwrap_or(0);
        if overlay != 0 {
            unsafe {
                PostMessageW(overlay as HWND, WM_QLPM_SYNC_LOCK, usize::from(locked), 0);
            }
        }
        // overlay == 0: UI thread not up yet; ensure_lock_thread syncs the desired
        // state as soon as the window is created.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qlpm_common::password::hash_password;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn screen_lock_tracks_state_and_verifies_emergency_password() {
        let hash = hash_password("GV_Unlock#1").unwrap();
        let ctrl = ScreenLockController::new(hash, false);
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = Arc::clone(&hits);
        ctrl.set_on_emergency_unlock(move || {
            hits_clone.fetch_add(1, Ordering::SeqCst);
        });

        assert!(!ctrl.is_locked());
        ctrl.set_locked(true, "Chú ý nghe giảng").unwrap();
        assert!(ctrl.is_locked());
        assert_eq!(ctrl.current_message(), "Chú ý nghe giảng");

        assert!(!ctrl.try_emergency_unlock("sai-mat-khau"));
        assert!(ctrl.is_locked());
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        // The failed attempt imposes a 1 s wait; a correct password inside the
        // wait is still refused (rate limit applies to every attempt).
        assert!(!ctrl.try_emergency_unlock("GV_Unlock#1"));
        assert!(ctrl.is_locked());
    }

    #[test]
    fn emergency_unlock_succeeds_without_prior_failures() {
        let hash = hash_password("GV_Unlock#1").unwrap();
        let ctrl = ScreenLockController::new(hash, false);
        ctrl.set_locked(true, "Khóa").unwrap();
        assert!(ctrl.try_emergency_unlock("GV_Unlock#1"));
        assert!(!ctrl.is_locked());
    }

    #[test]
    fn locking_without_password_hash_is_refused() {
        // C12: no emergency password -> remote lock must be refused, not applied.
        let ctrl = ScreenLockController::new(String::new(), false);
        assert!(ctrl.set_locked(true, "Khóa").is_err());
        assert!(!ctrl.is_locked());
        assert!(!ctrl.desired_locked());
        // Unlocking is always allowed.
        assert!(ctrl.set_locked(false, "").is_ok());
        assert!(!ctrl.try_emergency_unlock("bat-ky"));
    }

    #[test]
    fn unlock_throttle_backs_off_and_locks_out() {
        let t0 = Instant::now();
        let mut th = UnlockThrottle::new();
        assert!(th.check(t0).is_ok());

        // Waits grow 1, 2, 4, 8 s; the 5th failure inside 5 minutes locks out.
        let mut now = t0;
        for expected in [1u64, 2, 4, 8] {
            let wait = th.record_failure(now);
            assert_eq!(wait, Duration::from_secs(expected));
            assert!(th.check(now).is_err());
            now += wait;
            assert!(th.check(now).is_ok());
        }
        let wait = th.record_failure(now);
        assert_eq!(wait, UNLOCK_LOCKOUT);
        assert!(th.is_locked_out(now));
        assert!(th.check(now + Duration::from_secs(60)).is_err());
        // After serving the lockout the slate is clean.
        let after = now + UNLOCK_LOCKOUT + Duration::from_secs(1);
        assert!(th.check(after).is_ok());
        assert!(!th.is_locked_out(after));

        // Success resets the exponential ladder.
        th.record_failure(after);
        th.record_success();
        assert_eq!(
            th.record_failure(after),
            Duration::from_secs(1),
            "ladder must restart after a success"
        );
    }

    #[test]
    fn unlock_throttle_wait_is_capped() {
        let mut th = UnlockThrottle::new();
        let mut now = Instant::now();
        // Space failures beyond the 5-minute window so lockout never triggers;
        // the consecutive-failure ladder still caps at MAX_UNLOCK_WAIT.
        let mut last = Duration::ZERO;
        for _ in 0..10 {
            last = th.record_failure(now);
            now += UNLOCK_FAILURE_WINDOW + Duration::from_secs(1);
        }
        assert_eq!(last, MAX_UNLOCK_WAIT);
    }

    #[test]
    fn unlock_throttle_reservation_blocks_parallel_attempts() {
        let mut throttle = UnlockThrottle::new();
        let now = Instant::now();
        assert!(throttle.check_and_reserve(now).is_ok());
        // Lần thử chồng lên trong lúc PBKDF2 đang chạy bị từ chối.
        assert!(throttle.check_and_reserve(now).is_err());
        let wait = throttle.record_failure(Instant::now());
        throttle.finish_attempt();
        // Sau thất bại vẫn phải chờ hết mốc throttle mới thử tiếp được.
        assert!(wait >= Duration::from_secs(1));
        assert!(throttle.check_and_reserve(Instant::now()).is_err());
        assert!(throttle
            .check_and_reserve(Instant::now() + wait + Duration::from_millis(10))
            .is_ok());
        throttle.finish_attempt();
    }

    #[test]
    fn prompt_verify_reset_independent_of_hwnd() {
        let mut tracker = PromptVerifyTracker::new();
        let gen = tracker.begin_prompt();
        assert_eq!(tracker.begin_verify(), Some(gen));
        assert!(tracker.verify_in_flight());
        // Không thử chồng.
        assert_eq!(tracker.begin_verify(), None);
        // Mở khóa từ xa hủy prompt trong lúc verify đang bay: reset
        // độc lập, kết quả cũ quay lại bị bỏ qua.
        tracker.destroy_prompt();
        assert!(!tracker.verify_in_flight());
        assert!(!tracker.finish_verify(gen), "kết quả cũ không còn hiệu lực");
        // Prompt mới verify được ngay; kết quả cũ không xóa cờ mới.
        let gen2 = tracker.begin_prompt();
        assert_eq!(tracker.begin_verify(), Some(gen2));
        assert!(!tracker.finish_verify(gen));
        assert!(tracker.verify_in_flight(), "cờ của prompt mới giữ nguyên");
        assert!(tracker.finish_verify(gen2));
        assert!(!tracker.verify_in_flight());
    }

    #[test]
    fn wait_secs_rounds_up_not_down() {
        assert_eq!(wait_secs_ceil(Duration::ZERO), 0);
        assert_eq!(wait_secs_ceil(Duration::from_millis(1)), 1);
        assert_eq!(wait_secs_ceil(Duration::from_secs(1)), 1);
        // 1,2 giây phải báo/đặt timer 2 giây, không mở ô nhập sớm.
        assert_eq!(wait_secs_ceil(Duration::from_millis(1_200)), 2);
        assert_eq!(wait_secs_ceil(Duration::from_millis(59_999)), 60);
        assert_eq!(wait_secs_ceil(UNLOCK_LOCKOUT), 300);
    }

    #[test]
    fn verify_emergency_password_for_reports_wait_and_throttle() {
        let hash = hash_password("GV_Unlock#1").unwrap();
        let ctrl = ScreenLockController::new(hash, false);
        // Sai: báo thời gian chờ tăng dần, không mở gì.
        match ctrl.verify_emergency_password_for("sai", "kiosk thi") {
            EmergencyVerify::Wrong { wait } => assert!(wait >= Duration::from_secs(1)),
            other => panic!("sai mật khẩu phải là Wrong, nhận {other:?}"),
        }
        // Thử lại ngay (kể cả đúng) bị throttle chặn.
        match ctrl.verify_emergency_password_for("GV_Unlock#1", "kiosk thi") {
            EmergencyVerify::Throttled { wait } => assert!(wait > Duration::ZERO),
            other => panic!("thử trong lúc chờ phải là Throttled, nhận {other:?}"),
        }
        // Controller mới (chưa sai lần nào): đúng thì Matched và
        // không tự đổi trạng thái khóa màn hình.
        let hash = hash_password("GV_Unlock#1").unwrap();
        let ctrl = ScreenLockController::new(hash, false);
        ctrl.set_locked(true, "Khóa").unwrap();
        assert_eq!(
            ctrl.verify_emergency_password_for("GV_Unlock#1", "kiosk thi"),
            EmergencyVerify::Matched
        );
        assert!(
            ctrl.is_locked(),
            "kiểm chứng cho bề mặt khác không mở khóa màn hình"
        );
    }

    #[test]
    fn verify_emergency_password_for_without_hash_is_refused() {
        let ctrl = ScreenLockController::new(String::new(), false);
        assert_eq!(
            ctrl.verify_emergency_password_for("bat-ky", "kiosk thi"),
            EmergencyVerify::NoPasswordConfigured
        );
    }

    #[test]
    fn prompt_layout_and_font_scale_with_dpi() {
        // 96 DPI: giữ nguyên bố cục thiết kế.
        assert_eq!(scale_for_dpi(460, 96), 460);
        assert_eq!(scale_for_dpi(240, 96), 240);
        // 144 DPI (150%) và 192 DPI (200%): scale tương ứng.
        assert_eq!(scale_for_dpi(460, 144), 690);
        assert_eq!(scale_for_dpi(460, 192), 920);
        assert_eq!(scale_for_dpi(18, 144), 27);
        // DPI bất thường bị kẹp, không vỡ bố cục.
        assert_eq!(scale_for_dpi(460, 0), scale_for_dpi(460, 72));
        assert_eq!(scale_for_dpi(460, 10_000), scale_for_dpi(460, 480));
        // Font 11pt: chiều cao âm, lớn dần theo DPI.
        assert_eq!(prompt_font_height_for_dpi(96), -15);
        assert_eq!(prompt_font_height_for_dpi(144), -22);
        assert_eq!(prompt_font_height_for_dpi(192), -29);
    }
}
