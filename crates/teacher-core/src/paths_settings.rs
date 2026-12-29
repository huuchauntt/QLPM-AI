//! Thư mục gửi bài / thu bài do giáo viên chọn, lưu bền vững trong
//! `server_data/teacher_paths.conf` (cạnh chương trình máy giáo viên,
//! cùng chỗ với dữ liệu phòng máy) để nhớ lựa chọn qua các lần mở lại.
//!
//! - `send_dir`: thư mục chứa tệp đề/bài tập để gửi từ thư mục. Mặc định
//!   rỗng = chưa chọn; giáo viên chọn bằng hộp thoại native hoặc nhập
//!   đường dẫn tuyệt đối.
//! - `collect_dir`: thư mục gốc lưu bài đã thu. Mặc định
//!   `server_data/BaiDaThu`. Bài thu lưu vào
//!   `collect_dir/<phòng>/<ngày>/<giờ>_<máy>/`; nếu `collect_dir` đã kết
//!   thúc bằng `BaiDaThu` thì không lồng thêm một lớp `BaiDaThu` nữa, còn
//!   nếu giáo viên chọn thư mục khác (ví dụ `D:\BaiKiemTra`) thì bài nằm
//!   thẳng dưới thư mục đó theo phòng/ngày/máy.

use std::fs;
use std::path::{Path, PathBuf};

pub const PATHS_FILE_NAME: &str = "teacher_paths.conf";
pub const COLLECT_ROOT_NAME: &str = "BaiDaThu";
const MAX_PATH_CHARS: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathsSettings {
    pub send_dir: String,
    pub collect_dir: String,
}

impl PathsSettings {
    pub fn defaults(data_dir: &Path) -> Self {
        Self {
            send_dir: String::new(),
            collect_dir: data_dir
                .join(COLLECT_ROOT_NAME)
                .to_string_lossy()
                .into_owned(),
        }
    }
}

pub fn paths_file(data_dir: &Path) -> PathBuf {
    data_dir.join(PATHS_FILE_NAME)
}

/// Nạp lựa chọn đã lưu; file thiếu/hỏng từng dòng thì dùng mặc định cho
/// phần đó (không chặn máy giáo viên khởi động vì một dòng cấu hình xấu).
pub fn load_paths_settings(data_dir: &Path) -> PathsSettings {
    let mut settings = PathsSettings::defaults(data_dir);
    let Ok(raw) = fs::read_to_string(paths_file(data_dir)) else {
        return settings;
    };
    for line in raw.lines() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim().to_string();
        if value.chars().count() > MAX_PATH_CHARS || value.chars().any(|c| c.is_control()) {
            continue;
        }
        match key.trim() {
            "send_dir" => settings.send_dir = value,
            "collect_dir" if !value.is_empty() => settings.collect_dir = value,
            _ => {}
        }
    }
    settings
}

pub fn save_paths_settings(data_dir: &Path, settings: &PathsSettings) -> Result<(), String> {
    fs::create_dir_all(data_dir).map_err(|e| {
        format!(
            "Không tạo được thư mục dữ liệu '{}': {e}",
            data_dir.display()
        )
    })?;
    let body = format!(
        "# QLPM-AI teacher send/collect folders\nsend_dir={}\ncollect_dir={}\n",
        settings.send_dir, settings.collect_dir
    );
    let dest = paths_file(data_dir);
    let tmp = data_dir.join("teacher_paths.conf.tmp");
    fs::write(&tmp, body.as_bytes())
        .map_err(|e| format!("Không ghi được tệp cài đặt thư mục tạm: {e}"))?;
    fs::rename(&tmp, &dest).map_err(|e| {
        format!(
            "Không lưu được lựa chọn thư mục vào '{}': {e}",
            dest.display()
        )
    })
}

/// Đường dẫn tuyệt đối Windows (`C:\...`, `C:/...`, UNC `\\server\share`)
/// hoặc Unix (`/...`). Đường dẫn tương đối bị từ chối để lựa chọn không
/// phụ thuộc thư mục làm việc lúc mở chương trình.
pub fn is_absolute_path(raw: &str) -> bool {
    let s = raw.trim();
    if s.starts_with('/') {
        return true;
    }
    let bytes = s.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return true;
    }
    s.starts_with(r"\\")
}

pub fn validate_dir_value(label: &str, raw: &str) -> Result<String, String> {
    let value = raw.trim().to_string();
    if value.chars().count() > MAX_PATH_CHARS {
        return Err(format!("{label} quá dài (tối đa {MAX_PATH_CHARS} ký tự)."));
    }
    if value.chars().any(|c| c.is_control()) {
        return Err(format!("{label} chứa ký tự điều khiển không hợp lệ."));
    }
    if !value.is_empty() && !is_absolute_path(&value) {
        return Err(format!(
            "{label} phải là đường dẫn tuyệt đối (ví dụ D:\\BaiTap hoặc D:\\BaiDaThu), nhận được: '{value}'"
        ));
    }
    Ok(value)
}

/// Gốc lưu bài thu thực tế: `collect_dir` như giáo viên chọn. Không tự
/// thêm `BaiDaThu` nữa — mặc định đã là `server_data/BaiDaThu`, thư mục
/// giáo viên chọn khác thì dùng thẳng thư mục đó.
pub fn collect_root(collect_dir: &str, data_dir: &Path) -> PathBuf {
    let trimmed = collect_dir.trim();
    if trimmed.is_empty() {
        data_dir.join(COLLECT_ROOT_NAME)
    } else {
        PathBuf::from(trimmed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("qlpm_paths_{tag}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn defaults_and_persistence_roundtrip() {
        let dir = temp_dir("roundtrip");
        let defaults = load_paths_settings(&dir);
        assert_eq!(defaults.send_dir, "");
        assert_eq!(
            defaults.collect_dir,
            dir.join("BaiDaThu").to_string_lossy().into_owned()
        );

        let chosen = PathsSettings {
            send_dir: r"D:\DeThi Tin 7".to_string(),
            collect_dir: r"D:\BaiKiemTra".to_string(),
        };
        save_paths_settings(&dir, &chosen).unwrap();
        assert_eq!(load_paths_settings(&dir), chosen);
        assert!(paths_file(&dir).is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_lines_fall_back_to_defaults_per_field() {
        let dir = temp_dir("corrupt");
        fs::write(
            paths_file(&dir),
            "send_dir=/tmp/de-thi\ndong-hong\ncollect_dir=\nunknown=x\n",
        )
        .unwrap();
        let loaded = load_paths_settings(&dir);
        assert_eq!(loaded.send_dir, "/tmp/de-thi");
        assert!(loaded.collect_dir.ends_with("BaiDaThu"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn absolute_path_validation_accepts_windows_and_unc_rejects_relative() {
        assert!(is_absolute_path(r"D:\BaiTap"));
        assert!(is_absolute_path("D:/BaiTap"));
        assert!(is_absolute_path(r"\\server\share\BaiTap"));
        assert!(is_absolute_path("/home/gv/BaiTap"));
        assert!(!is_absolute_path(r"BaiTap\De1"));
        assert!(!is_absolute_path("../BaiTap"));
        assert!(!is_absolute_path(""));
        assert!(validate_dir_value("Thư mục gửi bài", "").is_ok());
        assert!(validate_dir_value("Thư mục gửi bài", "tuong-doi").is_err());
        assert_eq!(
            validate_dir_value("Thư mục gửi bài", r"  D:\DeThi  ").unwrap(),
            r"D:\DeThi"
        );
    }

    #[test]
    fn collect_root_never_nests_baidathu_twice() {
        let data = Path::new("/data/server_data");
        assert_eq!(
            collect_root("", data),
            PathBuf::from("/data/server_data/BaiDaThu")
        );
        assert_eq!(
            collect_root("/data/server_data/BaiDaThu", data),
            PathBuf::from("/data/server_data/BaiDaThu")
        );
        assert_eq!(
            collect_root(r"D:\BaiKiemTra", data),
            PathBuf::from(r"D:\BaiKiemTra")
        );
    }
}
