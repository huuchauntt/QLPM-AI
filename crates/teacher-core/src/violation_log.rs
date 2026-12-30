//! Automatic daily Safety Violation Logger (UTF-8 BOM CSV for Excel + structured log).

use qlpm_common::protocol::SafetyViolationEvent;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

fn csv_escape(s: &str) -> String {
    // Chống CSV/formula injection khi mở bằng Excel: ô bắt đầu bằng
    // `=`, `+`, `-`, `@`, tab hoặc CR (kể cả sau khoảng trắng đầu ô,
    // Excel vẫn có thể hiểu là công thức) được tiền tố dấu nháy đơn để
    // Excel hiển thị như văn bản thuần. Tên học sinh/chi tiết vi phạm
    // là dữ liệu từ máy học sinh nên không được tin cậy.
    let first = s.trim_start_matches([' ', '\t']).chars().next();
    let guarded = if s.starts_with(['\t', '\r'])
        || matches!(first, Some('=' | '+' | '-' | '@' | '\t' | '\r'))
    {
        format!("'{s}")
    } else {
        s.to_string()
    };
    let escaped = guarded.replace('"', "\"\"");
    format!("\"{escaped}\"")
}

/// Append a real-time violation event to `logs_dir/violations_<date>.csv` (auto-creates header with UTF-8 BOM).
pub fn append_violation_csv(
    logs_dir: &Path,
    date_ymd: &str,
    ev: &SafetyViolationEvent,
) -> Result<PathBuf, String> {
    // Ngày đi thẳng vào tên tệp: chỉ chấp nhận YYYY-MM-DD thật, không
    // để chuỗi lạ (../, "live"...) tạo tệp ngoài ý muốn/gộp mọi ngày.
    if !crate::records::validate_date(date_ymd) {
        return Err(format!(
            "Ngày nhật ký vi phạm không hợp lệ: '{date_ymd}' (cần YYYY-MM-DD)"
        ));
    }
    fs::create_dir_all(logs_dir).map_err(|e| {
        format!(
            "Không tạo được thư mục nhật ký '{}': {e}",
            logs_dir.display()
        )
    })?;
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
        if ev.process_terminated {
            "Có"
        } else {
            "Không"
        },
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
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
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

    #[test]
    fn csv_escape_neutralizes_formula_injection() {
        for raw in [
            "=SUM(A1:A2)",
            "+2+2",
            "-2+2",
            "@SUM(A1)",
            "\t=SUM(A1)",
            "\r=SUM(A1)",
            "  =SUM(A1)",
            " \t@SUM(A1)",
        ] {
            let escaped = csv_escape(raw);
            assert!(
                escaped.starts_with("\"'"),
                "ô {raw:?} phải được tiền tố nháy đơn: {escaped}"
            );
        }
        // Văn bản thường (kể cả dấu = ở giữa) giữ nguyên, chỉ bọc ngoặc kép.
        assert_eq!(csv_escape("Nguyễn Văn A"), "\"Nguyễn Văn A\"");
        assert_eq!(csv_escape("a=b"), "\"a=b\"");
        assert_eq!(csv_escape("nói \"xin chào\""), "\"nói \"\"xin chào\"\"\"");
    }

    #[test]
    fn append_rejects_non_date_file_name() {
        let dir = std::env::temp_dir().join("qlpm_vlog_bad_date");
        let ev = SafetyViolationEvent {
            timestamp_iso: "2026-12-24T08:45:00+07:00".to_string(),
            machine_id: "MAY04".to_string(),
            student_name: "A".to_string(),
            category: ViolationCategory::BlockedGame,
            matched_rule: "x".to_string(),
            detail: "y".to_string(),
            auto_locked: false,
            process_terminated: false,
        };
        for bad in ["live", "../2026-12-24", "2026-02-30", ""] {
            assert!(append_violation_csv(&dir, bad, &ev).is_err(), "{bad}");
        }
    }
}
