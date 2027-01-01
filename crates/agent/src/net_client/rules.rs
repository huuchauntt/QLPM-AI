use super::*;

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
    pub(super) fn safeguard_toggles(self) -> SafeGuardRuleToggles {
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
    pub(super) fn effective_scope(self) -> Option<BrowserLockScope> {
        effective_browser_scope(self.internet_lock, self.coccoc_lock)
    }
}

pub(super) fn effective_browser_scope(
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
pub(super) fn reconcile_browser_lock_with_ops(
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
                format!(
                    "Subnet máy giáo viên đã đổi nên áp dụng lại {}: {msg}",
                    scope.label()
                ),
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
pub(super) fn reconcile_browser_lock(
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

pub(super) fn on_off(value: bool) -> &'static str {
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
pub(super) fn set_rules_ack_summary(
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
        (true, Some(_)) => "internet_lock=bật theo yêu cầu nhưng CHƯA áp dụng được".to_string(),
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
    let sensitive_part = if rules.sensitive_keywords
        && execute_os_actions
        && !background_scanner_running
    {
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

pub(super) const MAX_QUEUED_VIOLATIONS: usize = 64;

/// Process-wide classroom-rules state: desired rules (default locks ON),
/// actually-applied browser lock, the Always-On SafeGuard scanner flag,
/// forgiven/cooldown bookkeeping and queued violations. One instance lives
/// for the whole worker process, so enforcement starts at agent startup —
/// before/without a teacher connection — survives reconnects (a teacher
/// turning a rule off stays off across a dropped session until they turn
/// it back on), and only a teacher `SetRules` packet changes the desired
/// state. Nothing here asks the student anything.
pub struct SharedRulesState {
    pub(super) desired: Mutex<ClassroomRules>,
    pub(super) applied_browser: Mutex<Option<AppliedBrowserLock>>,
    pub(super) applied_subnet: Mutex<String>,
    /// Serializes browser-lock OS transitions (startup default apply vs a
    /// teacher packet) so firewall/registry operations never interleave.
    pub(super) reconcile_lock: Mutex<()>,
    pub(super) safeguard_running: AtomicBool,
    pub(super) forgiven: Mutex<ForgivenRules>,
    pub(super) recent_violations: Mutex<Vec<(String, String)>>,
    pub(super) queued_violations: Mutex<Vec<QueuedViolation>>,
    pub(super) student_name: Mutex<String>,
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
        *self
            .applied_browser
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    pub fn safeguard_running(&self) -> bool {
        self.safeguard_running.load(Ordering::SeqCst)
    }

    pub fn set_student_name(&self, name: &str) {
        *self.student_name.lock().unwrap_or_else(|e| e.into_inner()) = name.to_string();
    }

    pub(super) fn student_name(&self) -> String {
        self.student_name
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Teacher unlock forgives recent rule+title pairs for 10 minutes (C7).
    pub fn forgive_recent(&self) {
        let now = Instant::now();
        if let (Ok(mut forgiven), Ok(recent)) =
            (self.forgiven.lock(), self.recent_violations.lock())
        {
            for (rule, title) in recent.iter() {
                forgiven.forgive(rule, title, now);
            }
        }
    }

    pub fn drain_queued_violations(&self) -> Vec<QueuedViolation> {
        std::mem::take(
            &mut *self
                .queued_violations
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
        )
    }

    /// Đưa violation chưa gửi được (hàng đợi ghi đầy) trở lại đầu hàng
    /// đợi để nhịp sau gửi tiếp, thay vì mất cảnh báo.
    pub(super) fn requeue_violations(&self, violations: Vec<QueuedViolation>) {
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

    pub(super) fn queue_violation(&self, violation: QueuedViolation) {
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
        let _guard = self
            .reconcile_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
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
                *self
                    .applied_browser
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = applied;
                *self
                    .applied_subnet
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = subnet.to_string();
                (true, msg)
            }
            Err((applied, err)) => {
                // If the proven applied scope already equals the desired
                // scope, the (re)apply ran against this subnet; record it
                // so a retry does not force-reapply and re-kill browsers.
                if applied.map(|a| a.effective_scope()) == Some(desired_scope(desired)) {
                    *self
                        .applied_subnet
                        .lock()
                        .unwrap_or_else(|e| e.into_inner()) = subnet.to_string();
                }
                *self
                    .applied_browser
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = applied;
                (false, err)
            }
        }
    }
}

pub(super) fn desired_scope(rules: ClassroomRules) -> Option<BrowserLockScope> {
    effective_browser_scope(rules.internet_lock, rules.coccoc_lock)
}
