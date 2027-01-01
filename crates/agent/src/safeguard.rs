//! Always-On Background SafeGuard Engine:
//! - Automatically runs whenever MayTram starts in the background.
//! - Blocks sensitive/adult/porn keywords (word-boundary aware), Android/game
//!   emulators, and Roblox / Garena / Mini World / Minecraft.
//! - Produces structured SafetyViolationEvent records for alerting the Teacher.
//!
//! C7 false-positive guards:
//! - Learning applications (Word, PowerPoint, Excel, OneNote, Scratch, VS Code,
//!   Visual Studio, Explorer, Notepad, ...) are WARN-ONLY: a lesson file whose name
//!   mentions a game or a sensitive topic is reported, never killed or locked.
//! - Ambiguous de-accented keywords that occur in ordinary lesson text
//!   ("nguoi lon", "bao luc", "tu tu", "danh nhau") were removed; only specific
//!   phrases remain.
//! - Window-title / keyword rules only apply to the FOREGROUND window. Known
//!   game/emulator executables are still recognised by name in the background
//!   (that cannot false-positive on lesson content).
//! - The caller never kills a process tree, honours a per rule+title cooldown, and
//!   a "forgiven" set: after the teacher unlocks, the same rule+title cannot
//!   re-lock the machine for 10 minutes (see [`ForgivenRules`]).

use qlpm_common::protocol::{SafetyViolationEvent, ViolationCategory};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Learning applications that must never be killed or auto-locked by SafeGuard;
/// violations inside them are warnings for the teacher only (C7).
pub const LEARNING_APP_ALLOWLIST: &[&str] = &[
    "winword.exe",
    "powerpnt.exe",
    "excel.exe",
    "onenote.exe",
    "onenoteim.exe",
    "outlook.exe",
    "soffice.exe",
    "soffice.bin",
    "scratch 3.exe",
    "scratch.exe",
    "code.exe",
    "devenv.exe",
    "explorer.exe",
    "notepad.exe",
    "notepad++.exe",
    "mspaint.exe",
    "calc.exe",
    "pythonw.exe",
    "idle.exe",
    "geogebra.exe",
    "mindmaple.exe",
    "mindmaplelite.exe",
];

/// Browsers: a game title in a browser tab is a warning (hard Internet lock and
/// domain policy handle the site); a sensitive keyword in the foreground browser
/// remains a blocking violation.
pub const BROWSER_PROCESSES: &[&str] = &[
    "browser.exe", // Cốc Cốc
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "arc.exe",
];

pub fn is_learning_app(exe_name: &str) -> bool {
    let low = exe_name.trim().to_ascii_lowercase();
    LEARNING_APP_ALLOWLIST.iter().any(|a| *a == low)
}

/// Ứng dụng hệ thống Windows: chỉ coi là học tập khi chạy từ vị trí hệ
/// thống thật. Một tệp game/độc đổi tên thành notepad.exe/calc.exe/
/// mspaint.exe ở Desktop không được hưởng warn-only.
const SYSTEM_LEARNING_APPS: &[&str] = &["notepad.exe", "calc.exe", "mspaint.exe", "explorer.exe"];

/// Kiểm tra ứng dụng học tập theo cả tên lẫn đường dẫn exe thật.
/// `exe_path` rỗng = không đọc được đường dẫn (ngoài Windows/test):
/// giữ nguyên xét theo tên để tránh giết nhầm ứng dụng học tập thật.
/// Đường dẫn đã biết mà nằm ở thư mục thả tệp (Desktop/Downloads/Temp)
/// thì không phải bản cài đặt học tập, bất kể tên.
pub fn is_learning_app_at(exe_name: &str, exe_path: &str) -> bool {
    let low = exe_name.trim().to_ascii_lowercase();
    if !LEARNING_APP_ALLOWLIST.iter().any(|a| *a == low) {
        return false;
    }
    let path = crate::actions::normalize_windows_path(exe_path);
    if path.is_empty() {
        return true;
    }
    if SYSTEM_LEARNING_APPS.contains(&low.as_str()) {
        // Neo tại gốc ổ đĩa: `Desktop\windows\system32\notepad.exe`
        // giả mạo không còn khớp chuỗi con như trước.
        return crate::actions::is_anchored_system_path(&path)
            || is_anchored_windowsapps_path(&path)
            || crate::actions::is_anchored_profile_windowsapps_path(&path);
    }
    // Ứng dụng học tập cài đặt thật nằm ngoài hồ sơ người dùng (Program
    // Files, ổ đĩa phần mềm của trường...) hoặc ở vị trí cài theo người
    // dùng hợp lệ (AppData\Local\Programs của VS Code/Scratch/Python,
    // WindowsApps). `Documents\WINWORD.EXE`, Desktop/Downloads/Temp và
    // mọi thư mục thả tệp khác trong hồ sơ đều không được warn-only.
    !crate::actions::is_user_drop_path(&path)
}

/// `<ổ hệ thống>:\Program Files\WindowsApps\Microsoft.*` (ứng dụng
/// MSIX của Microsoft như Notepad/Calculator mới), neo đúng ổ của
/// `%SystemRoot%`: `D:\Program Files\WindowsApps\Microsoft...` giả
/// mạo trên máy hệ thống ở C: không khớp.
fn is_anchored_windowsapps_path(normalized_path: &str) -> bool {
    // Chuẩn hóa lại (dấu `/`, chữ hoa, tiền tố `\\?\`) rồi từ chối
    // mọi đoạn `.`/`..`: chỉ xét tiền tố thì
    // `...\WindowsApps\Microsoft.X\..\..\evil\notepad.exe` khớp
    // tiền tố nhưng thật ra chạy ngoài WindowsApps.
    let path = crate::actions::normalize_windows_path(normalized_path);
    if path.split('\\').any(|seg| matches!(seg, "." | "..")) {
        return false;
    }
    let root = crate::actions::system_root_normalized();
    let drive = &root[..2];
    path.starts_with(&format!(r"{drive}\program files\windowsapps\microsoft."))
        || path.starts_with(&format!(
            r"{drive}\program files (x86)\windowsapps\microsoft."
        ))
}

/// Quyết định thực thi một finding theo cooldown: cooldown chỉ giới hạn
/// cảnh báo/khóa màn hình, KHÔNG bao giờ bỏ qua kill tiến trình Block
/// (học sinh mở lại game trong 180 giây vẫn bị đóng ngay).
/// Trả `(kill, alert_and_maybe_lock)`.
pub fn safeguard_execution_decision(
    action: GuardAction,
    cooldown_allows_alert: bool,
) -> (bool, bool) {
    match action {
        GuardAction::Block => (true, cooldown_allows_alert),
        GuardAction::WarnOnly => (false, cooldown_allows_alert),
    }
}

pub fn is_browser_app(exe_name: &str) -> bool {
    let low = exe_name.trim().to_ascii_lowercase();
    BROWSER_PROCESSES.iter().any(|a| *a == low)
}

/// What the caller may do about a finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardAction {
    /// Report to the teacher only; never kill, never lock.
    WarnOnly,
    /// May terminate the single offending process and (if configured) lock.
    Block,
}

#[derive(Debug, Clone)]
pub struct GuardFinding {
    pub event: SafetyViolationEvent,
    pub action: GuardAction,
    /// Stable key for cooldown / forgiven bookkeeping: rule + normalized title.
    pub rule_key: String,
    pub title_key: String,
}

/// How long a teacher unlock forgives the same rule+title (C7).
pub const FORGIVEN_DURATION: Duration = Duration::from_secs(600);
/// Minimum gap between repeated events for the same rule+title (C7 anti-spam).
pub const VIOLATION_COOLDOWN: Duration = Duration::from_secs(180);

/// "Đã tha" set: rule+title pairs the teacher has implicitly approved by unlocking.
#[derive(Debug, Default)]
pub struct ForgivenRules {
    entries: HashMap<(String, String), Instant>,
}

impl ForgivenRules {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn forgive(&mut self, rule_key: &str, title_key: &str, now: Instant) {
        self.prune(now);
        self.entries
            .insert((rule_key.to_string(), title_key.to_string()), now);
    }

    pub fn is_forgiven(&mut self, rule_key: &str, title_key: &str, now: Instant) -> bool {
        self.prune(now);
        self.entries
            .contains_key(&(rule_key.to_string(), title_key.to_string()))
    }

    fn prune(&mut self, now: Instant) {
        self.entries
            .retain(|_, at| now.duration_since(*at) < FORGIVEN_DURATION);
    }
}

/// Per rule+title event cooldown so one stuck window cannot spam the teacher.
#[derive(Debug, Default)]
pub struct ViolationCooldowns {
    last: HashMap<(String, String), Instant>,
}

impl ViolationCooldowns {
    pub fn new() -> Self {
        Self::default()
    }

    /// True (and marks) when an event for this rule+title may be emitted now.
    pub fn check_and_mark(&mut self, rule_key: &str, title_key: &str, now: Instant) -> bool {
        let key = (rule_key.to_string(), title_key.to_string());
        if let Some(at) = self.last.get(&key) {
            if now.duration_since(*at) < VIOLATION_COOLDOWN {
                return false;
            }
        }
        self.last.insert(key, now);
        // Bound memory: drop entries far past the cooldown.
        if self.last.len() > 512 {
            self.last
                .retain(|_, at| now.duration_since(*at) < VIOLATION_COOLDOWN);
        }
        true
    }
}

/// Hai công tắc SafeGuard do giáo viên điều khiển bằng `SetRules`.
///
/// - `app_lock`: chặn ứng dụng/phần mềm cấm (giả lập, game theo tên exe,
///   Minecraft qua Java và dấu hiệu game/giả lập trên tiêu đề foreground).
/// - `sensitive_keywords`: quét từ khóa nhạy cảm trên tiêu đề foreground.
///
/// Mặc định khớp teacher-core: cả hai đều bật. Tắt một công tắc không tắt
/// công tắc còn lại. Ứng dụng học tập vẫn luôn chỉ cảnh báo, kể cả khi cả
/// hai công tắc đang bật.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SafeGuardRuleToggles {
    pub app_lock: bool,
    pub sensitive_keywords: bool,
}

impl Default for SafeGuardRuleToggles {
    fn default() -> Self {
        Self {
            app_lock: true,
            sensitive_keywords: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProcessSnapshot {
    pub pid: u32,
    pub exe_name: String,
    /// Đường dẫn exe thật (QueryFullProcessImageNameW); rỗng khi không
    /// đọc được. Dùng để phân biệt ứng dụng học tập thật với exe đổi tên.
    pub exe_path: String,
    pub command_line: String,
    pub window_title: String,
}

#[derive(Debug, Clone)]
pub struct SafeGuardEngine {
    pub sensitive_keywords: Vec<String>,
    pub emulator_processes: Vec<String>,
    pub game_processes: Vec<String>,
    pub game_title_markers: Vec<String>,
    pub blocked_domains: Vec<String>,
}

impl Default for SafeGuardEngine {
    fn default() -> Self {
        Self {
            // C7: ambiguous de-accented phrases removed ("nguoi lon" = người lớn,
            // "bao luc" = bạo lực, "tu tu" = từ từ/tự tử, "danh nhau" = đánh nhau):
            // all occur in normal Văn/Sử/HĐTN lesson text. Only specific phrases stay.
            sensitive_keywords: vec![
                "sex",
                "xxx",
                "porn",
                "pornhub",
                "xvideos",
                "xnxx",
                "hentai",
                "jav",
                "18+",
                "khieu dam",
                "doi truy",
                "phim nguoi lon",
                "gore",
                "chem giet",
                "phim sex",
                "clip sex",
                "truyen sex",
                "anh sex",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            emulator_processes: vec![
                "hd-player.exe",
                "bluestacks.exe",
                "bluestacksservices.exe",
                "dnplayer.exe",
                "ldplayer.exe",
                "ldmutiplayer.exe",
                "nox.exe",
                "noxvmhandle.exe",
                "memu.exe",
                "memuheadless.exe",
                "androidemulator.exe",
                "androidemulatoren.exe",
                "appmarket.exe",
                "nemuplayer.exe",
                "mumuplayer.exe",
                "msiappplayer.exe",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            game_processes: vec![
                // Roblox
                "robloxplayerbeta.exe",
                "robloxplayerlauncher.exe",
                "robloxstudiobeta.exe",
                "robloxcrashhandler.exe",
                // Garena
                "garena.exe",
                "garenamessenger.exe",
                "garenaui.exe",
                "leagueclient.exe",
                // Mini World
                "miniworld.exe",
                "micromininew.exe",
                "miniworldlauncher.exe",
                // Minecraft
                "minecraft.exe",
                "minecraftlauncher.exe",
                "tlauncher.exe",
                "sklauncher.exe",
                "lunarclient.exe",
                "badlionclient.exe",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            game_title_markers: vec![
                "roblox",
                "garena",
                "mini world",
                "miniworld",
                "minecraft",
                "tlauncher",
                "bluestacks",
                "ldplayer",
                "noxplayer",
                "gameloop",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            blocked_domains: vec![
                "tiktok.com",
                "tiktokcdn.com",
                "roblox.com",
                "rbxcdn.com",
                "garena.vn",
                "garena.com",
                "miniworldgame.com",
                "minecraft.net",
                "tlauncher.org",
                "pornhub.com",
                "xvideos.com",
                "xnxx.com",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
        }
    }
}

/// Normalize Vietnamese diacritics and lowercase text for reliable keyword matching.
pub fn normalize_vn(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            'à' | 'á' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ằ' | 'ắ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ầ' | 'ấ'
            | 'ẩ' | 'ẫ' | 'ậ' | 'À' | 'Á' | 'Ả' | 'Ã' | 'Ạ' | 'Ă' | 'Ằ' | 'Ắ' | 'Ẳ' | 'Ẵ' | 'Ặ'
            | 'Â' | 'Ầ' | 'Ấ' | 'Ẩ' | 'Ẫ' | 'Ậ' => 'a',
            'è' | 'é' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ề' | 'ế' | 'ể' | 'ễ' | 'ệ' | 'È' | 'É' | 'Ẻ'
            | 'Ẽ' | 'Ẹ' | 'Ê' | 'Ề' | 'Ế' | 'Ể' | 'Ễ' | 'Ệ' => 'e',
            'ì' | 'í' | 'ỉ' | 'ĩ' | 'ị' | 'Ì' | 'Í' | 'Ỉ' | 'Ĩ' | 'Ị' => 'i',
            'ò' | 'ó' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ồ' | 'ố' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ờ' | 'ớ'
            | 'ở' | 'ỡ' | 'ợ' | 'Ò' | 'Ó' | 'Ỏ' | 'Õ' | 'Ọ' | 'Ô' | 'Ồ' | 'Ố' | 'Ổ' | 'Ỗ' | 'Ộ'
            | 'Ơ' | 'Ờ' | 'Ớ' | 'Ở' | 'Ỡ' | 'Ợ' => 'o',
            'ù' | 'ú' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ừ' | 'ứ' | 'ử' | 'ữ' | 'ự' | 'Ù' | 'Ú' | 'Ủ'
            | 'Ũ' | 'Ụ' | 'Ư' | 'Ừ' | 'Ứ' | 'Ử' | 'Ữ' | 'Ự' => 'u',
            'ỳ' | 'ý' | 'ỷ' | 'ỹ' | 'ỵ' | 'Ỳ' | 'Ý' | 'Ỷ' | 'Ỹ' | 'Ỵ' => 'y',
            'đ' | 'Đ' => 'd',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

/// Match keyword on token boundaries (so e.g. "sex" does not trigger on "essex" or normal academic words).
fn contains_whole_phrase(haystack_norm: &str, phrase_norm: &str) -> bool {
    if phrase_norm.is_empty() {
        return false;
    }
    let bytes = haystack_norm.as_bytes();
    let needle = phrase_norm.as_bytes();
    if needle.len() > bytes.len() {
        return false;
    }
    let mut start = 0usize;
    while let Some(pos) = haystack_norm[start..].find(phrase_norm) {
        let abs = start + pos;
        let end = abs + needle.len();
        let left_ok = abs == 0 || !bytes[abs - 1].is_ascii_alphanumeric();
        let right_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

impl SafeGuardEngine {
    fn finding(
        &self,
        category: ViolationCategory,
        matched_rule: String,
        detail: String,
        action: GuardAction,
        proc_info: &ProcessSnapshot,
        machine_id: &str,
        student_name: &str,
        timestamp_iso: &str,
    ) -> GuardFinding {
        let title_key = normalize_vn(proc_info.window_title.trim());
        GuardFinding {
            event: SafetyViolationEvent {
                timestamp_iso: timestamp_iso.to_string(),
                machine_id: machine_id.to_string(),
                student_name: student_name.to_string(),
                category,
                matched_rule: matched_rule.clone(),
                detail,
                // Filled in truthfully by the caller after it acts.
                auto_locked: false,
                process_terminated: false,
            },
            action,
            rule_key: matched_rule.to_ascii_lowercase(),
            title_key,
        }
    }

    /// Inspect a running process with the teacher's current SafeGuard toggles.
    /// `is_foreground` gates every title/keyword rule (C7): background windows
    /// and tabs are never judged by their titles. Known game/emulator
    /// executables are recognised by name regardless of focus, but only while
    /// `app_lock` is on. Sensitive-title scanning is independently controlled
    /// by `sensitive_keywords`. Learning applications are always
    /// [`GuardAction::WarnOnly`].
    pub fn inspect_process_classified_with_rules(
        &self,
        proc_info: &ProcessSnapshot,
        is_foreground: bool,
        toggles: SafeGuardRuleToggles,
        machine_id: &str,
        student_name: &str,
        timestamp_iso: &str,
    ) -> Option<GuardFinding> {
        if !toggles.app_lock && !toggles.sensitive_keywords {
            return None;
        }
        let exe_low = proc_info.exe_name.trim().to_ascii_lowercase();
        let learning = is_learning_app_at(&exe_low, &proc_info.exe_path);
        let browser = is_browser_app(&exe_low);
        let cmd_norm = normalize_vn(&proc_info.command_line);
        let title_norm = normalize_vn(&proc_info.window_title);
        let combined = format!("{title_norm} {cmd_norm}");

        // 1. Emulator / blocked-game executables by name (never learning apps).
        if toggles.app_lock && !learning && self.emulator_processes.iter().any(|e| e == &exe_low) {
            return Some(self.finding(
                ViolationCategory::GameEmulator,
                exe_low.clone(),
                format!(
                    "Phát hiện ứng dụng giả lập '{}' (PID {})",
                    proc_info.exe_name, proc_info.pid
                ),
                GuardAction::Block,
                proc_info,
                machine_id,
                student_name,
                timestamp_iso,
            ));
        }
        if toggles.app_lock && !learning && self.game_processes.iter().any(|g| g == &exe_low) {
            return Some(self.finding(
                ViolationCategory::BlockedGame,
                exe_low.clone(),
                format!(
                    "Phát hiện trò chơi bị cấm '{}' (PID {})",
                    proc_info.exe_name, proc_info.pid
                ),
                GuardAction::Block,
                proc_info,
                machine_id,
                student_name,
                timestamp_iso,
            ));
        }

        // 2. Minecraft via Java launcher (command line is not lesson content;
        //    title part only counts in the foreground).
        if toggles.app_lock && (exe_low == "javaw.exe" || exe_low == "java.exe") {
            for marker in ["minecraft", "tlauncher", "sklauncher", "mojang", "forge"] {
                if cmd_norm.contains(marker) || (is_foreground && title_norm.contains(marker)) {
                    return Some(self.finding(
                        ViolationCategory::BlockedGame,
                        format!("{exe_low}+{marker}"),
                        format!(
                            "Phát hiện Minecraft chạy qua Java ('{}' — tiêu đề: '{}')",
                            proc_info.exe_name, proc_info.window_title
                        ),
                        GuardAction::Block,
                        proc_info,
                        machine_id,
                        student_name,
                        timestamp_iso,
                    ));
                }
            }
        }

        // Everything below judges window titles: foreground only (C7).
        if !is_foreground {
            return None;
        }
        let _ = combined;

        // 3. Sensitive keywords in the foreground title. Learning apps warn only.
        if toggles.sensitive_keywords {
            for kw in &self.sensitive_keywords {
                let kw_norm = normalize_vn(kw);
                if contains_whole_phrase(&title_norm, &kw_norm) {
                    return Some(self.finding(
                        ViolationCategory::SensitiveAdultOrViolence,
                        kw.clone(),
                        format!(
                            "Phát hiện từ khóa nhạy cảm '{}' trên cửa sổ '{}' ({}){}",
                            kw,
                            proc_info.window_title,
                            proc_info.exe_name,
                            if learning {
                                " — ứng dụng học tập, chỉ cảnh báo"
                            } else {
                                ""
                            }
                        ),
                        if learning {
                            GuardAction::WarnOnly
                        } else {
                            GuardAction::Block
                        },
                        proc_info,
                        machine_id,
                        student_name,
                        timestamp_iso,
                    ));
                }
            }
        }

        // 4. Game/emulator title markers (renamed executables, web versions).
        //    Learning apps and browsers warn only; an unknown foreground program
        //    presenting itself as a blocked game is blocked.
        if toggles.app_lock {
            for marker in &self.game_title_markers {
                if contains_whole_phrase(&title_norm, marker) {
                    let category = if ["bluestacks", "ldplayer", "noxplayer", "gameloop"]
                        .contains(&marker.as_str())
                    {
                        ViolationCategory::GameEmulator
                    } else {
                        ViolationCategory::BlockedGame
                    };
                    return Some(self.finding(
                        category,
                        marker.clone(),
                        format!(
                            "Phát hiện cửa sổ bị cấm '{}' (tiến trình: {}){}",
                            proc_info.window_title,
                            proc_info.exe_name,
                            if learning || browser {
                                " — chỉ cảnh báo, không đóng ứng dụng"
                            } else {
                                ""
                            }
                        ),
                        if learning || browser {
                            GuardAction::WarnOnly
                        } else {
                            GuardAction::Block
                        },
                        proc_info,
                        machine_id,
                        student_name,
                        timestamp_iso,
                    ));
                }
            }
        }

        None
    }

    /// Backwards-compatible wrapper with both SafeGuard toggles enabled.
    pub fn inspect_process_classified(
        &self,
        proc_info: &ProcessSnapshot,
        is_foreground: bool,
        machine_id: &str,
        student_name: &str,
        timestamp_iso: &str,
    ) -> Option<GuardFinding> {
        self.inspect_process_classified_with_rules(
            proc_info,
            is_foreground,
            SafeGuardRuleToggles::default(),
            machine_id,
            student_name,
            timestamp_iso,
        )
    }

    /// Backwards-compatible wrapper (foreground assumed). Prefer
    /// [`Self::inspect_process_classified`] so WarnOnly findings are not acted on.
    pub fn inspect_process(
        &self,
        proc_info: &ProcessSnapshot,
        machine_id: &str,
        student_name: &str,
        timestamp_iso: &str,
    ) -> Option<SafetyViolationEvent> {
        self.inspect_process_classified(proc_info, true, machine_id, student_name, timestamp_iso)
            .map(|f| f.event)
    }

    /// Inspect a URL or search query read via browser UI Automation / proxy.
    /// The sensitive-keyword part honours `toggles.sensitive_keywords`;
    /// blocked-domain policy remains a browser/Internet rule, not app lock.
    pub fn inspect_url_with_rules(
        &self,
        url_or_title: &str,
        browser_exe: &str,
        toggles: SafeGuardRuleToggles,
        machine_id: &str,
        student_name: &str,
        timestamp_iso: &str,
    ) -> Option<SafetyViolationEvent> {
        if is_learning_app(browser_exe) {
            return None;
        }
        let norm = normalize_vn(url_or_title);
        if toggles.sensitive_keywords {
            for kw in &self.sensitive_keywords {
                let kw_norm = normalize_vn(kw);
                if contains_whole_phrase(&norm, &kw_norm) {
                    return Some(SafetyViolationEvent {
                        timestamp_iso: timestamp_iso.to_string(),
                        machine_id: machine_id.to_string(),
                        student_name: student_name.to_string(),
                        category: ViolationCategory::SensitiveAdultOrViolence,
                        matched_rule: kw.clone(),
                        detail: format!(
                            "URL/Tìm kiếm chứa từ khóa bị cấm '{kw}' trên {browser_exe}"
                        ),
                        auto_locked: false,
                        process_terminated: false,
                    });
                }
            }
        }
        for dom in &self.blocked_domains {
            if norm.contains(dom) {
                let cat =
                    if browser_exe.eq_ignore_ascii_case("browser.exe") && dom.contains("tiktok") {
                        ViolationCategory::CocCocBackgroundBypass
                    } else if dom.contains("roblox")
                        || dom.contains("garena")
                        || dom.contains("miniworld")
                        || dom.contains("minecraft")
                        || dom.contains("tlauncher")
                    {
                        ViolationCategory::BlockedGame
                    } else {
                        ViolationCategory::BlockedWebsite
                    };
                return Some(SafetyViolationEvent {
                    timestamp_iso: timestamp_iso.to_string(),
                    machine_id: machine_id.to_string(),
                    student_name: student_name.to_string(),
                    category: cat,
                    matched_rule: dom.clone(),
                    detail: format!("Truy cập tên miền bị cấm '{dom}' trên {browser_exe}"),
                    auto_locked: false,
                    process_terminated: false,
                });
            }
        }
        None
    }

    /// Backwards-compatible URL inspection with both toggles enabled.
    pub fn inspect_url(
        &self,
        url_or_title: &str,
        browser_exe: &str,
        machine_id: &str,
        student_name: &str,
        timestamp_iso: &str,
    ) -> Option<SafetyViolationEvent> {
        self.inspect_url_with_rules(
            url_or_title,
            browser_exe,
            SafeGuardRuleToggles::default(),
            machine_id,
            student_name,
            timestamp_iso,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_roblox_garena_miniworld_minecraft_and_emulators() {
        let engine = SafeGuardEngine::default();

        for (exe, expected_cat) in [
            ("RobloxPlayerBeta.exe", ViolationCategory::BlockedGame),
            ("Garena.exe", ViolationCategory::BlockedGame),
            ("MiniWorld.exe", ViolationCategory::BlockedGame),
            ("TLauncher.exe", ViolationCategory::BlockedGame),
            ("HD-Player.exe", ViolationCategory::GameEmulator),
            ("dnplayer.exe", ViolationCategory::GameEmulator),
        ] {
            let snap = ProcessSnapshot {
                pid: 4242,
                exe_name: exe.to_string(),
                exe_path: String::new(),
                command_line: String::new(),
                window_title: String::new(),
            };
            let ev =
                engine.inspect_process(&snap, "MÁY 04", "Phạm Gia Huy", "2026-12-24T08:40:00Z");
            assert!(ev.is_some(), "Expected block for {exe}");
            assert_eq!(ev.unwrap().category, expected_cat);
        }
    }

    #[test]
    fn blocks_minecraft_via_javaw_but_allows_java_class_assignment() {
        let engine = SafeGuardEngine::default();
        let mc = ProcessSnapshot {
            pid: 1001,
            exe_name: "javaw.exe".to_string(),
            exe_path: String::new(),
            command_line: "javaw.exe -Xmx2G -jar TLauncher-Minecraft.jar".to_string(),
            window_title: "Minecraft 1.20.4".to_string(),
        };
        assert!(engine
            .inspect_process(&mc, "MÁY 02", "HS", "2026-12-24T08:40:00Z")
            .is_some());

        let homework = ProcessSnapshot {
            pid: 1002,
            exe_name: "javaw.exe".to_string(),
            exe_path: String::new(),
            command_line: "javaw.exe -cp . BaiTapTinHoc".to_string(),
            window_title: "NetBeans IDE - BaiTapTinHoc.java".to_string(),
        };
        assert!(engine
            .inspect_process(&homework, "MÁY 02", "HS", "2026-12-24T08:40:00Z")
            .is_none());
    }

    #[test]
    fn blocks_vietnamese_and_english_sensitive_keywords_without_false_positives() {
        let engine = SafeGuardEngine::default();
        let bad = engine.inspect_url(
            "https://coccoc.com/search?query=phim+đồi+trụy+18+",
            "browser.exe",
            "MÁY 05",
            "Võ Tuấn Kiệt",
            "2026-12-24T08:41:00Z",
        );
        assert!(bad.is_some());
        assert_eq!(
            bad.unwrap().category,
            ViolationCategory::SensitiveAdultOrViolence
        );

        let coccoc_tiktok = engine.inspect_url(
            "https://www.tiktok.com/@user/video/123",
            "browser.exe",
            "MÁY 05",
            "Võ Tuấn Kiệt",
            "2026-12-24T08:41:00Z",
        );
        assert_eq!(
            coccoc_tiktok.unwrap().category,
            ViolationCategory::CocCocBackgroundBypass
        );

        // Normal educational URL should NOT be blocked
        let ok = engine.inspect_url(
            "https://docs.python.org/3/tutorial/controlflow.html",
            "chrome.exe",
            "MÁY 01",
            "Minh Anh",
            "2026-12-24T08:41:00Z",
        );
        assert!(ok.is_none());
    }

    fn snap(exe: &str, title: &str) -> ProcessSnapshot {
        ProcessSnapshot {
            pid: 777,
            exe_name: exe.to_string(),
            exe_path: format!(r"C:\Windows\System32\{exe}"),
            command_line: String::new(),
            window_title: title.to_string(),
        }
    }

    #[test]
    fn renamed_exe_on_desktop_is_not_a_learning_app() {
        // Notepad/Calc/Paint thật ở System32: warn-only.
        for exe in ["notepad.exe", "calc.exe", "mspaint.exe"] {
            assert!(
                is_learning_app_at(exe, &format!(r"C:\Windows\System32\{exe}")),
                "{exe}"
            );
            // Đổi tên exe khác thành notepad/calc/mspaint ở Desktop: không warn-only.
            assert!(
                !is_learning_app_at(exe, &format!(r"C:\Users\hocsinh\Desktop\{exe}")),
                "{exe} ở Desktop không được hưởng warn-only"
            );
        }
        assert!(is_learning_app_at(
            "explorer.exe",
            r"C:\Windows\explorer.exe"
        ));
        assert!(!is_learning_app_at(
            "explorer.exe",
            r"C:\Users\hocsinh\Downloads\explorer.exe"
        ));
        // WindowsApps thật (MSIX Microsoft + alias trong hồ sơ):
        // warn-only; đoạn `..` thoát ra ngoài WindowsApps thì không,
        // dù tiền tố/các đoạn neo đầu vẫn khớp.
        assert!(is_learning_app_at(
            "notepad.exe",
            r"C:\Program Files\WindowsApps\Microsoft.WindowsNotepad_1.0_x64__8wekyb3d8bbwe\Notepad\notepad.exe"
        ));
        assert!(!is_learning_app_at(
            "notepad.exe",
            r"C:\Program Files\WindowsApps\Microsoft.WindowsNotepad_1.0\..\..\evil\notepad.exe"
        ));
        assert!(!is_learning_app_at(
            "notepad.exe",
            "C:/Program Files/WindowsApps/Microsoft.WindowsNotepad_1.0/../../evil/notepad.exe"
        ));
        assert!(is_learning_app_at(
            "notepad.exe",
            r"C:\Users\hocsinh\AppData\Local\Microsoft\WindowsApps\notepad.exe"
        ));
        assert!(!is_learning_app_at(
            "notepad.exe",
            r"C:\Users\hocsinh\AppData\Local\Microsoft\WindowsApps\..\..\evil\notepad.exe"
        ));
        assert!(!is_learning_app_at(
            "notepad.exe",
            r"C:\Users\hocsinh\AppData\Local\Microsoft\WindowsApps\.\notepad.exe"
        ));
        // Word đổi tên ở Desktop cũng không còn warn-only; bản cài thật thì có.
        assert!(!is_learning_app_at(
            "WINWORD.EXE",
            r"C:\Users\hocsinh\Desktop\WINWORD.EXE"
        ));
        assert!(is_learning_app_at(
            "WINWORD.EXE",
            r"C:\Program Files\Microsoft Office\root\Office16\WINWORD.EXE"
        ));
        // Không đọc được đường dẫn: xét theo tên (tránh giết nhầm).
        assert!(is_learning_app_at("notepad.exe", ""));

        // Finding thực tế: "notepad.exe" ở Desktop với tiêu đề Roblox bị Block,
        // notepad thật chỉ WarnOnly.
        let engine = SafeGuardEngine::default();
        let mut fake = snap("notepad.exe", "Roblox");
        fake.exe_path = r"C:\Users\hocsinh\Desktop\notepad.exe".to_string();
        assert_eq!(
            engine
                .inspect_process_classified(&fake, true, "M", "HS", "t")
                .unwrap()
                .action,
            GuardAction::Block
        );
        let real = snap("notepad.exe", "Roblox");
        assert_eq!(
            engine
                .inspect_process_classified(&real, true, "M", "HS", "t")
                .unwrap()
                .action,
            GuardAction::WarnOnly
        );
    }

    #[test]
    fn cooldown_never_skips_kill_for_block_findings() {
        assert_eq!(
            safeguard_execution_decision(GuardAction::Block, false),
            (true, false)
        );
        assert_eq!(
            safeguard_execution_decision(GuardAction::Block, true),
            (true, true)
        );
        assert_eq!(
            safeguard_execution_decision(GuardAction::WarnOnly, false),
            (false, false)
        );
        assert_eq!(
            safeguard_execution_decision(GuardAction::WarnOnly, true),
            (false, true)
        );
    }

    #[test]
    fn learning_apps_are_warn_only_never_blocked() {
        let engine = SafeGuardEngine::default();
        // Lesson file named after a game, opened in Word / PowerPoint / Scratch / VS Code.
        for exe in [
            "WINWORD.EXE",
            "POWERPNT.EXE",
            "EXCEL.EXE",
            "Scratch 3.exe",
            "Code.exe",
            "devenv.exe",
            "explorer.exe",
            "notepad.exe",
        ] {
            let f = engine
                .inspect_process_classified(
                    &snap(exe, "Thuyết trình về Roblox và Minecraft"),
                    true,
                    "M",
                    "HS",
                    "t",
                )
                .unwrap_or_else(|| panic!("expected warn finding for {exe}"));
            assert_eq!(
                f.action,
                GuardAction::WarnOnly,
                "{exe} must never be killed/locked"
            );
        }
        // Sensitive keyword inside a learning app is also warn-only.
        let f = engine
            .inspect_process_classified(
                &snap("WINWORD.EXE", "Bài văn: phim sex trong văn học"),
                true,
                "M",
                "HS",
                "t",
            )
            .unwrap();
        assert_eq!(f.action, GuardAction::WarnOnly);
    }

    #[test]
    fn ambiguous_lesson_phrases_no_longer_trigger() {
        let engine = SafeGuardEngine::default();
        for title in [
            "Người lớn và trẻ em - HĐTN 7",
            "Bạo lực học đường - bài thuyết trình",
            "Đọc từ từ, rõ ràng - Ngữ văn 7",
            "Hai đội đánh nhau trong truyện lịch sử",
            "Tự tử và phòng chống - chuyên đề tâm lý",
        ] {
            assert!(
                engine
                    .inspect_process_classified(&snap("chrome.exe", title), true, "M", "HS", "t")
                    .is_none(),
                "lesson title must not trigger: {title}"
            );
        }
        // Specific phrases still trigger in a foreground browser.
        let f = engine
            .inspect_process_classified(
                &snap("chrome.exe", "phim người lớn hay nhất"),
                true,
                "M",
                "HS",
                "t",
            )
            .unwrap();
        assert_eq!(f.action, GuardAction::Block);
    }

    #[test]
    fn background_titles_are_not_judged_but_game_exes_are() {
        let engine = SafeGuardEngine::default();
        // Background browser tab / Word doc with a banned title: no finding.
        assert!(engine
            .inspect_process_classified(
                &snap("chrome.exe", "Roblox - phim sex"),
                false,
                "M",
                "HS",
                "t"
            )
            .is_none());
        // Background known game executable: still blocked by name.
        let f = engine
            .inspect_process_classified(&snap("RobloxPlayerBeta.exe", ""), false, "M", "HS", "t")
            .unwrap();
        assert_eq!(f.action, GuardAction::Block);
        // Foreground browser on a game site: warn only (no tab massacre).
        let f = engine
            .inspect_process_classified(&snap("browser.exe", "Roblox"), true, "M", "HS", "t")
            .unwrap();
        assert_eq!(f.action, GuardAction::WarnOnly);
    }

    #[test]
    fn set_rules_toggles_are_independent_and_learning_apps_stay_warn_only() {
        let engine = SafeGuardEngine::default();
        assert_eq!(
            SafeGuardRuleToggles::default(),
            SafeGuardRuleToggles {
                app_lock: true,
                sensitive_keywords: true
            }
        );
        let inspect = |exe: &str, title: &str, foreground: bool, toggles| {
            engine.inspect_process_classified_with_rules(
                &snap(exe, title),
                foreground,
                toggles,
                "M",
                "HS",
                "t",
            )
        };

        let app_only = SafeGuardRuleToggles {
            app_lock: true,
            sensitive_keywords: false,
        };
        assert!(inspect("RobloxPlayerBeta.exe", "", false, app_only).is_some());
        assert!(inspect("unknown.exe", "Roblox", true, app_only).is_some());
        assert!(inspect("chrome.exe", "phim sex", true, app_only).is_none());

        let sensitive_only = SafeGuardRuleToggles {
            app_lock: false,
            sensitive_keywords: true,
        };
        assert!(inspect("RobloxPlayerBeta.exe", "", false, sensitive_only).is_none());
        assert!(inspect("unknown.exe", "Roblox", true, sensitive_only).is_none());
        let finding = inspect("chrome.exe", "phim sex", true, sensitive_only).unwrap();
        assert_eq!(finding.action, GuardAction::Block);
        // Sensitive scanning is foreground-title only even when enabled.
        assert!(inspect("chrome.exe", "phim sex", false, sensitive_only).is_none());

        let both_off = SafeGuardRuleToggles {
            app_lock: false,
            sensitive_keywords: false,
        };
        assert!(inspect("RobloxPlayerBeta.exe", "phim sex", true, both_off).is_none());

        for exe in ["WINWORD.EXE", "Scratch 3.exe", "Code.exe", "explorer.exe"] {
            for title in ["Roblox và Minecraft", "phim sex trong bài học"] {
                let finding = inspect(exe, title, true, SafeGuardRuleToggles::default())
                    .unwrap_or_else(|| panic!("expected warn-only finding for {exe}: {title}"));
                assert_eq!(finding.action, GuardAction::WarnOnly, "{exe}: {title}");
            }
        }
    }

    #[test]
    fn forgiven_rules_and_cooldown() {
        let t0 = Instant::now();
        let mut forgiven = ForgivenRules::new();
        assert!(!forgiven.is_forgiven("roblox", "roblox", t0));
        forgiven.forgive("roblox", "roblox", t0);
        assert!(forgiven.is_forgiven("roblox", "roblox", t0 + Duration::from_secs(599)));
        assert!(!forgiven.is_forgiven("roblox", "roblox", t0 + FORGIVEN_DURATION));
        assert!(!forgiven.is_forgiven("minecraft", "roblox", t0));

        let mut cd = ViolationCooldowns::new();
        assert!(cd.check_and_mark("sex", "phim sex", t0));
        assert!(!cd.check_and_mark("sex", "phim sex", t0 + Duration::from_secs(60)));
        assert!(cd.check_and_mark("sex", "phim sex", t0 + VIOLATION_COOLDOWN));
        assert!(cd.check_and_mark("sex", "tieu de khac", t0));
    }

    #[test]
    fn learning_app_path_anchoring_rejects_fakes() {
        // Giả mạo thư mục hệ thống trong hồ sơ học sinh.
        assert!(!is_learning_app_at(
            "notepad.exe",
            r"C:\Users\hocsinh\Desktop\windows\system32\notepad.exe"
        ));
        assert!(!is_learning_app_at(
            "explorer.exe",
            r"C:\Users\hocsinh\Desktop\windows\explorer.exe"
        ));
        // WINWORD thả ở Documents/Desktop không được warn-only.
        assert!(!is_learning_app_at(
            "WINWORD.EXE",
            r"C:\Users\hocsinh\Documents\WINWORD.EXE"
        ));
        assert!(!is_learning_app_at(
            "WINWORD.EXE",
            r"C:\Users\hocsinh\OneDrive\Desktop\WINWORD.EXE"
        ));
        // Bản cài thật: Program Files, AppData Local Programs, MSIX.
        assert!(is_learning_app_at(
            "WINWORD.EXE",
            r"C:\Program Files\Microsoft Office\root\Office16\WINWORD.EXE"
        ));
        assert!(is_learning_app_at(
            "Code.exe",
            r"C:\Users\hocsinh\AppData\Local\Programs\Microsoft VS Code\Code.exe"
        ));
        assert!(is_learning_app_at(
            "notepad.exe",
            r"C:\Program Files\WindowsApps\Microsoft.WindowsNotepad_11.0\Notepad\Notepad.exe"
        ));
        assert!(is_learning_app_at(
            "notepad.exe",
            r"C:\Windows\System32\notepad.exe"
        ));
    }

    #[test]
    fn learning_app_drop_and_fake_paths_not_warn_only() {
        for (exe, path) in [
            ("WINWORD.EXE", r"C:\Temp\WINWORD.EXE"),
            ("WINWORD.EXE", r"D:\Downloads\WINWORD.EXE"),
            (
                "WINWORD.EXE",
                r"D:\Program Files\Microsoft Office\root\Office16\WINWORD.EXE",
            ),
            (
                "Code.exe",
                r"C:\Temp\Users\hocsinh\AppData\Local\Programs\Microsoft VS Code\Code.exe",
            ),
            (
                "Code.exe",
                r"C:\Users\hocsinh\Downloads\appdata\local\programs\Microsoft VS Code\Code.exe",
            ),
            ("notepad.exe", r"D:\Windows\System32\notepad.exe"),
            ("notepad.exe", r"C:\Windows\Temp\notepad.exe"),
            (
                "notepad.exe",
                r"D:\Program Files\WindowsApps\Microsoft.WindowsNotepad_11.0\Notepad\Notepad.exe",
            ),
            ("explorer.exe", r"C:\Windows\evil\explorer.exe"),
        ] {
            assert!(
                !is_learning_app_at(exe, path),
                "{path} không được warn-only"
            );
        }
        // Vị trí thật vẫn warn-only, kể cả alias MSIX trong hồ sơ.
        assert!(is_learning_app_at(
            "notepad.exe",
            r"C:\Users\hocsinh\AppData\Local\Microsoft\WindowsApps\notepad.exe"
        ));
        assert!(is_learning_app_at(
            "Code.exe",
            r"C:\Users\hocsinh\AppData\Local\Programs\Microsoft VS Code\Code.exe"
        ));
        assert!(is_learning_app_at(
            "Scratch 3.exe",
            r"D:\PhanMem\Scratch 3\Scratch 3.exe"
        ));
    }
}
