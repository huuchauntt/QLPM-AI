//! Automatic daily Safety Violation Logger (UTF-8 BOM CSV for Excel + structured log).

use qlpm_common::protocol::SafetyViolationEvent;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

fn csv_escape(s: &str) -> String {
    let escaped = s.replace('"', "\"\"");
    format!("\"{escaped}\"")
}

/// Append a real-time violation event to `logs_dir/violations_<date>.csv` (auto-creates header with UTF-8 BOM).
pub fn append_violation_csv(logs_dir: &Path, date_ymd: &str, ev: &SafetyViolationEvent) -> Result<PathBuf, String> {
    fs::create_dir_all(logs_dir)
        .map_err(|e| format!("Không tạo được thư mục nhật ký '{}': {e}", logs_dir.display()))?;
    let path = logs_dir.join(format!("violations_{date_ymd}.csv"));
    let is_new = !path.exists();

    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("Không mở được tệp nhật ký '{}': {e}", path.display()))?;

    if is_new {
        // UTF-8 BOM so Vietnamese renders cleanly when opened directly in Microsoft Excel
        file.write_all(&[0xEF, 0xBB, 0xBF])
            .map_err(|e| format!("Lỗi ghi BOM UTF-8: {e}"))?;
        writeln!(
            file,
            "ThoiGian,MayTram,HocSinh,NhomViPham,QuyTacKhop,ChiTiet,TuKhoaMay,DaDongTienTrinh"
        )
        .map_err(|e| format!("Lỗi ghi tiêu đề CSV: {e}"))?;
    }

    writeln!(
        file,
        "{},{},{},{},{},{},{},{}",
        csv_escape(&ev.timestamp_iso),
        csv_escape(&ev.machine_id),
        csv_escape(&ev.student_name),
        csv_escape(ev.category.as_vi_label()),
        csv_escape(&ev.matched_rule),
        csv_escape(&ev.detail),
        if ev.auto_locked { "Có" } else { "Không" },
        if ev.process_terminated { "Có" } else { "Không" },
    )
    .map_err(|e| format!("Lỗi ghi dòng nhật ký vi phạm: {e}"))?;

    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use qlpm_common::protocol::ViolationCategory;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn logs_violation_to_utf8_bom_csv() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("qlpm_vlog_{nanos}"));
        let ev = SafetyViolationEvent {
            timestamp_iso: "2026-12-24T08:45:00+07:00".to_string(),
            machine_id: "MÁY 04".to_string(),
            student_name: "Phạm Gia Huy".to_string(),
            category: ViolationCategory::BlockedGame,
            matched_rule: "robloxplayerbeta.exe".to_string(),
            detail: "Phát hiện RobloxPlayerBeta.exe -> Tự đóng & khóa máy".to_string(),
            auto_locked: true,
            process_terminated: true,
        };
        let path = append_violation_csv(&dir, "2026-12-24", &ev).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF]);
        let text = String::from_utf8(bytes[3..].to_vec()).unwrap();
        assert!(text.contains("MÁY 04"));
        assert!(text.contains("robloxplayerbeta.exe"));
        let _ = fs::remove_dir_all(&dir);
    }
}
