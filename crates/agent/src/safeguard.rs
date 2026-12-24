//! Always-On Background SafeGuard Engine:
//! - Automatically runs whenever MayTram starts in the background.
//! - Blocks sensitive/adult/porn/violence keywords (word-boundary aware to prevent academic false positives).
//! - Blocks Android/game emulators (BlueStacks, LDPlayer, Nox, MEmu, GameLoop, MuMu).
//! - Blocks Roblox, Garena, Mini World, and Minecraft (including smart javaw.exe cmdline/title inspection).
//! - Produces structured SafetyViolationEvent records for auto-locking and alerting the Teacher.

use qlpm_common::protocol::{SafetyViolationEvent, ViolationCategory};

#[derive(Debug, Clone)]
pub struct ProcessSnapshot {
    pub pid: u32,
    pub exe_name: String,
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
            sensitive_keywords: vec![
                "sex", "xxx", "porn", "pornhub", "xvideos", "xnxx", "hentai", "jav",
                "18+", "khieu dam", "doi truy", "phim nguoi lon", "nguoi lon",
                "bao luc", "gore", "chem giet", "tu tu", "danh nhau",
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
            'à' | 'á' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ằ' | 'ắ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ầ' | 'ấ' | 'ẩ' | 'ẫ' | 'ậ'
            | 'À' | 'Á' | 'Ả' | 'Ã' | 'Ạ' | 'Ă' | 'Ằ' | 'Ắ' | 'Ẳ' | 'Ẵ' | 'Ặ' | 'Â' | 'Ầ' | 'Ấ' | 'Ẩ' | 'Ẫ' | 'Ậ' => 'a',
            'è' | 'é' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ề' | 'ế' | 'ể' | 'ễ' | 'ệ'
            | 'È' | 'É' | 'Ẻ' | 'Ẽ' | 'Ẹ' | 'Ê' | 'Ề' | 'Ế' | 'Ể' | 'Ễ' | 'Ệ' => 'e',
            'ì' | 'í' | 'ỉ' | 'ĩ' | 'ị' | 'Ì' | 'Í' | 'Ỉ' | 'Ĩ' | 'Ị' => 'i',
            'ò' | 'ó' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ồ' | 'ố' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ờ' | 'ớ' | 'ở' | 'ỡ' | 'ợ'
            | 'Ò' | 'Ó' | 'Ỏ' | 'Õ' | 'Ọ' | 'Ô' | 'Ồ' | 'Ố' | 'Ổ' | 'Ỗ' | 'Ộ' | 'Ơ' | 'Ờ' | 'Ớ' | 'Ở' | 'Ỡ' | 'Ợ' => 'o',
            'ù' | 'ú' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ừ' | 'ứ' | 'ử' | 'ữ' | 'ự'
            | 'Ù' | 'Ú' | 'Ủ' | 'Ũ' | 'Ụ' | 'Ư' | 'Ừ' | 'Ứ' | 'Ử' | 'Ữ' | 'Ự' => 'u',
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
    /// Inspect a running process + window title; returns a SafetyViolationEvent if blocked.
    pub fn inspect_process(
        &self,
        proc_info: &ProcessSnapshot,
        machine_id: &str,
        student_name: &str,
        timestamp_iso: &str,
    ) -> Option<SafetyViolationEvent> {
        let exe_low = proc_info.exe_name.trim().to_ascii_lowercase();
        let cmd_norm = normalize_vn(&proc_info.command_line);
        let title_norm = normalize_vn(&proc_info.window_title);
        let combined = format!("{title_norm} {cmd_norm}");

        // 1. Emulator detection
        if self.emulator_processes.iter().any(|e| e == &exe_low) {
            return Some(SafetyViolationEvent {
                timestamp_iso: timestamp_iso.to_string(),
                machine_id: machine_id.to_string(),
                student_name: student_name.to_string(),
                category: ViolationCategory::GameEmulator,
                matched_rule: exe_low,
                detail: format!("Phát hiện ứng dụng giả lập '{}' (PID {})", proc_info.exe_name, proc_info.pid),
                auto_locked: true,
                process_terminated: true,
            });
        }

        // 2. Direct blocked games (Roblox, Garena, Mini World, Minecraft)
        if self.game_processes.iter().any(|g| g == &exe_low) {
            return Some(SafetyViolationEvent {
                timestamp_iso: timestamp_iso.to_string(),
                machine_id: machine_id.to_string(),
                student_name: student_name.to_string(),
                category: ViolationCategory::BlockedGame,
                matched_rule: exe_low,
                detail: format!("Phát hiện trò chơi bị cấm '{}' (PID {})", proc_info.exe_name, proc_info.pid),
                auto_locked: true,
                process_terminated: true,
            });
        }

        // 3. Smart Minecraft / Java launcher check (does NOT block normal Java coding lessons)
        if exe_low == "javaw.exe" || exe_low == "java.exe" {
            for marker in ["minecraft", "tlauncher", "sklauncher", "mojang", "forge"] {
                if combined.contains(marker) {
                    return Some(SafetyViolationEvent {
                        timestamp_iso: timestamp_iso.to_string(),
                        machine_id: machine_id.to_string(),
                        student_name: student_name.to_string(),
                        category: ViolationCategory::BlockedGame,
                        matched_rule: format!("{exe_low}+{marker}"),
                        detail: format!(
                            "Phát hiện Minecraft chạy qua Java ('{}' — tiêu đề: '{}')",
                            proc_info.exe_name, proc_info.window_title
                        ),
                        auto_locked: true,
                        process_terminated: true,
                    });
                }
            }
        }

        // 4. Sensitive / Adult / Violence keyword check on window title or browser URL
        for kw in &self.sensitive_keywords {
            let kw_norm = normalize_vn(kw);
            if contains_whole_phrase(&title_norm, &kw_norm) {
                return Some(SafetyViolationEvent {
                    timestamp_iso: timestamp_iso.to_string(),
                    machine_id: machine_id.to_string(),
                    student_name: student_name.to_string(),
                    category: ViolationCategory::SensitiveAdultOrViolence,
                    matched_rule: kw.clone(),
                    detail: format!(
                        "Phát hiện từ khóa nhạy cảm '{}' trên cửa sổ '{}' ({})",
                        kw, proc_info.window_title, proc_info.exe_name
                    ),
                    auto_locked: true,
                    process_terminated: true,
                });
            }
        }

        // 5. Blocked games/emulators disguised by renamed executable (check window title)
        for marker in &self.game_title_markers {
            if contains_whole_phrase(&title_norm, marker) {
                let category = if ["bluestacks", "ldplayer", "noxplayer", "gameloop"].contains(&marker.as_str()) {
                    ViolationCategory::GameEmulator
                } else {
                    ViolationCategory::BlockedGame
                };
                return Some(SafetyViolationEvent {
                    timestamp_iso: timestamp_iso.to_string(),
                    machine_id: machine_id.to_string(),
                    student_name: student_name.to_string(),
                    category,
                    matched_rule: marker.clone(),
                    detail: format!(
                        "Phát hiện cửa sổ bị cấm '{}' (tiến trình: {})",
                        proc_info.window_title, proc_info.exe_name
                    ),
                    auto_locked: true,
                    process_terminated: true,
                });
            }
        }

        None
    }

    /// Inspect a URL or search query read via browser UI Automation / proxy.
    pub fn inspect_url(
        &self,
        url_or_title: &str,
        browser_exe: &str,
        machine_id: &str,
        student_name: &str,
        timestamp_iso: &str,
    ) -> Option<SafetyViolationEvent> {
        let norm = normalize_vn(url_or_title);
        for kw in &self.sensitive_keywords {
            let kw_norm = normalize_vn(kw);
            if contains_whole_phrase(&norm, &kw_norm) {
                return Some(SafetyViolationEvent {
                    timestamp_iso: timestamp_iso.to_string(),
                    machine_id: machine_id.to_string(),
                    student_name: student_name.to_string(),
                    category: ViolationCategory::SensitiveAdultOrViolence,
                    matched_rule: kw.clone(),
                    detail: format!("URL/Tìm kiếm chứa từ khóa bị cấm '{kw}' trên {browser_exe}"),
                    auto_locked: true,
                    process_terminated: true,
                });
            }
        }
        for dom in &self.blocked_domains {
            if norm.contains(dom) {
                let cat = if browser_exe.eq_ignore_ascii_case("browser.exe") && dom.contains("tiktok") {
                    ViolationCategory::CocCocBackgroundBypass
                } else if dom.contains("roblox") || dom.contains("garena") || dom.contains("miniworld") || dom.contains("minecraft") || dom.contains("tlauncher") {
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
                    auto_locked: true,
                    process_terminated: true,
                });
            }
        }
        None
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
                command_line: String::new(),
                window_title: String::new(),
            };
            let ev = engine.inspect_process(&snap, "MÁY 04", "Phạm Gia Huy", "2026-12-24T08:40:00Z");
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
            command_line: "javaw.exe -Xmx2G -jar TLauncher-Minecraft.jar".to_string(),
            window_title: "Minecraft 1.20.4".to_string(),
        };
        assert!(engine.inspect_process(&mc, "MÁY 02", "HS", "2026-12-24T08:40:00Z").is_some());

        let homework = ProcessSnapshot {
            pid: 1002,
            exe_name: "javaw.exe".to_string(),
            command_line: "javaw.exe -cp . BaiTapTinHoc".to_string(),
            window_title: "NetBeans IDE - BaiTapTinHoc.java".to_string(),
        };
        assert!(engine.inspect_process(&homework, "MÁY 02", "HS", "2026-12-24T08:40:00Z").is_none());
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
        assert_eq!(bad.unwrap().category, ViolationCategory::SensitiveAdultOrViolence);

        let coccoc_tiktok = engine.inspect_url(
            "https://www.tiktok.com/@user/video/123",
            "browser.exe",
            "MÁY 05",
            "Võ Tuấn Kiệt",
            "2026-12-24T08:41:00Z",
        );
        assert_eq!(coccoc_tiktok.unwrap().category, ViolationCategory::CocCocBackgroundBypass);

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
}
