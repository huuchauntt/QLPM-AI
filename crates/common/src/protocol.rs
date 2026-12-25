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
    LaunchApp { program: String, args: Vec<String>, maximize: bool },
    /// Close or terminate a specific running application by process name.
    CloseApp { process_name: String, force: bool },
    /// Close ALL student-opened applications on the workstation while protecting Windows core & MayTram.
    CloseAllStudentApps { preserve_processes: Vec<String>, force: bool },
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
    SetHardInternetLock { enabled: bool, teacher_lan_subnet: String },
    /// Lock or unlock workstation screen & input.
    SetScreenLock { locked: bool, banner_message: String },
}

/// Write a length-prefixed frame `[u32 big-endian length][payload]` with MAX_FRAME_BYTES protection.
pub fn write_frame<W: Write>(writer: &mut W, payload: &[u8]) -> Result<(), String> {
    if payload.len() > MAX_FRAME_BYTES {
        return Err(format!("Khung dữ liệu vượt quá giới hạn {} bytes", MAX_FRAME_BYTES));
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
}
