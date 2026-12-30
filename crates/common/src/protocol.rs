//! Core typed messages & framing between Teacher Server and Student Agents.

use std::io::{Read, Write};

pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024; // 16 MB guard per frame
pub const MAX_COLLECT_BYTES: u64 = 500 * 1024 * 1024; // 500 MB homework collection safety cap

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PowerAction {
    Shutdown { delay_secs: u32, reason: String },
    Restart { delay_secs: u32, reason: String },
    CancelPending,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViolationCategory {
    SensitiveAdultOrViolence,
    GameEmulator,
    BlockedGame,
    CocCocBackgroundBypass,
    BlockedWebsite,
    TamperAttempt,
}

impl ViolationCategory {
    pub fn as_vi_label(&self) -> &'static str {
        match self {
            Self::SensitiveAdultOrViolence => "Nội dung nhạy cảm / 18+ / Bạo lực",
            Self::GameEmulator => "Ứng dụng giả lập chơi game",
            Self::BlockedGame => "Trò chơi bị cấm (Roblox/Garena/MiniWorld/Minecraft)",
            Self::CocCocBackgroundBypass => "Cốc Cốc chạy nền / Lách TikTok",
            Self::BlockedWebsite => "Trang web bị cấm",
            Self::TamperAttempt => "Cảnh báo can thiệp / Tắt MayTram trái phép",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClearDesktopOptions {
    /// Move removed student files to a timestamped archive folder instead of permanent delete.
    pub archive_first: bool,
    /// Keep `.lnk` shortcuts for teaching software (Word, Excel, Scratch, Python, etc.).
    pub preserve_shortcuts: bool,
    /// Extra filenames (case-insensitive) to never remove.
    pub protected_names: Vec<String>,
}

impl Default for ClearDesktopOptions {
    fn default() -> Self {
        Self {
            archive_first: true,
            preserve_shortcuts: true,
            protected_names: vec![
                "desktop.ini".to_string(),
                "BaiTap".to_string(),
                "NopBai".to_string(),
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafetyViolationEvent {
    pub timestamp_iso: String,
    pub machine_id: String,
    pub student_name: String,
    pub category: ViolationCategory,
    pub matched_rule: String,
    pub detail: String,
    pub auto_locked: bool,
    pub process_terminated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToAgentCommand {
    /// Launch an application or file on the student workstation (supports fleet-wide broadcast).
    LaunchApp {
        program: String,
        args: Vec<String>,
        maximize: bool,
    },
    /// Close or terminate a specific running application by process name.
    CloseApp { process_name: String, force: bool },
    /// Close ALL student-opened applications on the workstation while protecting Windows core & MayTram.
    CloseAllStudentApps {
        preserve_processes: Vec<String>,
        force: bool,
    },
    /// Clean student files on Desktop safely.
    ClearDesktop(ClearDesktopOptions),
    /// Push a homework/exam file to student workstation.
    SendFile {
        relative_dest_dir: String,
        filename: String,
        bytes_len: usize,
    },
    /// Collect student files from a target folder (max 500 MB cap).
    CollectFiles { source_dir: String },
    /// Shutdown / Restart / Cancel remote power command.
    Power(PowerAction),
    /// Toggle hard Internet lock (4-layer Coc Coc anti-bypass).
    SetHardInternetLock {
        enabled: bool,
        teacher_lan_subnet: String,
    },
    /// Lock or unlock workstation screen & input.
    SetScreenLock {
        locked: bool,
        banner_message: String,
    },
}

/// Write a length-prefixed frame `[u32 big-endian length][payload]` with MAX_FRAME_BYTES protection.
pub fn write_frame<W: Write>(writer: &mut W, payload: &[u8]) -> Result<(), String> {
    if payload.len() > MAX_FRAME_BYTES {
        return Err(format!(
            "Khung dữ liệu vượt quá giới hạn {} bytes",
            MAX_FRAME_BYTES
        ));
    }
    let len = payload.len() as u32;
    writer
        .write_all(&len.to_be_bytes())
        .map_err(|e| format!("Lỗi ghi độ dài khung: {e}"))?;
    writer
        .write_all(payload)
        .map_err(|e| format!("Lỗi ghi dữ liệu khung: {e}"))?;
    Ok(())
}

/// Read a length-prefixed frame safely with MAX_FRAME_BYTES protection.
pub fn read_frame<R: Read>(reader: &mut R) -> Result<Vec<u8>, String> {
    let mut len_buf = [0u8; 4];
    reader
        .read_exact(&mut len_buf)
        .map_err(|e| format!("Lỗi đọc độ dài khung: {e}"))?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(format!("Từ chối khung quá lớn: {len} bytes"));
    }
    let mut buf = vec![0u8; len];
    reader
        .read_exact(&mut buf)
        .map_err(|e| format!("Lỗi đọc nội dung khung: {e}"))?;
    Ok(buf)
}

/// A valid machine_id is 1-64 chars of `[A-Za-z0-9_-]` only. Anything else
/// (quotes, angle brackets, commas, whitespace, path separators, control
/// characters, ...) is rejected so the id is safe in HTML, URLs, CSV and
/// filesystem paths.
pub fn validate_machine_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// One safe relative path component (folder or file name) for teacher
/// file/folder sends: no separators, no `.`/`..`, no Windows-invalid or
/// control characters, no trailing dot/space (Windows silently strips
/// them, which could alias another folder), and not a reserved Windows
/// device name (`CON`, `PRN`, `AUX`, `NUL`, `COM1`..`COM9`,
/// `LPT1`..`LPT9`, with or without extension). Used on both sides: the
/// teacher scans a folder to send, the agent re-validates every
/// component before writing under `Desktop\BaiTap`.
pub fn is_safe_path_component(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." || name.chars().count() > 255 {
        return false;
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return false;
    }
    if name.chars().any(|c| {
        c.is_control() || matches!(c, '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*')
    }) {
        return false;
    }
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Validate and clean a human-readable text field (hostname, student name):
/// at most `max_chars` characters, control characters stripped, trimmed.
/// Returns `None` when the input exceeds the length limit.
pub fn sanitize_limited_text(raw: &str, max_chars: usize) -> Option<String> {
    if raw.chars().count() > max_chars {
        return None;
    }
    let cleaned: String = raw.chars().filter(|c| !c.is_control()).collect();
    Some(cleaned.trim().to_string())
}

/// Truncate a display string to `max_chars` characters and strip control
/// characters. Used for free-form fields (window titles, summaries) where
/// rejecting the whole packet would be too strict.
pub fn clean_display_text(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn frame_roundtrip_and_size_guard() {
        let mut buf = Vec::new();
        write_frame(&mut buf, b"QLPM_HELLO_OK").unwrap();
        let mut cursor = Cursor::new(buf);
        assert_eq!(read_frame(&mut cursor).unwrap(), b"QLPM_HELLO_OK");

        // Oversized header must be rejected immediately
        let mut bad = Cursor::new((MAX_FRAME_BYTES as u32 + 1).to_be_bytes().to_vec());
        assert!(read_frame(&mut bad).is_err());
    }

    #[test]
    fn machine_id_validation() {
        assert!(validate_machine_id("MAY01"));
        assert!(validate_machine_id("PC-7A9_03"));
        assert!(validate_machine_id(&"A".repeat(64)));
        assert!(!validate_machine_id(""));
        assert!(!validate_machine_id(&"A".repeat(65)));
        assert!(!validate_machine_id("MAY'01"));
        assert!(!validate_machine_id("MAY<script>"));
        assert!(!validate_machine_id("MAY 01"));
        assert!(!validate_machine_id("MAY,01"));
        assert!(!validate_machine_id("../MAY01"));
        assert!(!validate_machine_id("MÁY01"));
    }

    #[test]
    fn safe_path_component_rules() {
        for ok in [
            "BaiTap",
            "Bài tập Tin 7",
            "De_Le.docx",
            "HinhAnh (1)",
            "a.b.c",
        ] {
            assert!(is_safe_path_component(ok), "{ok}");
        }
        for bad in [
            "", ".", "..", "a/b", "a\\b", "CON", "con.txt", "LPT1", "ten.", "ten ", "a:b", "a?b",
            "a*b", "a|b", "a<b", "a\"b",
        ] {
            assert!(!is_safe_path_component(bad), "{bad:?}");
        }
    }

    #[test]
    fn limited_text_sanitization() {
        assert_eq!(
            sanitize_limited_text("  Nguyễn Văn A  ", 128),
            Some("Nguyễn Văn A".to_string())
        );
        assert_eq!(
            sanitize_limited_text("A\u{0007}B\u{001b}[31m", 128),
            Some("AB[31m".to_string())
        );
        assert_eq!(sanitize_limited_text(&"x".repeat(129), 128), None);
        assert_eq!(clean_display_text("abcdef", 3), "abc");
    }
}
