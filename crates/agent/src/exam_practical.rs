//! Thi thực hành hỗn hợp trên máy học sinh (đợt 3).
//!
//! Nguyên tắc an toàn:
//! - Chỉ làm việc trong một thư mục riêng của ca thi trên Desktop.
//! - Tự sao lưu không bao giờ xóa file học sinh.
//! - Chỉ xóa đúng file trong manifest pha 2 sau khi kiểm lại dung lượng
//!   và SHA-256 tại thời điểm xóa; file đã sửa sau thu được giữ lại.
//! - Ứng dụng ngoài danh sách chỉ bị đóng khi có cửa sổ, không phải tiến
//!   trình hệ thống/được bảo vệ/MayTram/Explorer shell thật.

use qlpm_common::crypto::{hex_encode, sha256};
use qlpm_common::practical::{
    deserialize_practical_config, normalize_relative_path, PracticalConfig, MAX_PRACTICAL_FILES,
    MAX_PRACTICAL_FILE_BYTES, MAX_PRACTICAL_TOTAL_BYTES,
};
use qlpm_common::wire::AgentPacket;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub type PacketFn = Arc<dyn Fn(AgentPacket) -> Result<(), String> + Send + Sync>;
pub type ViolationFn = Arc<dyn Fn(u8, String) + Send + Sync>;

#[derive(Clone)]
struct Assembly {
    total_size: u64,
    sha256_hex: String,
    data: Vec<u8>,
    received: Vec<bool>,
}

#[derive(Clone)]
struct State {
    session_id: String,
    config: PracticalConfig,
    config_text: String,
    folder_name: String,
    folder_path: PathBuf,
    state_path: PathBuf,
    active: bool,
    paused: bool,
    finished: bool,
    submitted: bool,
    execute_os: bool,
    send: PacketFn,
    violation: ViolationFn,
    assemblies: HashMap<(String, String), Assembly>,
    restore_overwrite: bool,
    last_autosave: Instant,
    last_enforce: Instant,
    reported_pids: HashMap<u32, Instant>,
    status_message: String,
}

fn global() -> &'static Mutex<Option<State>> {
    static STATE: OnceLock<Mutex<Option<State>>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(None))
}

fn lock() -> std::sync::MutexGuard<'static, Option<State>> {
    global().lock().unwrap_or_else(|e| e.into_inner())
}

fn safe_folder_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty()
        || name.len() > 120
        || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || name == "."
        || name == ".."
        || name.ends_with('.')
        || name.ends_with(' ')
    {
        return Err(format!("Tên thư mục ca thi không hợp lệ: '{raw}'"));
    }
    Ok(name.to_string())
}

fn ensure_exam_folder(desktop: &Path, folder_name: &str) -> Result<PathBuf, String> {
    fs::create_dir_all(desktop)
        .map_err(|e| format!("Không tạo được Desktop '{}': {e}", desktop.display()))?;
    if let Ok(meta) = fs::symlink_metadata(desktop) {
        if crate::actions::is_dangerous_link(desktop, &meta) {
            return Err("Desktop là liên kết/junction nên không tạo thư mục ca thi qua đó.".into());
        }
    }
    let folder = desktop.join(folder_name);
    if let Ok(meta) = fs::symlink_metadata(&folder) {
        if crate::actions::is_dangerous_link(&folder, &meta) {
            return Err(format!(
                "Thư mục ca thi '{}' là liên kết/junction nên bị từ chối.",
                folder.display()
            ));
        }
        if !crate::actions::metadata_is_dir(&meta) {
            return Err(format!(
                "Đường dẫn ca thi '{}' đã tồn tại nhưng không phải thư mục.",
                folder.display()
            ));
        }
    }
    fs::create_dir_all(&folder)
        .map_err(|e| format!("Không tạo được thư mục ca thi '{}': {e}", folder.display()))?;
    let canon_desktop = fs::canonicalize(desktop)
        .map_err(|e| format!("Không xác định được Desktop '{}': {e}", desktop.display()))?;
    let canon_folder = fs::canonicalize(&folder).map_err(|e| {
        format!(
            "Không xác định được thư mục ca thi '{}': {e}",
            folder.display()
        )
    })?;
    if !canon_folder.starts_with(&canon_desktop) {
        return Err("Thư mục ca thi nằm ngoài Desktop nên bị từ chối.".into());
    }
    Ok(folder)
}

fn persist(state: &State) {
    if let Some(parent) = state.state_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let text = format!(
        "QLPM_PRACTICAL_AGENT_V1\n{}\n{}\n{}\n{}\n{}\n---CONFIG---\n{}",
        state.session_id,
        state.folder_name,
        state.folder_path.display(),
        if state.finished {
            "finished"
        } else if state.submitted {
            "submitted"
        } else if state.paused {
            "paused"
        } else {
            "active"
        },
        state.status_message.replace('\n', " "),
        state.config_text
    );
    let tmp = state.state_path.with_extension("tmp");
    if fs::write(&tmp, text).is_ok() {
        let _ = fs::rename(&tmp, &state.state_path).or_else(|_| {
            let _ = fs::remove_file(&state.state_path);
            fs::rename(&tmp, &state.state_path)
        });
    }
}

fn ensure_monitor() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("qlpm-exam-practical".to_string())
            .spawn(|| loop {
                std::thread::sleep(Duration::from_secs(1));
                let snapshot = {
                    let guard = lock();
                    guard.as_ref().cloned()
                };
                let Some(state) = snapshot else { continue };
                if !state.active || state.paused || state.finished {
                    continue;
                }
                if state.config.block_other_apps
                    && state.execute_os
                    && state.last_enforce.elapsed() >= Duration::from_secs(2)
                {
                    {
                        let mut guard = lock();
                        if let Some(current) = guard.as_mut() {
                            current.last_enforce = Instant::now();
                        }
                    }
                    enforce_allowed_apps(&state);
                }
                if !state.submitted
                    && state.last_autosave.elapsed()
                        >= Duration::from_secs(state.config.autosave_secs.max(15) as u64)
                {
                    let _ = send_transfer(1);
                }
            });
    });
}

pub fn start(
    desktop: &Path,
    state_path: PathBuf,
    session_id: String,
    config_text: String,
    folder_name: String,
    execute_os: bool,
    send: PacketFn,
    violation: ViolationFn,
) -> Result<String, String> {
    let config = deserialize_practical_config(&config_text)?;
    if !config.enabled {
        return Err("Cấu hình thực hành đang tắt.".into());
    }
    let folder_name = safe_folder_name(&folder_name)?;
    let folder_path = ensure_exam_folder(desktop, &folder_name)?;
    let folder_had_files = scan_folder(&folder_path).0.len() > 0;
    let (same_session, was_finished_or_submitted) = {
        let guard = lock();
        guard
            .as_ref()
            .map(|s| {
                (
                    s.session_id == session_id && s.folder_path == folder_path,
                    s.finished || s.submitted,
                )
            })
            .unwrap_or((false, false))
    };
    let restore_overwrite =
        !folder_had_files || was_finished_or_submitted || !same_session && !folder_had_files;
    let allowed = config
        .allowed_apps
        .iter()
        .map(|app| app_label(app))
        .collect::<Vec<_>>()
        .join(", ");
    let state = State {
        session_id,
        config,
        config_text,
        folder_name: folder_name.clone(),
        folder_path: folder_path.clone(),
        state_path,
        active: true,
        paused: false,
        finished: false,
        submitted: false,
        execute_os,
        send,
        violation,
        assemblies: HashMap::new(),
        restore_overwrite,
        last_autosave: Instant::now(),
        last_enforce: Instant::now() - Duration::from_secs(10),
        reported_pids: HashMap::new(),
        status_message: "Đã mở thư mục ca thi thực hành".to_string(),
    };
    persist(&state);
    {
        let mut guard = lock();
        *guard = Some(state);
    }
    ensure_monitor();
    Ok(format!(
        "Đã tạo/mở thư mục ca thi Desktop\\{folder_name}; ứng dụng được phép: {allowed}"
    ))
}

pub fn config() -> Option<PracticalConfig> {
    lock().as_ref().map(|s| s.config.clone())
}

pub fn is_active_for(session_id: &str) -> bool {
    lock()
        .as_ref()
        .map(|s| s.session_id == session_id && s.active && !s.finished)
        .unwrap_or(false)
}

fn target_path(folder: &Path, relative_path: &str) -> Result<PathBuf, String> {
    let relative = normalize_relative_path(relative_path)?;
    let mut path = folder.to_path_buf();
    for part in relative.split('/') {
        path.push(part);
    }
    Ok(path)
}

fn write_restored_file(
    state: &State,
    relative_path: &str,
    data: &[u8],
    sha: &str,
) -> Result<String, String> {
    let relative = normalize_relative_path(relative_path)?;
    let target = target_path(&state.folder_path, &relative)?;
    if let Some(parent) = target.parent() {
        // Tạo từng cấp qua ensure_dir_under để chặn junction trung gian.
        crate::actions::ensure_dir_under(&state.folder_path, parent)?;
    }
    if let Ok(meta) = fs::symlink_metadata(&target) {
        if crate::actions::is_dangerous_link(&target, &meta) {
            return Err(format!("Từ chối ghi qua liên kết/junction: {relative}"));
        }
        if crate::actions::metadata_is_dir(&meta) {
            return Err(format!(
                "Đường dẫn {relative} đang là thư mục, không ghi file qua đó."
            ));
        }
        if let Ok(existing) = fs::read(&target) {
            let existing_sha = hex_encode(&sha256(&existing));
            if existing_sha == sha {
                return Ok(format!("File {relative} đã đúng bản khôi phục"));
            }
            let starter_sha = state
                .config
                .starter_files
                .iter()
                .find(|f| f.relative_path.eq_ignore_ascii_case(&relative))
                .map(|f| f.sha256_hex.as_str());
            let untouched_starter = starter_sha == Some(existing_sha.as_str());
            if !state.restore_overwrite && !untouched_starter {
                return Ok(format!(
                    "Giữ nguyên file {relative} đang làm trên máy học sinh, không ghi đè bằng bản khôi phục"
                ));
            }
        }
    }
    let tmp = target.with_extension("qlpm-tmp");
    fs::write(&tmp, data).map_err(|e| format!("Không ghi được file tạm {relative}: {e}"))?;
    let readback =
        fs::read(&tmp).map_err(|e| format!("Không đọc lại được file tạm {relative}: {e}"))?;
    if hex_encode(&sha256(&readback)) != sha {
        let _ = fs::remove_file(&tmp);
        return Err(format!(
            "File {relative} ghi xong nhưng SHA-256 không khớp."
        ));
    }
    if target.exists() {
        fs::remove_file(&target).map_err(|e| {
            format!("Không thay thế được file {relative} (có thể đang mở trong ứng dụng): {e}")
        })?;
    }
    fs::rename(&tmp, &target)
        .map_err(|e| format!("Không hoàn tất khôi phục file {relative}: {e}"))?;
    Ok(format!("Đã khôi phục file {relative}"))
}

pub fn receive_chunk(
    session_id: &str,
    transfer_id: &str,
    relative_path: &str,
    offset: u64,
    total_size: u64,
    sha256_hex: &str,
    data: &[u8],
) -> Result<Option<String>, String> {
    let relative = normalize_relative_path(relative_path)?;
    if total_size > MAX_PRACTICAL_FILE_BYTES
        || offset.saturating_add(data.len() as u64) > total_size
    {
        return Err("Đoạn file dữ liệu/khôi phục vượt giới hạn dung lượng.".into());
    }
    let completed = {
        let mut guard = lock();
        let state = guard
            .as_mut()
            .ok_or_else(|| "Máy học sinh chưa nhận cấu hình thực hành.".to_string())?;
        if state.session_id != session_id {
            return Err("Đoạn file thực hành thuộc ca khác.".into());
        }
        let key = (transfer_id.to_string(), relative.clone());
        let assembly = state
            .assemblies
            .entry(key.clone())
            .or_insert_with(|| Assembly {
                total_size,
                sha256_hex: sha256_hex.to_string(),
                data: vec![0; total_size as usize],
                received: vec![false; total_size as usize],
            });
        if assembly.total_size != total_size || assembly.sha256_hex != sha256_hex {
            return Err("Đoạn file khôi phục không khớp kích thước/SHA-256 trước đó.".into());
        }
        let start = offset as usize;
        let end = start + data.len();
        assembly.data[start..end].copy_from_slice(data);
        for flag in &mut assembly.received[start..end] {
            *flag = true;
        }
        if assembly.received.iter().all(|v| *v) {
            let done = state.assemblies.remove(&key).expect("assembly vừa tồn tại");
            Some((state.clone(), done))
        } else {
            None
        }
    };
    let Some((state, assembly)) = completed else {
        return Ok(None);
    };
    if hex_encode(&sha256(&assembly.data)) != assembly.sha256_hex {
        return Err(format!(
            "File {relative} nhận đủ đoạn nhưng SHA-256 không khớp."
        ));
    }
    write_restored_file(&state, &relative, &assembly.data, &assembly.sha256_hex).map(Some)
}

fn scan_folder(folder: &Path) -> (Vec<(String, PathBuf, u64)>, Vec<String>) {
    let mut files = Vec::new();
    let mut problems = Vec::new();
    fn walk(
        root: &Path,
        dir: &Path,
        files: &mut Vec<(String, PathBuf, u64)>,
        problems: &mut Vec<String>,
    ) {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) => {
                problems.push(format!("không đọc được thư mục {}: {e}", dir.display()));
                return;
            }
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(e) => {
                    problems.push(format!("không đọc được mục trong {}: {e}", dir.display()));
                    continue;
                }
            };
            let path = entry.path();
            let meta = match fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                Err(e) => {
                    problems.push(format!("không kiểm tra được {}: {e}", path.display()));
                    continue;
                }
            };
            if crate::actions::is_dangerous_link(&path, &meta) {
                problems.push(format!(
                    "bỏ qua liên kết/junction trong thư mục ca thi: {}",
                    path.display()
                ));
                continue;
            }
            if crate::actions::metadata_is_dir(&meta) {
                walk(root, &path, files, problems);
            } else if crate::actions::metadata_is_file(&meta) {
                let relative = path
                    .strip_prefix(root)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                let base = relative.rsplit('/').next().unwrap_or(&relative);
                if relative.ends_with(".qlpm-tmp")
                    || base.starts_with("~$")
                    || base.starts_with(".~lock.")
                {
                    // File khóa của Office/LibreOffice: không thu, không xóa,
                    // nhưng báo để không xóa bài khi ứng dụng còn mở.
                    problems.push(format!(
                        "ứng dụng còn đang mở file (còn file khóa {relative}); hãy lưu và đóng ứng dụng trước khi nộp/thu"
                    ));
                    continue;
                }
                match normalize_relative_path(&relative) {
                    Ok(normalized) => files.push((normalized, path, meta.len())),
                    Err(e) => problems.push(e),
                }
            }
        }
    }
    walk(folder, folder, &mut files, &mut problems);
    files.sort_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));
    (files, problems)
}

pub fn send_transfer(kind: u8) -> Result<String, String> {
    static TRANSFER_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    let _transfer_guard = TRANSFER_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let state = {
        let guard = lock();
        guard
            .as_ref()
            .cloned()
            .ok_or_else(|| "Máy học sinh chưa có ca thực hành.".to_string())?
    };
    if kind == 1 && (state.finished || state.submitted || state.paused) {
        return Ok("Ca thực hành đã nộp/tạm dừng/kết thúc, không tự sao lưu nữa.".into());
    }
    let (scanned, mut problems) = scan_folder(&state.folder_path);
    if scanned.len() > MAX_PRACTICAL_FILES {
        problems.push(format!(
            "thư mục ca thi có {} file, vượt giới hạn {MAX_PRACTICAL_FILES}",
            scanned.len()
        ));
    }
    let mut manifest: Vec<String> = Vec::new();
    let mut total: u64 = 0;
    static TRANSFER_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = TRANSFER_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let transfer_id = format!("{}-{}-{}-{}", state.session_id, kind, nanos, seq);
    for (relative, path, size) in scanned.into_iter().take(MAX_PRACTICAL_FILES) {
        if size > MAX_PRACTICAL_FILE_BYTES {
            problems.push(format!("file {relative} vượt giới hạn 64 MB"));
            continue;
        }
        if total.saturating_add(size) > MAX_PRACTICAL_TOTAL_BYTES {
            problems.push("tổng file thực hành vượt giới hạn 128 MB".to_string());
            break;
        }
        let data = match fs::read(&path) {
            Ok(data) => data,
            Err(e) => {
                problems.push(format!(
                    "chưa đọc được file {relative} (có thể đang bị ứng dụng khóa): {e}"
                ));
                continue;
            }
        };
        if data.len() as u64 != size {
            // File vừa được ứng dụng ghi tiếp; dùng đúng bản đã đọc.
        }
        total += data.len() as u64;
        let sha = hex_encode(&sha256(&data));
        let mut offset = 0usize;
        loop {
            let end = (offset + 1024 * 1024).min(data.len());
            (state.send)(AgentPacket::ExamPracticalFileChunk {
                session_id: state.session_id.clone(),
                transfer_id: transfer_id.clone(),
                relative_path: relative.clone(),
                offset: offset as u64,
                total_size: data.len() as u64,
                sha256_hex: sha.clone(),
                data: data[offset..end].to_vec(),
            })?;
            if end >= data.len() {
                break;
            }
            offset = end;
        }
        manifest.push(format!("{relative}\t{}\t{sha}", data.len()));
    }
    for required in &state.config.required_files {
        let present = manifest.iter().any(|line| {
            let mut fields = line.split('\t');
            let path = fields.next().unwrap_or("");
            let size: u64 = fields.next().and_then(|v| v.parse().ok()).unwrap_or(0);
            path.eq_ignore_ascii_case(&required.relative_path) && size >= required.min_bytes.max(1)
        });
        if !present {
            problems.push(format!(
                "thiếu file bắt buộc đúng tên hoặc file quá nhỏ: {}",
                required.relative_path
            ));
        }
    }
    let complete = problems.is_empty();
    let message = if complete {
        format!("Đã gửi {} file thực hành về máy giáo viên", manifest.len())
    } else {
        problems.join("; ")
    };
    (state.send)(AgentPacket::ExamPracticalManifest {
        session_id: state.session_id.clone(),
        transfer_id,
        kind,
        complete,
        files_text: manifest.join("\n"),
        message: message.clone(),
    })?;
    {
        let mut guard = lock();
        if let Some(current) = guard.as_mut() {
            current.last_autosave = Instant::now();
            current.status_message = message.clone();
            if kind == 2 || kind == 3 {
                current.submitted = true;
            }
            persist(current);
        }
    }
    Ok(message)
}

pub fn delete_verified(payload: &str) -> Result<String, String> {
    let state = {
        let guard = lock();
        guard
            .as_ref()
            .cloned()
            .ok_or_else(|| "Máy học sinh chưa có ca thực hành.".to_string())?
    };
    let mut deleted = 0usize;
    let mut kept: Vec<String> = Vec::new();
    let mut seen_paths = std::collections::HashSet::new();
    if payload.lines().all(|l| l.trim().is_empty()) {
        return Err("Manifest xóa rỗng nên không xác nhận đã xóa bài thực hành.".into());
    }
    for line in payload.lines().filter(|l| !l.trim().is_empty()) {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() != 3 {
            kept.push("manifest xóa sai định dạng".to_string());
            continue;
        }
        let relative = match normalize_relative_path(fields[0]) {
            Ok(path) => path,
            Err(e) => {
                kept.push(e);
                continue;
            }
        };
        if !seen_paths.insert(relative.to_ascii_lowercase()) {
            continue;
        }
        let expected_size: u64 = fields[1].parse().unwrap_or(u64::MAX);
        let expected_sha = fields[2].trim();
        let target = target_path(&state.folder_path, &relative)?;
        let meta = match fs::symlink_metadata(&target) {
            Ok(meta) => meta,
            Err(_) => {
                kept.push(format!("{relative} không còn trên máy học sinh"));
                continue;
            }
        };
        if crate::actions::is_dangerous_link(&target, &meta)
            || !crate::actions::metadata_is_file(&meta)
        {
            kept.push(format!(
                "{relative} không phải file thường trong thư mục ca thi"
            ));
            continue;
        }
        match fs::read(&target) {
            Ok(data)
                if data.len() as u64 == expected_size
                    && hex_encode(&sha256(&data)) == expected_sha =>
            {
                match fs::remove_file(&target) {
                    Ok(()) => deleted += 1,
                    Err(e) => kept.push(format!(
                        "{relative} chưa xóa được (có thể đang mở trong ứng dụng): {e}"
                    )),
                }
            }
            Ok(_) => kept.push(format!(
                "{relative} đã thay đổi sau khi thu nên được giữ lại"
            )),
            Err(e) => kept.push(format!("{relative} chưa đọc kiểm chứng lại được: {e}")),
        }
    }
    let summary = if kept.is_empty() {
        format!("Đã xóa {deleted} file thực hành đã được máy giáo viên lưu và kiểm chứng đủ")
    } else {
        format!(
            "Đã xóa {deleted} file đã kiểm chứng; giữ lại {} mục: {}",
            kept.len(),
            kept.join("; ")
        )
    };
    {
        let mut guard = lock();
        if let Some(current) = guard.as_mut() {
            current.status_message = summary.clone();
            persist(current);
        }
    }
    if kept.is_empty() {
        Ok(summary)
    } else {
        Err(summary)
    }
}

pub fn control_for_session(session_id: &str, action: u8, payload: &str) -> Result<String, String> {
    {
        let guard = lock();
        let state = guard
            .as_ref()
            .ok_or_else(|| "Máy học sinh chưa có ca thực hành.".to_string())?;
        if !session_id.is_empty() && state.session_id != session_id {
            return Err("Lệnh thực hành thuộc ca khác nên bị từ chối.".into());
        }
    }
    match action {
        1 => send_transfer(3),
        2 => {
            let mut guard = lock();
            let state = guard
                .as_mut()
                .ok_or_else(|| "Máy học sinh chưa có ca thực hành.".to_string())?;
            state.active = false;
            state.finished = true;
            state.paused = false;
            state.status_message = "Ca thực hành đã kết thúc".to_string();
            persist(state);
            Ok("Đã kết thúc phần thực hành và mở khóa ứng dụng ngoài danh sách".into())
        }
        3 => {
            let mut guard = lock();
            let state = guard
                .as_mut()
                .ok_or_else(|| "Máy học sinh chưa có ca thực hành.".to_string())?;
            state.paused = true;
            state.status_message = "Phần thực hành đang tạm dừng".to_string();
            persist(state);
            Ok("Đã tạm dừng tự sao lưu và chặn ứng dụng của phần thực hành".into())
        }
        4 => {
            let mut guard = lock();
            let state = guard
                .as_mut()
                .ok_or_else(|| "Máy học sinh chưa có ca thực hành.".to_string())?;
            state.paused = false;
            state.active = true;
            state.finished = false;
            state.last_autosave = Instant::now();
            persist(state);
            Ok("Đã tiếp tục phần thực hành".into())
        }
        5 => {
            let mut guard = lock();
            let state = guard
                .as_mut()
                .ok_or_else(|| "Máy học sinh chưa có ca thực hành.".to_string())?;
            state.paused = false;
            state.active = true;
            state.finished = false;
            state.submitted = false;
            state.restore_overwrite = true;
            state.status_message = "Giáo viên đã mở lại phần thực hành".to_string();
            persist(state);
            Ok("Đã mở lại phần thực hành để sửa và nộp lại".into())
        }
        6 => delete_verified(payload),
        7 => send_transfer(1),
        _ => Err(format!("Lệnh thực hành không hợp lệ: {action}")),
    }
}

pub fn app_label(app: &str) -> &'static str {
    match app {
        "word" => "Microsoft Word",
        "excel" => "Microsoft Excel",
        "powerpoint" => "Microsoft PowerPoint",
        "scratch" => "Scratch",
        "libreoffice_writer" => "LibreOffice Writer",
        "libreoffice_calc" => "LibreOffice Calc",
        "libreoffice_impress" => "LibreOffice Impress",
        _ => "Ứng dụng thực hành",
    }
}

fn app_launch(app: &str) -> Option<(&'static str, Vec<String>)> {
    match app {
        "word" => Some(("word", Vec::new())),
        "excel" => Some(("excel", Vec::new())),
        "powerpoint" => Some(("powerpoint", Vec::new())),
        "scratch" => Some(("scratch", Vec::new())),
        "libreoffice_writer" => Some(("libreoffice", vec!["--writer".to_string()])),
        "libreoffice_calc" => Some(("libreoffice", vec!["--calc".to_string()])),
        "libreoffice_impress" => Some(("libreoffice", vec!["--impress".to_string()])),
        _ => None,
    }
}

pub fn open_app(app: &str) -> Result<String, String> {
    let state = {
        let guard = lock();
        guard
            .as_ref()
            .cloned()
            .ok_or_else(|| "Máy học sinh chưa có ca thực hành.".to_string())?
    };
    if !state
        .config
        .allowed_apps
        .iter()
        .any(|allowed| allowed == app)
    {
        return Err(format!(
            "{} không nằm trong danh sách ứng dụng giáo viên cho phép ở ca này.",
            app_label(app)
        ));
    }
    let (alias, args) =
        app_launch(app).ok_or_else(|| format!("Ứng dụng thực hành không hỗ trợ: {app}"))?;
    let spec = crate::actions::validate_launch_request(alias, &args, true)?;
    let path = crate::actions::resolve_launch_path(&spec).map_err(|e| {
        format!(
            "Chưa mở được {} trên máy này: {e}. Thầy kiểm tra ứng dụng đã cài chưa.",
            app_label(app)
        )
    })?;
    if state.execute_os {
        crate::win_os::launch_app_direct(&path, &spec.args, true)?;
    }
    Ok(format!("Đã mở {}", app_label(app)))
}

pub fn open_folder() -> Result<String, String> {
    let state = {
        let guard = lock();
        guard
            .as_ref()
            .cloned()
            .ok_or_else(|| "Máy học sinh chưa có ca thực hành.".to_string())?
    };
    if state.execute_os {
        crate::win_os::open_folder(&state.folder_path)
    } else {
        Ok(format!("Thư mục ca thi: {}", state.folder_path.display()))
    }
}

fn allowed_exe_names(config: &PracticalConfig) -> Vec<&'static str> {
    let mut names = Vec::new();
    for app in &config.allowed_apps {
        match app.as_str() {
            "word" => names.push("winword.exe"),
            "excel" => names.push("excel.exe"),
            "powerpoint" => names.push("powerpnt.exe"),
            "scratch" => {
                names.push("scratch 3.exe");
                names.push("scratch.exe");
            }
            "libreoffice_writer" | "libreoffice_calc" | "libreoffice_impress" => {
                names.push("soffice.exe");
                names.push("soffice.bin");
            }
            _ => {}
        }
    }
    names
}

fn process_allowed(
    config: &PracticalConfig,
    exe_name: &str,
    exe_path: &str,
    own_exe_name: &str,
) -> bool {
    let low = exe_name.trim().to_ascii_lowercase();
    if low == own_exe_name.to_ascii_lowercase()
        || crate::actions::is_protected_process_at(exe_name, exe_path)
        || crate::actions::is_real_explorer_process(exe_name, exe_path)
    {
        return true;
    }
    if !allowed_exe_names(config).contains(&low.as_str()) {
        return false;
    }
    // Tên đúng chưa đủ: bản Word/Scratch/LibreOffice đổi tên thả ở
    // Desktop/Downloads/Temp không được coi là ứng dụng được phép.
    crate::safeguard::is_learning_app_at(exe_name, exe_path)
}

fn enforce_allowed_apps(state: &State) {
    let own_exe_name = std::env::current_exe()
        .ok()
        .and_then(|p| {
            p.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_default();
    for process in crate::win_os::enumerate_live_processes() {
        if process.pid <= 4
            || process.pid == std::process::id()
            || process.window_title.trim().is_empty()
            || process_allowed(
                &state.config,
                &process.exe_name,
                &process.exe_path,
                &own_exe_name,
            )
        {
            continue;
        }
        let should_report = {
            let mut guard = lock();
            match guard.as_mut() {
                Some(current) => {
                    let report = current
                        .reported_pids
                        .get(&process.pid)
                        .map(|at| at.elapsed() >= Duration::from_secs(30))
                        .unwrap_or(true);
                    if report {
                        current.reported_pids.insert(process.pid, Instant::now());
                    }
                    report
                }
                None => false,
            }
        };
        match crate::win_os::kill_pid(process.pid) {
            Ok(_) => {
                if should_report {
                    (state.violation)(
                        qlpm_common::wire::EXAM_VIOLATION_DISALLOWED_APP,
                        format!(
                            "Đã đóng ứng dụng ngoài danh sách thực hành: {} ({})",
                            process.exe_name, process.window_title
                        ),
                    );
                }
            }
            Err(e) => {
                if should_report {
                    (state.violation)(
                        qlpm_common::wire::EXAM_VIOLATION_DISALLOWED_APP,
                        format!(
                            "Ứng dụng ngoài danh sách thực hành chưa đóng được: {} ({}): {e}",
                            process.exe_name, process.window_title
                        ),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "qlpm-practical-agent-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn delete_only_verified_unchanged_files() {
        let root = test_dir("delete");
        let desktop = root.join("Desktop");
        let folder = ensure_exam_folder(&desktop, "ThiThucHanh_7A9_test").unwrap();
        fs::write(folder.join("BaiLam.docx"), b"ban da thu").unwrap();
        fs::write(folder.join("SuaSau.docx"), b"ban moi").unwrap();
        let send: PacketFn = Arc::new(|_| Ok(()));
        let violation: ViolationFn = Arc::new(|_, _| {});
        let mut config = PracticalConfig {
            enabled: true,
            theory_points_milli: 5000,
            practical_points_milli: 5000,
            allowed_apps: vec!["word".to_string()],
            required_files: vec![qlpm_common::practical::RequiredFile {
                relative_path: "BaiLam.docx".to_string(),
                min_bytes: 1,
            }],
            criteria: vec![qlpm_common::practical::PracticalCriterion {
                id: "c1".to_string(),
                label: "Hoàn thành".to_string(),
                max_milli: 5000,
            }],
            ..PracticalConfig::default()
        };
        config.autosave_secs = 60;
        let state = State {
            session_id: "s1".to_string(),
            config,
            config_text: String::new(),
            folder_name: "ThiThucHanh_7A9_test".to_string(),
            folder_path: folder.clone(),
            state_path: root.join("state.txt"),
            active: true,
            paused: false,
            finished: false,
            submitted: true,
            execute_os: false,
            send,
            violation,
            assemblies: HashMap::new(),
            restore_overwrite: false,
            last_autosave: Instant::now(),
            last_enforce: Instant::now(),
            reported_pids: HashMap::new(),
            status_message: String::new(),
        };
        {
            let mut guard = lock();
            *guard = Some(state);
        }
        let payload = format!(
            "BaiLam.docx\t10\t{}\nSuaSau.docx\t7\t{}",
            hex_encode(&sha256(b"ban da thu")),
            hex_encode(&sha256(b"ban cu"))
        );
        let result = delete_verified(&payload);
        assert!(result.is_err());
        assert!(!folder.join("BaiLam.docx").exists());
        assert!(folder.join("SuaSau.docx").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn allowed_process_rejects_renamed_word_on_desktop() {
        let config = PracticalConfig {
            enabled: true,
            allowed_apps: vec!["word".to_string()],
            ..PracticalConfig::default()
        };
        assert!(process_allowed(
            &config,
            "WINWORD.EXE",
            r"C:\Program Files\Microsoft Office\root\Office16\WINWORD.EXE",
            "MayTram.exe"
        ));
        assert!(!process_allowed(
            &config,
            "WINWORD.EXE",
            r"C:\Users\hocsinh\Desktop\WINWORD.EXE",
            "MayTram.exe"
        ));
        assert!(!process_allowed(
            &config,
            "chrome.exe",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            "MayTram.exe"
        ));
    }
}
