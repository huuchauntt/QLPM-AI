use super::*;

pub(super) fn validate_send_filename(raw: &str) -> Result<String, String> {
    // Không cắt khoảng trắng đầu/cuối lặng lẽ: tên gửi đi phải đúng
    // tên giáo viên chọn, không thành một tệp khác.
    let name = raw;
    if name.trim().is_empty() {
        return Err("Missing required query parameter: filename".to_string());
    }
    if name != name.trim() || !is_safe_path_component(name) {
        return Err(format!(
            "Tên tệp gửi bài không hợp lệ: '{raw}'. Thầy chọn tệp có tên thường (không chứa / \\ : * ? \" < > |, không trùng tên thiết bị Windows CON/NUL/COM1...) nhé."
        ));
    }
    Ok(name.to_string())
}

/// Thư mục đích trên máy học sinh (`subdir`, mặc định `BaiTap`): 1-10
/// thành phần tương đối an toàn, chuẩn hóa dấu phân cách thành `/`.
/// Chặn `..`, đường dẫn tuyệt đối/ổ đĩa/UNC và tên thiết bị Windows
/// ngay ở máy giáo viên thay vì trông chờ agent từ chối.
pub(super) fn validate_dest_subdir(raw: Option<&str>) -> Result<String, String> {
    let raw = raw.map(str::trim).filter(|v| !v.is_empty());
    let Some(raw) = raw else {
        return Ok("BaiTap".to_string());
    };
    if raw.chars().count() > 512 {
        return Err("Thư mục đích gửi bài quá dài (tối đa 512 ký tự).".to_string());
    }
    let segments: Vec<&str> = raw.split(['/', '\\']).collect();
    if segments.is_empty() || segments.len() > 10 {
        return Err(format!(
            "Thư mục đích gửi bài không hợp lệ: '{raw}' (tối đa 10 cấp thư mục)."
        ));
    }
    let mut cleaned = Vec::with_capacity(segments.len());
    for segment in segments {
        let segment = segment.trim();
        if !is_safe_path_component(segment) {
            return Err(format!(
                "Thư mục đích gửi bài không hợp lệ: '{raw}'. Chỉ dùng thư mục tương đối an toàn, ví dụ BaiTap hoặc BaiTap/Nhom1."
            ));
        }
        cleaned.push(segment.to_string());
    }
    Ok(cleaned.join("/"))
}

/// Phân tích IPv4 nghiêm ngặt: 4 octet thập phân, không số 0 dẫn đầu

pub(super) fn list_send_files(send_dir: &str) -> Result<Vec<(String, u64)>, String> {
    let dir = send_dir.trim();
    if dir.is_empty() {
        return Ok(Vec::new());
    }
    let entries = fs::read_dir(dir).map_err(|e| {
        format!("Không đọc được thư mục gửi bài '{dir}': {e}. Thầy chọn lại thư mục gửi bài nhé.")
    })?;
    let mut files: Vec<(String, u64)> = Vec::new();
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        // file_type() không đi theo symlink: liên kết bị bỏ qua, chỉ tệp
        // thường nằm thẳng trong thư mục đã chọn mới được liệt kê/gửi.
        if !file_type.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.is_empty() || name.chars().any(|c| c.is_control()) {
            continue;
        }
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        files.push((name, size));
        if files.len() >= 1_000 {
            break;
        }
    }
    files.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    Ok(files)
}

/// Đọc một tệp từ thư mục gửi đã chọn để gửi như `send-file`.
/// `filename` phải là tên tệp thuần một thành phần (chặn path traversal),
/// tệp phải là tệp thường không phải symlink, dung lượng tối đa như
/// giới hạn body của send-file (16 MB).
pub(super) fn read_send_file(send_dir: &str, filename: &str) -> Result<(String, Vec<u8>), String> {
    let dir = send_dir.trim();
    if dir.is_empty() {
        return Err(
            "Chưa chọn thư mục gửi bài. Thầy chọn thư mục chứa tệp đề/bài tập trước nhé."
                .to_string(),
        );
    }
    let name = filename;
    if name != name.trim() || !is_safe_path_component(name) {
        return Err(format!(
            "Tên tệp không hợp lệ (chỉ tên tệp thuần trong thư mục gửi, chặn path traversal): '{filename}'"
        ));
    }
    let path = PathBuf::from(dir).join(name);
    let meta = fs::symlink_metadata(&path)
        .map_err(|e| format!("Không tìm thấy tệp '{name}' trong thư mục gửi bài '{dir}': {e}"))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(format!(
            "Tệp '{name}' không phải tệp thường trong thư mục gửi bài (không gửi thư mục/liên kết)."
        ));
    }
    if meta.len() > MAX_HTTP_BODY_BYTES as u64 {
        return Err(format!(
            "Tệp '{name}' dung lượng {} bytes vượt giới hạn gửi {} bytes như send-file.",
            meta.len(),
            MAX_HTTP_BODY_BYTES
        ));
    }
    let data = fs::read(&path)
        .map_err(|e| format!("Không đọc được tệp '{name}' trong thư mục gửi bài: {e}"))?;
    if data.len() > MAX_HTTP_BODY_BYTES {
        return Err(format!(
            "Tệp '{name}' vượt giới hạn gửi {} bytes như send-file.",
            MAX_HTTP_BODY_BYTES
        ));
    }
    Ok((name.to_string(), data))
}

/// `?open=none|folder|file` cho gửi tệp/thư mục. Mặc định `folder`
/// (tương thích hành vi cũ: gửi xong mở thư mục chứa, chọn sẵn tệp).
pub(super) fn parse_open_param(query: Option<&str>) -> Result<u8, String> {
    match query
        .and_then(|q| query_param(q, "open"))
        .map(|v| v.trim().to_ascii_lowercase())
        .as_deref()
    {
        None | Some("") | Some("folder") => Ok(PUSH_OPEN_FOLDER),
        Some("none") => Ok(PUSH_OPEN_NONE),
        Some("file") => Ok(PUSH_OPEN_FILE),
        Some(other) => Err(format!(
            "Tham số open không hợp lệ: '{other}'. Thầy chọn open=none (chỉ gửi), open=folder (gửi + mở thư mục chứa) hoặc open=file (gửi + mở file) nhé."
        )),
    }
}

/// Giới hạn an toàn khi gửi cả thư mục: đủ cho bài tập/Scratch/hình ảnh
/// một tiết học, chặn gửi nhầm thư mục khổng lồ làm nghẽn mạng LAN.
pub(super) const MAX_SEND_FOLDER_FILES: usize = 500;
pub(super) const MAX_SEND_FOLDER_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
pub(super) const MAX_SEND_FOLDER_FILE_BYTES: u64 = 15 * 1024 * 1024;
pub(super) const MAX_SEND_FOLDER_DEPTH: usize = 10;

#[derive(Debug)]
pub(super) struct SendFolderFile {
    /// `BaiTap/<gốc>/<thư mục con...>` trên máy học sinh.
    pub(super) dest_subdir: String,
    pub(super) filename: String,
    pub(super) data: Vec<u8>,
}

#[derive(Debug)]
pub(super) struct SendFolderScan {
    pub(super) root_name: String,
    pub(super) files: Vec<SendFolderFile>,
    pub(super) total_bytes: u64,
    pub(super) skipped_symlinks: usize,
    pub(super) skipped_empty_dirs: usize,
}

/// Quét đệ quy thư mục gửi đã chọn để gửi cả thư mục, giữ cấu trúc dưới
/// `Desktop\BaiTap\<tên thư mục gốc>\...` trên máy học sinh.
///
/// An toàn: không đi theo symlink/junction (bỏ qua và đếm), mọi thành
/// phần đường dẫn phải là tên Windows an toàn, chống trùng tên không
/// phân biệt hoa/thường (Windows), giới hạn số tệp/tổng dung lượng/
/// từng tệp/độ sâu. Lỗi tiếng Việt rõ ràng khi chưa chọn thư mục, thư
/// mục rỗng hoặc quá lớn — không gửi một phần rồi mới báo lỗi.
pub(super) fn scan_send_folder(send_dir: &str) -> Result<SendFolderScan, String> {
    let dir = send_dir.trim();
    if dir.is_empty() {
        return Err(
            "Chưa chọn thư mục gửi bài. Thầy chọn thư mục chứa bài tập trước, rồi mới gửi cả thư mục nhé."
                .to_string(),
        );
    }
    let root = PathBuf::from(dir);
    let root_meta = fs::symlink_metadata(&root).map_err(|e| {
        format!("Không đọc được thư mục gửi bài '{dir}': {e}. Thầy chọn lại thư mục gửi bài nhé.")
    })?;
    if !root_meta.is_dir() {
        return Err(format!(
            "Thư mục gửi bài '{dir}' không phải thư mục. Thầy chọn lại thư mục chứa bài tập nhé."
        ));
    }
    let root_name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !is_safe_path_component(&root_name) {
        return Err(format!(
            "Tên thư mục gốc '{root_name}' không dùng được làm thư mục đích trên máy học sinh. Thầy chọn một thư mục con có tên rõ ràng (không phải ổ đĩa gốc) nhé."
        ));
    }

    // (đường dẫn tuyệt đối, các thành phần tương đối từ gốc)
    let mut pending: Vec<(PathBuf, Vec<String>)> = vec![(root.clone(), Vec::new())];
    let mut found: Vec<(Vec<String>, PathBuf, u64)> = Vec::new();
    let mut skipped_symlinks = 0usize;
    let mut skipped_empty_dirs = 0usize;
    let mut total_bytes = 0u64;
    while let Some((current, rel_parts)) = pending.pop() {
        let entries = fs::read_dir(&current)
            .map_err(|e| format!("Không đọc được thư mục '{}': {e}", current.display()))?;
        let mut child_dirs = Vec::new();
        let mut has_file = false;
        for entry in entries {
            let entry = entry.map_err(|e| format!("Lỗi đọc thư mục gửi bài: {e}"))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let file_type = entry
                .file_type()
                .map_err(|e| format!("Lỗi đọc mục '{name}' trong thư mục gửi: {e}"))?;
            // file_type() không đi theo symlink: liên kết bị bỏ qua để
            // không gửi file ngoài thư mục đã chọn.
            if file_type.is_symlink() {
                skipped_symlinks += 1;
                continue;
            }
            if !is_safe_path_component(&name) {
                return Err(format!(
                    "Tên '{}' trong thư mục gửi không dùng được trên máy học sinh (ký tự đặc biệt/tên dành riêng của Windows). Thầy đổi tên rồi gửi lại nhé.",
                    entry.path().display()
                ));
            }
            let mut child_rel = rel_parts.clone();
            child_rel.push(name.clone());
            if file_type.is_dir() {
                if child_rel.len() > MAX_SEND_FOLDER_DEPTH {
                    return Err(format!(
                        "Thư mục gửi lồng quá sâu (hơn {MAX_SEND_FOLDER_DEPTH} cấp tại '{}'). Thầy chọn thư mục bài tập gọn hơn nhé.",
                        entry.path().display()
                    ));
                }
                child_dirs.push((entry.path(), child_rel));
            } else if file_type.is_file() {
                has_file = true;
                let size = entry
                    .metadata()
                    .map(|m| m.len())
                    .map_err(|e| format!("Lỗi đọc kích thước '{}': {e}", entry.path().display()))?;
                if size > MAX_SEND_FOLDER_FILE_BYTES {
                    return Err(format!(
                        "Tệp '{}' dung lượng {size} bytes vượt giới hạn {MAX_SEND_FOLDER_FILE_BYTES} bytes cho một tệp khi gửi cả thư mục. Thầy nén hoặc gửi riêng tệp nhỏ hơn nhé.",
                        entry.path().display()
                    ));
                }
                total_bytes = total_bytes.saturating_add(size);
                if total_bytes > MAX_SEND_FOLDER_TOTAL_BYTES {
                    return Err(format!(
                        "Cả thư mục gửi vượt giới hạn tổng {MAX_SEND_FOLDER_TOTAL_BYTES} bytes. Thầy chia nhỏ thư mục rồi gửi từng phần nhé."
                    ));
                }
                found.push((child_rel, entry.path(), size));
                if found.len() > MAX_SEND_FOLDER_FILES {
                    return Err(format!(
                        "Thư mục gửi có hơn {MAX_SEND_FOLDER_FILES} tệp. Thầy chia nhỏ thư mục rồi gửi từng phần nhé."
                    ));
                }
            }
            // Mục đặc biệt khác (không phải tệp/thư mục thường) bị bỏ qua.
        }
        if !rel_parts.is_empty() && !has_file && child_dirs.is_empty() {
            skipped_empty_dirs += 1;
        }
        pending.extend(child_dirs);
    }

    if found.is_empty() {
        return Err(format!(
            "Thư mục gửi bài '{dir}' đang trống (không có tệp nào{}). Thầy đặt bài tập vào thư mục rồi gửi lại nhé.",
            if skipped_symlinks > 0 {
                ", chỉ có liên kết symlink/junction bị bỏ qua"
            } else {
                ""
            }
        ));
    }
    // Thứ tự ổn định theo đường dẫn tương đối; chống trùng tên không
    // phân biệt hoa/thường vì Windows coi chúng là một.
    found.sort_by(|a, b| {
        a.0.join("/")
            .to_lowercase()
            .cmp(&b.0.join("/").to_lowercase())
    });
    for pair in found.windows(2) {
        if pair[0]
            .0
            .join("/")
            .eq_ignore_ascii_case(&pair[1].0.join("/"))
        {
            return Err(format!(
                "Thư mục gửi có hai tệp trùng tên không phân biệt hoa/thường ('{}'), Windows trên máy học sinh sẽ ghi đè nhau. Thầy đổi tên một tệp rồi gửi lại nhé.",
                pair[0].0.join("/")
            ));
        }
    }

    let mut files = Vec::with_capacity(found.len());
    let mut read_total = 0u64;
    for (rel_parts, path, _size) in found {
        let data =
            fs::read(&path).map_err(|e| format!("Không đọc được tệp '{}': {e}", path.display()))?;
        if data.len() as u64 > MAX_SEND_FOLDER_FILE_BYTES {
            return Err(format!(
                "Tệp '{}' vượt giới hạn {MAX_SEND_FOLDER_FILE_BYTES} bytes cho một tệp khi gửi cả thư mục.",
                path.display()
            ));
        }
        read_total = read_total.saturating_add(data.len() as u64);
        if read_total > MAX_SEND_FOLDER_TOTAL_BYTES {
            return Err(format!(
                "Cả thư mục gửi vượt giới hạn tổng {MAX_SEND_FOLDER_TOTAL_BYTES} bytes. Thầy chia nhỏ thư mục rồi gửi từng phần nhé."
            ));
        }
        let filename = rel_parts.last().cloned().unwrap_or_default();
        let mut dest_parts = vec!["BaiTap".to_string(), root_name.clone()];
        dest_parts.extend(rel_parts[..rel_parts.len() - 1].iter().cloned());
        files.push(SendFolderFile {
            dest_subdir: dest_parts.join("/"),
            filename,
            data,
        });
    }
    Ok(SendFolderScan {
        root_name,
        files,
        total_bytes: read_total,
        skipped_symlinks,
        skipped_empty_dirs,
    })
}

/// Open a server-derived folder in Windows Explorer. Returns whether a
/// folder window was actually launched (false on non-Windows builds and
/// in unit tests, where the path is still reported to the UI). Explorer
/// exits with code 1 even on success, so only spawn errors are failures.
/// Tests must never launch a real Explorer window: on a Windows CI runner
/// it can hold the collected-files directory open and pollute the run,
/// while the route/path-derivation behaviour under test is identical.
pub(super) fn open_folder_in_explorer(path: &std::path::Path) -> Result<bool, String> {
    #[cfg(all(windows, not(test)))]
    {
        qlpm_common::system_tools::system_tool_command("explorer.exe")?
            .arg(path)
            .spawn()
            .map(|_| true)
            .map_err(|e| format!("Không mở được Explorer cho '{}': {e}", path.display()))
    }
    #[cfg(any(not(windows), test))]
    {
        let _ = path;
        Ok(false)
    }
}
