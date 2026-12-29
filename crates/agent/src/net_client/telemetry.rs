use super::*;

use std::sync::atomic::AtomicU64;
use std::sync::OnceLock;

/// Snapshot of running processes + foreground window shared between `qlpm-agent-safeguard`
/// (single producer) and `qlpm-agent-bg` (consumer), avoiding duplicate Win32 snapshots.
#[derive(Debug, Clone)]
pub struct ProcessSample {
    pub seq: u64,
    pub captured_at: Instant,
    pub foreground_pid: Option<u32>,
    pub active_app: String,
    pub window_title: String,
    pub visible_apps: Vec<String>,
}

/// Thread-safe cache holding the newest [`ProcessSample`] with a max-age fallback helper.
pub struct SharedProcessSampler {
    inner: Mutex<Option<ProcessSample>>,
    seq: AtomicU64,
}

impl Default for SharedProcessSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl SharedProcessSampler {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(None),
            seq: AtomicU64::new(0),
        }
    }

    /// Store a freshly captured sample and return its sequence number.
    pub fn record(
        &self,
        foreground: Option<(u32, String, String)>,
        visible_apps: Vec<String>,
    ) -> ProcessSample {
        let seq = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
        let (foreground_pid, active_app, window_title) = match foreground {
            Some((pid, exe, title)) => (Some(pid), exe, title),
            None => (None, String::new(), String::new()),
        };
        let sample = ProcessSample {
            seq,
            captured_at: Instant::now(),
            foreground_pid,
            active_app,
            window_title,
            visible_apps,
        };
        if let Ok(mut guard) = self.inner.lock() {
            *guard = Some(sample.clone());
        }
        sample
    }

    /// Return the cached sample if it is younger than `max_age`, otherwise call `produce` once
    /// and cache its result.
    pub fn latest_or_sample<F>(&self, max_age: Duration, produce: F) -> ProcessSample
    where
        F: FnOnce() -> (Option<(u32, String, String)>, Vec<String>),
    {
        if let Ok(guard) = self.inner.lock() {
            if let Some(ref existing) = *guard {
                if existing.captured_at.elapsed() <= max_age {
                    return existing.clone();
                }
            }
        }
        let (foreground, visible_apps) = produce();
        self.record(foreground, visible_apps)
    }

    #[cfg(test)]
    pub(super) fn latest_seq(&self) -> u64 {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.as_ref().map(|s| s.seq))
            .unwrap_or(0)
    }
}

pub(super) fn global_process_sampler() -> &'static SharedProcessSampler {
    static SAMPLER: OnceLock<SharedProcessSampler> = OnceLock::new();
    SAMPLER.get_or_init(SharedProcessSampler::new)
}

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
                let procs = win_os::enumerate_live_processes();
                let foreground_info = win_os::get_foreground_info();
                let visible_apps = if procs.is_empty() {
                    Vec::new()
                } else {
                    extract_visible_app_names(&procs)
                };
                global_process_sampler().record(foreground_info.clone(), visible_apps);

                let toggles = state.desired_rules().safeguard_toggles();
                if toggles.app_lock || toggles.sensitive_keywords {
                    let foreground_pid = foreground_info.as_ref().map(|(pid, _, _)| *pid);
                    let foreground_title = foreground_info.as_ref().map(|(_, _, title)| title);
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
                            if let Some(title) = foreground_title {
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

pub(super) fn submit_checkin(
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

pub(super) fn send_heartbeat(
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

pub(super) fn send_heartbeat_classified(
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

pub(super) fn send_screen_jpeg(
    writer: &Arc<SessionWriter>,
    active_app: &str,
    locked: bool,
    stream_cfg: &StreamConfig,
    use_real_capture: bool,
) -> Result<usize, String> {
    send_screen_jpeg_classified(writer, active_app, locked, stream_cfg, use_real_capture)
        .map_err(WriteQueueError::into_string)
}

pub(super) fn send_screen_jpeg_classified(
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

pub(super) fn extract_visible_app_names(procs: &[crate::safeguard::ProcessSnapshot]) -> Vec<String> {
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
