use super::*;

pub(super) fn newest_collected_dir_on_disk(
    root: &std::path::Path,
    room_name: &str,
) -> Option<PathBuf> {
    let mut best: Option<(SystemTime, PathBuf)> = None;
    let room_dir = root.join(room_dir_name(room_name));
    for room in [room_dir] {
        let Ok(dates) = fs::read_dir(&room) else { continue };
        for date in dates.flatten() {
            let Ok(sessions) = fs::read_dir(date.path()) else { continue };
            for session in sessions.flatten() {
                let path = session.path();
                if !path.is_dir() {
                    continue;
                }
                let mtime = session
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(UNIX_EPOCH);
                if best.as_ref().map(|(t, _)| mtime > *t).unwrap_or(true) {
                    best = Some((mtime, path));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

/// Classify a failed pre-Hello handshake read into a teacher-readable
/// reason that distinguishes a handshake timeout (TCP connected but no
/// Hello arrived) from the peer simply going away or sending garbage.
/// Pure string mapping so it is unit-testable without waiting out the
/// real 10 s handshake deadline.

/// Sanitize an untrusted `relative_path` from a student agent down to a safe single-segment basename.
/// Prevents any `..`, drive-letter, or directory traversal escape.
pub fn sanitize_basename(raw_path: &str) -> String {
    let candidate = raw_path
        .split(['/', '\\'])
        .rev()
        .find(|seg| {
            let trimmed = seg.trim();
            !trimmed.is_empty() && trimmed != "." && trimmed != ".."
        })
        .unwrap_or("");

    let cleaned = sanitize_component_chars(candidate);
    if !cleaned.chars().any(char::is_alphanumeric) {
        "collected_file.bin".to_string()
    } else {
        cleaned
    }
}

/// Sanitize a machine ID so it can safely be used as a single directory component under `BaiDaThu/`.
pub fn sanitize_machine_dir(machine_id: &str) -> String {
    let cleaned = sanitize_component_chars(machine_id);
    if !cleaned.chars().any(char::is_alphanumeric) {
        "unknown_station".to_string()
    } else {
        cleaned
    }
}

pub(super) fn sanitize_component_chars(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if matches!(
            ch,
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0'
        ) || ch.is_control()
        {
            out.push('_');
        } else {
            out.push(ch);
        }
    }
    let mut no_traversal = out;
    while no_traversal.contains("..") {
        no_traversal = no_traversal.replace("..", "_");
    }
    let cleaned = no_traversal
        .trim_matches(|c: char| c == '.' || c.is_whitespace())
        .to_string();
    // Tên thiết bị Windows (CON/NUL/COM1... kể cả có đuôi tệp) không
    // bao giờ được dùng nguyên văn làm thành phần đường dẫn: phòng,
    // máy hay tệp thu bài mang tên đó vẫn ghi được thành thư mục/tệp
    // thật nhờ tiền tố `_`.
    if is_windows_reserved_name(&cleaned) {
        format!("_{cleaned}")
    } else {
        cleaned
    }
}

/// Tên thư mục của một phòng dưới thư mục thu bài: một thành phần an
/// toàn (đã tránh tên thiết bị Windows), phòng không còn ký tự chữ/số
/// nào thì dùng tên dự phòng cố định.
pub(super) fn room_dir_name(room_name: &str) -> String {
    let room = sanitize_component_chars(room_name.trim());
    if room.chars().any(char::is_alphanumeric) {
        room
    } else {
        "PhongTinHoc".to_string()
    }
}


/// Sanitize an untrusted collected `relative_path` into safe path
/// segments, preserving subdirectories (`Nhom1/BaiLam.docx`) while
/// dropping `.`/`..`/empty segments and Windows-reserved names, so the
/// result can never escape the session directory.
pub(super) fn sanitize_relative_segments(relative_path: &str) -> Vec<String> {
    // Tên thiết bị Windows đã được `sanitize_component_chars` tiền tố
    // `_` cho từng thành phần.
    let mut segments: Vec<String> = relative_path
        .split(['/', '\\'])
        .map(|seg| seg.trim())
        .filter(|seg| !seg.is_empty() && *seg != "." && *seg != "..")
        .map(sanitize_component_chars)
        .filter(|seg| !seg.is_empty())
        .take(16)
        .collect();
    if segments.is_empty() || !segments.last().map(|s| s.chars().any(char::is_alphanumeric)).unwrap_or(false) {
        segments.push("collected_file.bin".to_string());
    }
    segments
}

/// `<collect_dir>/<room>/<YYYY-MM-DD>/<HHmmss>_<machine_id>` for one
/// collection session. `collect_root` đã là thư mục giáo viên chọn
/// (mặc định `server_data/BaiDaThu`) nên không lồng thêm `BaiDaThu`.
/// Room/machine are sanitized to single components.
pub(super) fn collected_session_dir(
    collect_root: &std::path::Path,
    room_name: &str,
    machine_id: &str,
    date_ymd: &str,
    time_hms: &str,
) -> PathBuf {
    collect_root
        .join(room_dir_name(room_name))
        .join(date_ymd)
        .join(format!("{time_hms}_{}", sanitize_machine_dir(machine_id)))
}

pub(super) fn save_collected_file_to(
    session_dir: &std::path::Path,
    relative_path: &str,
    data: &[u8],
) -> Result<PathBuf, String> {
    let segments = sanitize_relative_segments(relative_path);
    let mut dest_path = session_dir.to_path_buf();
    for seg in &segments {
        dest_path.push(seg);
    }
    if !dest_path.starts_with(session_dir) {
        return Err("Đường dẫn tệp thu bài không hợp lệ".to_string());
    }
    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            format!("Không tạo được thư mục thu bài '{}': {e}", parent.display())
        })?;
    }
    fs::write(&dest_path, data)
        .map_err(|e| format!("Không ghi được tệp thu bài '{}': {e}", dest_path.display()))?;
    Ok(dest_path)
}

/// Save one FileCollected into its (station, request_id) session directory,
/// creating the directory on the first file, and update station/shared
/// collection state. All files of the same request share one directory.
///
/// Chỉ nhận tệp thuộc phiên thu giáo viên đã yêu cầu và đang chờ của
/// đúng máy/kết nối này: `request_id` lạ, phiên đã hết hạn, tổng dung
/// lượng phiên vượt 500 MB hoặc số tệp vượt trần đều bị từ chối trước
/// khi ghi đĩa (người gọi ghi nhật ký + báo giáo viên, và đánh dấu
/// phiên lỗi lưu để chế độ kiểm tra không xóa bài trên máy học sinh).
pub(super) fn handle_file_collected(
    shared: &ServerShared,
    machine_id: &str,
    conn_id: u64,
    // Phòng của chính kết nối đã xác thực (không phải phòng đang phục
    // vụ lúc ghi xong): chuyển phòng giữa chừng không đổi thư mục lưu
    // bài của phòng cũ sang phòng mới, và latest_collected_dir gắn
    // generation này nên không ghi ngược vào phòng mới.
    room: &ActiveRoom,
    request_id: u64,
    relative_path: &str,
    data: &[u8],
) -> Result<PathBuf, String> {
    let room_name = room.name.clone();
    // Lấy thư mục thu ngoài khóa stations (tránh khóa lồng nhau).
    let collect_dir_setting = shared
        .paths_settings
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .collect_dir
        .clone();
    let data_len = data.len() as u64;
    let session_dir = {
        let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        let st = guard
            .get_mut(machine_id)
            .filter(|st| st.conn_id == conn_id)
            .ok_or_else(|| "Máy trạm không còn kết nối".to_string())?;
        // Không tự tạo phiên: chỉ phiên đã đăng ký khi giáo viên gửi
        // lệnh thu (send_collect / gửi trực tiếp CollectFiles) mới hợp lệ.
        let expired = match st.collect_sessions.get(&request_id) {
            None => {
                return Err(format!(
                    "tệp thu không thuộc yêu cầu thu bài nào đang chờ của máy này (request_id {request_id}); đã từ chối, không ghi đĩa"
                ));
            }
            Some(session) => session.created.elapsed() > MAX_COLLECT_SESSION_AGE,
        };
        if expired {
            st.collect_sessions.remove(&request_id);
            return Err(format!(
                "phiên thu bài (request_id {request_id}) đã quá hạn {} phút; đã từ chối tệp, giáo viên thu lại giúp em",
                MAX_COLLECT_SESSION_AGE.as_secs() / 60
            ));
        }
        let session = st
            .collect_sessions
            .get_mut(&request_id)
            .expect("phiên thu vừa kiểm tra tồn tại");
        if session.file_count >= MAX_COLLECT_FILES_PER_SESSION {
            return Err(format!(
                "phiên thu bài đã chạm trần {MAX_COLLECT_FILES_PER_SESSION} tệp; đã từ chối tệp '{relative_path}'"
            ));
        }
        if session.total_bytes.saturating_add(data_len) > MAX_COLLECT_BYTES {
            return Err(format!(
                "tổng dung lượng phiên thu bài vượt trần {} MB (đã nhận {} bytes, tệp '{relative_path}' thêm {data_len} bytes); đã từ chối tệp này",
                MAX_COLLECT_BYTES / (1024 * 1024),
                session.total_bytes
            ));
        }
        // Giữ chỗ dung lượng ngay trong khóa để tệp song song (nếu có)
        // không cùng vượt trần; ghi đĩa lỗi sẽ hoàn lại ở dưới.
        session.total_bytes += data_len;
        if session.dir.is_none() {
            let (date_ymd, time_hms) = local_date_time_strings();
            let root = collect_root(&collect_dir_setting, &shared.data_dir);
            session.dir = Some(collected_session_dir(
                &root,
                &room_name,
                machine_id,
                &date_ymd,
                &time_hms,
            ));
        }
        session.dir.clone().unwrap()
    };

    let saved_path = match save_collected_file_to(&session_dir, relative_path, data) {
        Ok(path) => path,
        Err(err) => {
            // Hoàn lại dung lượng đã giữ chỗ; người gọi đánh dấu
            // save_error cho phiên.
            let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(st) = guard.get_mut(machine_id) {
                if st.conn_id == conn_id {
                    if let Some(session) = st.collect_sessions.get_mut(&request_id) {
                        session.total_bytes = session.total_bytes.saturating_sub(data_len);
                    }
                }
            }
            return Err(err);
        }
    };
    let sha256_hex = hex_encode(&sha256(data));

    {
        let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(st) = guard.get_mut(machine_id) {
            if st.conn_id == conn_id && st.room_generation == room.generation {
                if let Some(session) = st.collect_sessions.get_mut(&request_id) {
                    session.file_count += 1;
                    // total_bytes đã cộng lúc giữ chỗ, không cộng lại.
                    session.files.push(CollectedFileRecord {
                        relative_path: relative_path.to_string(),
                        saved_path: saved_path.clone(),
                        bytes: data_len,
                        sha256_hex,
                    });
                }
                st.collected_dir = session_dir.to_string_lossy().into_owned();
                if st.collected_files.len() < 1_000 {
                    st.collected_files
                        .push(saved_path.to_string_lossy().into_owned());
                }
            }
        }
    }
    {
        // Tệp của phòng cũ ghi xong muộn không ghi đè con trỏ thư mục
        // gần nhất của phòng mới (generation lớn hơn): đường đọc lọc
        // theo generation nên không lộ phòng cũ, nhưng ghi đè sẽ làm
        // mất con trỏ phòng mới và phải quét đĩa lại.
        let mut latest = shared
            .latest_collected_dir
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if latest
            .as_ref()
            .map(|(gen, _)| room.generation >= *gen)
            .unwrap_or(true)
        {
            *latest = Some((room.generation, session_dir));
        }
    }
    Ok(saved_path)
}

/// Enriched CollectFiles ack summary from the server-side session stats.
/// Returns `(log_ok, summary)`; 0 files is a clear warning (log_ok=false)
/// even though the agent ack itself succeeded.
pub(super) fn collect_ack_summary(ok: bool, agent_summary: &str, session: &CollectSession) -> (bool, String) {
    let dir_text = session
        .dir
        .as_ref()
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !ok {
        if session.file_count > 0 {
            return (
                false,
                format!(
                    "Thu bài thất bại một phần: {agent_summary} (đã nhận {} tệp, {} bytes vào '{dir_text}')",
                    session.file_count, session.total_bytes
                ),
            );
        }
        return (false, format!("Thu bài thất bại: {agent_summary}"));
    }
    if session.file_count == 0 {
        return (
            false,
            format!(
                "⚠ Thu được 0 tệp: thư mục nộp bài trống hoặc chưa có bài. ({agent_summary})"
            ),
        );
    }
    (
        true,
        format!(
            "Đã thu {} tệp ({} bytes) vào '{dir_text}'",
            session.file_count, session.total_bytes
        ),
    )
}

/// Parse `Đã thu <n> tệp ...` agent summaries (fallback when no session
/// was registered for the ack's request_id).
pub(super) fn parse_collect_ack_count(summary: &str) -> Option<usize> {
    parse_collect_ack_count_bytes(summary).map(|(count, _)| count)
}

/// Parse `Đã thu <n> tệp (<b> bytes) ...` agent summaries.
pub(super) fn parse_collect_ack_count_bytes(summary: &str) -> Option<(usize, u64)> {
    let rest = summary.strip_prefix("Đã thu ")?;
    let (num, tail) = rest.split_once(' ')?;
    let tail = tail.strip_prefix("tệp (")?;
    let (bytes, _) = tail.split_once(" bytes)")?;
    Some((num.parse::<usize>().ok()?, bytes.parse::<u64>().ok()?))
}

/// Quyết định pha 2 chế độ kiểm tra: chỉ trả danh sách tệp được xóa
/// kèm `checks` song song `(size, sha256_hex)` của dữ liệu đã nhận khi
/// máy giáo viên đã nhận **và kiểm chứng** đủ bài (đọc lại tệp đã lưu,
/// khớp dung lượng và SHA-256). Mọi trường hợp còn lại (thu rỗng, ack
/// lỗi/thu một phần, lưu lỗi, số tệp/dung lượng lệch, tệp đã lưu
/// thiếu/sai nội dung, trùng đường dẫn) đều trả lý do và tuyệt đối
/// không xóa gì trên máy học sinh. Hàm làm I/O đĩa nên người gọi phải
/// chạy ngoài khóa `stations`.
pub(super) fn exam_delete_decision(
    ack_ok: bool,
    ack_summary: &str,
    session: &CollectSession,
) -> Result<(Vec<String>, Vec<(u64, String)>), String> {
    if !session.source_dir.trim().eq_ignore_ascii_case("NopBai") {
        return Err(format!(
            "bài thu từ thư mục '{}' không phải Desktop\\NopBai",
            session.source_dir
        ));
    }
    if !ack_ok {
        return Err("máy học sinh báo thu bài lỗi hoặc thu thiếu một phần".to_string());
    }
    if ack_summary.contains("bị bỏ qua do vượt giới hạn") {
        return Err("một số tệp bị bỏ qua do vượt giới hạn dung lượng thu bài".to_string());
    }
    if session.file_count == 0 || session.files.is_empty() {
        return Err("thu được 0 tệp".to_string());
    }
    if session.save_error {
        return Err("có tệp không lưu được trên máy giáo viên".to_string());
    }
    let Some((ack_count, ack_bytes)) = parse_collect_ack_count_bytes(ack_summary) else {
        return Err("không đọc được số tệp/dung lượng trong xác nhận thu bài".to_string());
    };
    if ack_count != session.file_count
        || ack_count != session.files.len()
        || ack_bytes != session.total_bytes
    {
        return Err(format!(
            "số liệu không khớp (máy học sinh báo {ack_count} tệp/{ack_bytes} bytes, máy giáo viên đã lưu {} tệp/{} bytes)",
            session.file_count, session.total_bytes
        ));
    }
    let mut seen_relative: HashSet<&str> = HashSet::new();
    let mut seen_saved: HashSet<&PathBuf> = HashSet::new();
    for file in &session.files {
        if !seen_relative.insert(file.relative_path.as_str())
            || !seen_saved.insert(&file.saved_path)
        {
            return Err(format!(
                "đường dẫn tệp thu bị trùng ('{}') nên không chắc chắn đã lưu đủ từng tệp",
                file.relative_path
            ));
        }
        match fs::read(&file.saved_path) {
            Ok(saved) if saved.len() as u64 == file.bytes => {
                if hex_encode(&sha256(&saved)) != file.sha256_hex {
                    return Err(format!(
                        "tệp đã lưu '{}' trên máy giáo viên không khớp SHA-256 của dữ liệu đã nhận",
                        file.saved_path.display()
                    ));
                }
            }
            Ok(saved) => {
                return Err(format!(
                    "tệp đã lưu '{}' trên máy giáo viên có dung lượng {} bytes, không khớp {} bytes đã nhận",
                    file.saved_path.display(),
                    saved.len(),
                    file.bytes
                ));
            }
            Err(e) => {
                return Err(format!(
                    "không kiểm chứng được tệp đã lưu '{}' trên máy giáo viên: {e}",
                    file.saved_path.display()
                ));
            }
        }
    }
    Ok((
        session
            .files
            .iter()
            .map(|f| f.relative_path.clone())
            .collect(),
        session
            .files
            .iter()
            .map(|f| (f.bytes, f.sha256_hex.clone()))
            .collect(),
    ))
}


impl TeacherServerHandle {
    /// Directory the "open collected folder" action should open: the most
    /// recent collection directory
    /// (`<collect_dir>/<room>/<date>/<HHmmss>_<id>`), or the collect root
    /// giáo viên đã chọn when nothing has been collected yet. The root
    /// is created so Explorer always has a real folder to open. The path is
    /// derived only from server state/disk, never from client input.
    pub fn collected_open_target(&self) -> PathBuf {
        // Tên phòng + generation lấy trong cùng một bản chụp; chỉ
        // clone đường dẫn trong khóa, kiểm tra/quét đĩa làm ngoài khóa
        // và chỉ trong thư mục của phòng trong bản chụp. Sau khi quét
        // đĩa kiểm lại generation: nếu giáo viên vừa chuyển phòng
        // giữa chừng thì thử lại theo phòng mới thay vì trả thư mục
        // bài thu của phòng cũ. Thử tối đa vài vòng (chuyển phòng liên
        // tục) rồi rơi về thư mục gốc của phòng hiện tại.
        for _ in 0..4 {
            let room = active_room_snapshot(&self.shared);
            let root = collect_root(
                &self.paths_settings().collect_dir,
                &self.shared.data_dir,
            );
            let latest = {
                self.shared
                    .latest_collected_dir
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone()
            }
            .and_then(|(gen, dir)| (gen == room.generation).then_some(dir));
            let latest = latest
                .filter(|p| p.is_dir())
                .or_else(|| newest_collected_dir_on_disk(&root, &room.name));
            if active_room_snapshot(&self.shared).generation != room.generation {
                continue;
            }
            return match latest {
                Some(dir) => dir,
                None => {
                    let _ = fs::create_dir_all(&root);
                    root
                }
            };
        }
        let root = collect_root(
            &self.paths_settings().collect_dir,
            &self.shared.data_dir,
        );
        let _ = fs::create_dir_all(&root);
        root
    }

}
