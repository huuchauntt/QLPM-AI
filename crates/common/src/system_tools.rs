//! Neo tuyệt đối công cụ hệ thống Windows.
//!
//! Không bao giờ gọi `netsh.exe`/`cmd.exe`/... bằng tên trần: Windows
//! tìm chương trình trong thư mục hiện tại/thư mục chương trình trước
//! System32, nên file giả cùng tên cạnh QLPM-AI có thể chạy thay công
//! cụ thật, nhất là ở luồng nâng quyền sửa tường lửa. Mọi điểm gọi
//! phải qua hàm này, lấy đường dẫn tuyệt đối dưới `%SystemRoot%` thật,
//! kiểm tra file tồn tại và đặt thư mục làm việc là System32.

use std::path::PathBuf;
use std::process::Command;

/// Đường dẫn tương đối dưới `%SystemRoot%` của công cụ được phép.
/// `explorer.exe` nằm ngay gốc SystemRoot, PowerShell ở thư mục riêng.
/// Trả `None` cho mọi tên khác: không dự phòng tìm theo PATH/cwd.
pub fn system_tool_relative_path(program: &str) -> Option<&'static str> {
    match program.to_ascii_lowercase().as_str() {
        "netsh.exe" => Some(r"System32\netsh.exe"),
        "cmd.exe" => Some(r"System32\cmd.exe"),
        "ipconfig.exe" => Some(r"System32\ipconfig.exe"),
        "powershell.exe" => Some(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
        "explorer.exe" | "explorer" => Some("explorer.exe"),
        "schtasks.exe" => Some(r"System32\schtasks.exe"),
        "taskkill.exe" => Some(r"System32\taskkill.exe"),
        "tasklist.exe" => Some(r"System32\tasklist.exe"),
        "reg.exe" => Some(r"System32\reg.exe"),
        "icacls.exe" => Some(r"System32\icacls.exe"),
        "powercfg.exe" => Some(r"System32\powercfg.exe"),
        _ => None,
    }
}

/// Ghép đường dẫn tuyệt đối từ SystemRoot cho trước (thuần chuỗi,
/// kiểm thử được trên Linux). SystemRoot phải tuyệt đối trên ổ đĩa.
pub fn system_tool_path(system_root: &str, program: &str) -> Option<String> {
    let rel = system_tool_relative_path(program)?;
    let root = system_root.trim_end_matches(['\\', '/']);
    let bytes = root.as_bytes();
    let drive_absolute = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/');
    if !drive_absolute {
        return None;
    }
    Some(format!(r"{root}\{rel}"))
}

/// Thư mục System32 tuyệt đối từ SystemRoot cho trước.
pub fn system32_dir(system_root: &str) -> Option<String> {
    let root = system_root.trim_end_matches(['\\', '/']);
    let bytes = root.as_bytes();
    let drive_absolute = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/');
    drive_absolute.then(|| format!(r"{root}\System32"))
}

fn system_root() -> Result<String, String> {
    std::env::var("SystemRoot")
        .map_err(|_| "Không đọc được %SystemRoot% để xác định công cụ hệ thống.".to_string())
}

/// Đường dẫn tuyệt đối đã kiểm tra tồn tại của công cụ hệ thống.
/// Đóng theo hướng an toàn: thiếu SystemRoot, tên không được phép
/// hoặc file không tồn tại đều lỗi, không rơi về tên trần.
pub fn resolve_system_tool(program: &str) -> Result<PathBuf, String> {
    let root = system_root()?;
    let path = system_tool_path(&root, program).ok_or_else(|| {
        format!("Công cụ hệ thống '{program}' không nằm trong danh sách cho phép hoặc %SystemRoot% không hợp lệ.")
    })?;
    let path = PathBuf::from(path);
    if !path.is_file() {
        return Err(format!(
            "Không thấy công cụ hệ thống thật tại '{}'.",
            path.display()
        ));
    }
    Ok(path)
}

/// Lệnh chạy công cụ hệ thống với đường dẫn tuyệt đối và thư mục
/// làm việc System32 an toàn.
pub fn system_tool_command(program: &str) -> Result<Command, String> {
    let path = resolve_system_tool(program)?;
    let root = system_root()?;
    let mut command = Command::new(path);
    if let Some(dir) = system32_dir(&root) {
        command.current_dir(dir);
    }
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchors_known_tools_under_system_root() {
        assert_eq!(
            system_tool_path(r"C:\Windows", "netsh.exe").as_deref(),
            Some(r"C:\Windows\System32\netsh.exe")
        );
        assert_eq!(
            system_tool_path(r"D:\WinNT\", "powershell.exe").as_deref(),
            Some(r"D:\WinNT\System32\WindowsPowerShell\v1.0\powershell.exe")
        );
        assert_eq!(
            system_tool_path(r"C:\Windows", "explorer").as_deref(),
            Some(r"C:\Windows\explorer.exe")
        );
        assert_eq!(
            system32_dir(r"C:\Windows").as_deref(),
            Some(r"C:\Windows\System32")
        );
    }

    #[test]
    fn rejects_unknown_tools_and_relative_roots() {
        assert_eq!(system_tool_path(r"C:\Windows", "evil.exe"), None);
        assert_eq!(system_tool_path(r"C:\Windows", r"..\netsh.exe"), None);
        assert_eq!(system_tool_path("Windows", "netsh.exe"), None);
        assert_eq!(system_tool_path(r"\\server\Windows", "netsh.exe"), None);
        assert_eq!(system32_dir(""), None);
    }
}
