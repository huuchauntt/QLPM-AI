//! Cập nhật máy học sinh từ máy giáo viên: phát MayTram.exe cạnh máy
//! giáo viên theo đợt 5 máy, chặn khi đang chiếu/thu bài, máy ngoại
//! tuyến vào hàng chờ bền vững và tự cập nhật khi kết nối lại.
//!
//! Gói được ký Ed25519 bằng khóa riêng chỉ nằm ở máy giáo viên
//! (`data_dir/update_signing_key.conf`); máy học sinh kiểm tra bằng khóa
//! công khai đã ghim lúc cài đặt. Không ký bằng khóa phòng nữa: học
//! sinh đọc được khóa phòng nên tự ký được gói giả cho bộ cập nhật
//! SYSTEM (xem `qlpm_common::update`).

use super::*;
use qlpm_common::update::*;
use qlpm_common::wire::{AGENT_CAP_SELF_UPDATE, AGENT_CAP_SELF_UPDATE_ED25519};
use std::collections::BTreeMap;
use std::path::Path;

/// File khóa riêng ký cập nhật trong `server_data` máy giáo viên. Chỉ
/// chứa seed Ed25519 của riêng máy này; sao lưu thư mục `server_data`
/// là sao lưu cả khóa. Mất file = sinh khóa mới = mọi máy học sinh
/// phải cài thủ công ghim lại khóa công khai mới.
pub(super) const UPDATE_SIGNING_KEY_FILE_NAME: &str = "update_signing_key.conf";

/// Đọc khóa ký cập nhật đã lưu, hoặc sinh mới một lần rồi lưu. File tồn
/// tại nhưng hỏng thì báo lỗi dừng khởi động kèm cách khắc phục, không
/// tự sinh khóa mới lặng lẽ. Giá trị khóa riêng không bao giờ vào nhật
/// ký/thông báo lỗi; chỉ dấu vân tay khóa công khai được in ra.
pub(super) fn load_or_create_update_signing_key(
    data_dir: &Path,
) -> Result<UpdateSigningKey, String> {
    let path = data_dir.join(UPDATE_SIGNING_KEY_FILE_NAME);
    match fs::read_to_string(&path) {
        Ok(text) => {
            let seed = text.lines().find_map(|line| {
                let (key, value) = line.split_once('=')?;
                (key.trim() == "update_signing_seed").then(|| value.trim().to_string())
            });
            match seed {
                Some(seed) => UpdateSigningKey::from_seed_hex(&seed).map_err(|_| {
                    format!(
                        "File khóa ký cập nhật {} bị hỏng nên máy giáo viên chưa khởi động được. Thầy khôi phục thư mục server_data từ bản sao lưu; nếu không còn bản sao lưu, xóa đúng file đó rồi mở lại chương trình để sinh khóa mới, sau đó cài thủ công một lần trên từng máy học sinh để ghim lại khóa công khai mới.",
                        path.display()
                    )
                }),
                None => Err(format!(
                    "File khóa ký cập nhật {} thiếu dòng update_signing_seed nên máy giáo viên chưa khởi động được. Thầy khôi phục thư mục server_data từ bản sao lưu; nếu không còn bản sao lưu, xóa đúng file đó rồi mở lại chương trình để sinh khóa mới, sau đó cài thủ công một lần trên từng máy học sinh để ghim lại khóa công khai mới.",
                    path.display()
                )),
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let key = UpdateSigningKey::generate();
            fs::create_dir_all(data_dir).map_err(|e| {
                format!("Không tạo được thư mục dữ liệu máy giáo viên để lưu khóa ký cập nhật: {e}")
            })?;
            let tmp = data_dir.join(format!("{UPDATE_SIGNING_KEY_FILE_NAME}.tmp"));
            let body = format!(
                "# QLPM-AI: khoa rieng ky cap nhat may hoc sinh (Ed25519). CHI o may giao vien.\n# Khong gui file nay cho may hoc sinh, khong dan vao chat/anh chup. Sao luu ca thu muc server_data.\n# Mat file nay: may giao vien sinh khoa moi va tung may hoc sinh phai cai thu cong ghim lai khoa cong khai.\nupdate_signing_seed={}\nupdate_public_key={}\n",
                key.seed_hex(),
                key.public_key_hex()
            );
            fs::write(&tmp, body)
                .map_err(|e| format!("Không ghi được khóa ký cập nhật của máy giáo viên: {e}"))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
            }
            fs::rename(&tmp, &path)
                .map_err(|e| format!("Không lưu được khóa ký cập nhật của máy giáo viên: {e}"))?;
            eprintln!(
                "[QLPM-AI] Đã sinh khóa ký cập nhật máy học sinh cho máy giáo viên này (dấu vân tay khóa công khai {}). Thầy sao lưu thư mục server_data; mất khóa riêng thì từng máy học sinh phải cài thủ công ghim lại khóa.",
                key.public_key_fingerprint()
            );
            Ok(key)
        }
        Err(e) => Err(format!(
            "Không đọc được file khóa ký cập nhật {}: {e}. Thầy kiểm tra quyền đọc thư mục server_data rồi mở lại chương trình.",
            path.display()
        )),
    }
}

#[derive(Debug, Clone)]
pub(super) struct UpdateTarget {
    pub(super) state: String,
    pub(super) percent: u8,
    pub(super) message: String,
}

#[derive(Debug, Clone)]
pub(super) struct UpdateJob {
    pub(super) request_id: u64,
    pub(super) version: String,
    pub(super) mode: u8,
    pub(super) apply_after_unix: u64,
    pub(super) paused: bool,
    pub(super) cancelled: bool,
    pub(super) running: bool,
    pub(super) targets: BTreeMap<String, UpdateTarget>,
}

#[derive(Debug, Clone)]
pub struct UpdateStatusSnapshot {
    pub active: bool,
    pub paused: bool,
    pub version: String,
    pub teacher_version: String,
    pub package_ready: bool,
    pub package_message: String,
    pub package_source: String,
    pub package_path: String,
    pub package_version: String,
    pub package_size: u64,
    pub package_sha256: String,
    pub data_dir: String,
    pub machines: Vec<(String, String, u8, String)>,
    /// Ca kiểm tra đang chặn cập nhật ở phòng hiện tại (lớp, trạng
    /// thái, số chưa thu, `session_id` để giao diện mở đúng ca).
    pub exam_blocker: Option<ExamBlockerInfo>,
}

#[derive(Debug, Clone)]
pub(super) struct UpdatePackage {
    pub(super) data: Vec<u8>,
    pub(super) version: String,
    pub(super) source_path: PathBuf,
    pub(super) source_label: String,
    pub(super) sha256: String,
}

fn state_label(state: u8) -> &'static str {
    match state {
        UPDATE_STATE_QUEUED => "queued",
        UPDATE_STATE_DOWNLOADING => "downloading",
        UPDATE_STATE_STAGED => "staged",
        UPDATE_STATE_APPLYING => "applying",
        UPDATE_STATE_DONE => "done",
        UPDATE_STATE_FAILED => "failed",
        UPDATE_STATE_PAUSED => "paused",
        UPDATE_STATE_CANCELLED => "cancelled",
        UPDATE_STATE_ROLLED_BACK => "rolled_back",
        _ => "unknown",
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(super) fn package_path() -> PathBuf {
    if let Ok(p) = std::env::var("QLPM_STUDENT_EXE") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("MayTram.exe");
        }
    }
    PathBuf::from("MayTram.exe")
}

const UPDATE_PACKAGE_CONF: &str = "update_package.conf";
const MAX_UPDATE_ZIP_BYTES: u64 = 72 * 1024 * 1024;

fn selected_package_path(data_dir: &Path) -> Option<PathBuf> {
    selected_package_metadata(data_dir).map(|(path, _, _)| path)
}

fn selected_package_metadata(data_dir: &Path) -> Option<(PathBuf, Option<String>, Option<u64>)> {
    let text = fs::read_to_string(data_dir.join(UPDATE_PACKAGE_CONF)).ok()?;
    let mut path = None;
    let mut sha256 = None;
    let mut size = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "source_path" if !value.trim().is_empty() => path = Some(PathBuf::from(value.trim())),
            "sha256" if !value.trim().is_empty() => sha256 = Some(value.trim().to_string()),
            "size" => size = value.trim().parse::<u64>().ok(),
            _ => {}
        }
    }
    path.map(|path| (path, sha256, size))
}

fn validate_update_package(
    data: Vec<u8>,
    source_path: &Path,
    source_label: String,
    require_detected_version: bool,
) -> Result<UpdatePackage, String> {
    if data.is_empty() || data.len() as u64 > MAX_UPDATE_BYTES {
        return Err(format!(
            "File MayTram.exe trong gói cập nhật rỗng hoặc vượt dung lượng tối đa {} MB.",
            MAX_UPDATE_BYTES / 1024 / 1024
        ));
    }
    validate_pe_executable(&data).map_err(|e| {
        format!("File cập nhật đã chọn không hợp lệ: {e}. Thầy chọn đúng MayTram.exe hoặc gói ZIP QLPM-AI cùng phiên bản máy giáo viên.")
    })?;
    let source_name = source_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let detected = detect_package_version(&data, &source_name);
    let teacher_version = env!("CARGO_PKG_VERSION");
    let version = match detected {
        Some(version) if version == teacher_version => version,
        Some(version) => {
            return Err(format!(
                "Gói cập nhật đã chọn là phiên bản {version}, không khớp máy giáo viên {teacher_version}. Thầy chọn MayTram.exe hoặc gói ZIP của đúng bản {teacher_version} để tránh lệch giao thức/cấu hình."
            ));
        }
        None if require_detected_version => {
            return Err(format!(
                "Không nhận diện được phiên bản của file cập nhật đã chọn ({}). Thầy chọn gói ZIP có tên chứa v{teacher_version} hoặc MayTram.exe của bản {teacher_version} trở đi.",
                source_path.display()
            ));
        }
        None => teacher_version.to_string(),
    };
    let sha256 = sha256_hex(&data);
    Ok(UpdatePackage {
        data,
        version,
        source_path: source_path.to_path_buf(),
        source_label,
        sha256,
    })
}

fn load_package_from_path(
    path: &Path,
    require_detected_version: bool,
) -> Result<UpdatePackage, String> {
    let metadata = fs::metadata(path).map_err(|_| {
        format!(
            "Không thấy file cập nhật đã chọn ({}). Thầy bấm Chọn file cập nhật để chọn lại MayTram.exe hoặc gói ZIP, hoặc dùng file cạnh máy giáo viên.",
            path.display()
        )
    })?;
    if !metadata.is_file() {
        return Err(format!(
            "Đường dẫn cập nhật đã chọn không phải file: {}",
            path.display()
        ));
    }
    // Panel hỏi trạng thái mỗi 2 giây: nhớ gói đã kiểm tra theo
    // đường dẫn + dung lượng + thời điểm sửa để không giải nén/băm lại
    // ZIP liên tục. File bị thay tại cùng đường dẫn làm đổi khóa nhớ.
    {
        use std::sync::{Mutex, OnceLock};
        static CACHE: OnceLock<
            Mutex<Option<(PathBuf, u64, std::time::SystemTime, bool, UpdatePackage)>>,
        > = OnceLock::new();
        let modified = metadata.modified().unwrap_or(std::time::UNIX_EPOCH);
        let cache = CACHE.get_or_init(|| Mutex::new(None));
        if let Ok(guard) = cache.lock() {
            if let Some((cached_path, cached_len, cached_modified, cached_require, package)) =
                guard.as_ref()
            {
                if cached_path == path
                    && *cached_len == metadata.len()
                    && *cached_modified == modified
                    && *cached_require == require_detected_version
                {
                    return Ok(package.clone());
                }
            }
        }
        let package = load_package_from_path_uncached(path, &metadata, require_detected_version)?;
        if let Ok(mut guard) = cache.lock() {
            *guard = Some((
                path.to_path_buf(),
                metadata.len(),
                modified,
                require_detected_version,
                package.clone(),
            ));
        }
        return Ok(package);
    }
}

fn load_package_from_path_uncached(
    path: &Path,
    metadata: &fs::Metadata,
    require_detected_version: bool,
) -> Result<UpdatePackage, String> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "zip" {
        if metadata.len() > MAX_UPDATE_ZIP_BYTES {
            return Err("Gói ZIP cập nhật vượt dung lượng tối đa 72 MB.".into());
        }
        let zip = fs::read(path)
            .map_err(|e| format!("Không đọc được gói ZIP cập nhật {}: {e}", path.display()))?;
        let (entry, data) =
            qlpm_common::practical::extract_zip_entry_by_basename(&zip, "MayTram.exe")
                .map_err(|e| format!("Gói ZIP cập nhật không dùng được: {e}"))?;
        return validate_update_package(
            data,
            path,
            format!("Gói ZIP {} ({entry})", path.display()),
            require_detected_version,
        );
    }
    let is_maytram = path
        .file_name()
        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("MayTram.exe"));
    if !is_maytram {
        return Err(
            "Thầy chọn đúng file MayTram.exe hoặc gói ZIP QLPM-AI chứa MayTram.exe.".into(),
        );
    }
    if metadata.len() > MAX_UPDATE_BYTES {
        return Err("File MayTram.exe đã chọn vượt dung lượng tối đa cho phép.".into());
    }
    let data = fs::read(path)
        .map_err(|e| format!("Không đọc được file cập nhật {}: {e}", path.display()))?;
    validate_update_package(
        data,
        path,
        format!("File đã chọn {}", path.display()),
        require_detected_version,
    )
}

pub(super) fn load_package(shared: &ServerShared) -> Result<UpdatePackage, String> {
    let package = match selected_package_metadata(&shared.data_dir) {
        Some((path, expected_sha, expected_size)) => {
            let package = load_package_from_path(&path, true)?;
            if expected_sha
                .as_deref()
                .is_some_and(|sha| sha != package.sha256)
                || expected_size.is_some_and(|size| size != package.data.len() as u64)
            {
                return Err(format!(
                    "File cập nhật đã chọn ({}) đã bị thay đổi sau khi thầy chọn. Thầy bấm Chọn file cập nhật để kiểm tra và chọn lại, tránh phát nhầm gói khác.",
                    path.display()
                ));
            }
            package
        }
        None => {
            let path = package_path();
            load_package_from_path(&path, false).map_err(|e| {
                format!("{e} Thầy giải nén trọn gói mới cạnh máy giáo viên hoặc bấm Chọn file cập nhật để chọn MayTram.exe/gói ZIP ở thư mục khác.")
            })?
        }
    };
    let signature = shared.update_signing_key.sign_manifest(
        &package.version,
        package.data.len() as u64,
        &package.sha256,
    );
    verify_package(
        Some(&shared.update_signing_key.public_key_hex()),
        &package.version,
        &package.data,
        &package.sha256,
        &signature,
    )?;
    Ok(package)
}

fn queue_file(shared: &ServerShared) -> PathBuf {
    shared.data_dir.join("update_queue.tsv")
}

fn persist_queue(shared: &ServerShared) {
    let job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
    let mut lines = Vec::new();
    if let Some(job) = job.as_ref() {
        for (id, t) in &job.targets {
            if t.state == "queued" {
                lines.push(format!(
                    "{}\t{}\t{}\t{}",
                    id, job.version, job.mode, job.apply_after_unix
                ));
            }
        }
    }
    drop(job);
    let _ = fs::create_dir_all(&shared.data_dir);
    let _ = fs::write(queue_file(shared), lines.join("\n"));
}

pub(super) fn load_persisted_queue(shared: &Arc<ServerShared>) {
    let Ok(text) = fs::read_to_string(queue_file(shared)) else {
        return;
    };
    let mut targets = BTreeMap::new();
    let mut version = String::new();
    let mut mode = UPDATE_MODE_NOW;
    let mut apply_after = 0u64;
    for line in text.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() >= 4 && validate_machine_id(parts[0]) {
            version = parts[1].to_string();
            mode = parts[2].parse().unwrap_or(UPDATE_MODE_NOW);
            apply_after = parts[3].parse().unwrap_or(0);
            targets.insert(
                parts[0].to_string(),
                UpdateTarget {
                    state: "queued".into(),
                    percent: 0,
                    message: "Chờ máy kết nối lại".into(),
                },
            );
        }
    }
    if !targets.is_empty() && version == env!("CARGO_PKG_VERSION") {
        *shared.update_job.lock().unwrap_or_else(|e| e.into_inner()) = Some(UpdateJob {
            request_id: 0,
            version,
            mode,
            apply_after_unix: apply_after,
            paused: false,
            cancelled: false,
            running: false,
            targets,
        });
    }
}

pub(super) fn note_update_status(
    shared: &ServerShared,
    machine_id: &str,
    state: u8,
    percent: u8,
    message: &str,
) {
    {
        let mut stations = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(st) = stations.get_mut(machine_id) {
            st.update_state = state_label(state).to_string();
            st.update_percent = percent;
            st.update_message = clean_display_text(message, 300);
        }
    }
    {
        let mut job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = job.as_mut() {
            if let Some(t) = job.targets.get_mut(machine_id) {
                t.state = state_label(state).to_string();
                t.percent = percent;
                t.message = message.to_string();
            }
        }
    }
    persist_queue(shared);
}

/// Máy nối lại: nếu đã đúng phiên bản đích thì chốt xong; nếu đang
/// trong hàng chờ ngoại tuyến thì khởi động phát gói.
pub(super) fn note_station_version(shared: &Arc<ServerShared>, machine_id: &str, version: &str) {
    let mut should_run = false;
    {
        let mut job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = job.as_mut() {
            if let Some(t) = job.targets.get_mut(machine_id) {
                if version == job.version
                    && matches!(
                        t.state.as_str(),
                        "staged" | "applying" | "downloading" | "queued"
                    )
                {
                    t.state = "done".into();
                    t.percent = 100;
                    t.message = format!("Đã cập nhật lên {version} và kết nối lại");
                } else if t.state == "queued" && version_newer(&job.version, version) {
                    should_run = !job.running && !job.paused && !job.cancelled;
                }
            }
        }
    }
    persist_queue(shared);
    if should_run {
        spawn_update_worker(Arc::clone(shared));
    }
}

/// Ca đang chặn cập nhật ở phòng hiện tại. Ca chờ chưa mở phòng chờ
/// không chặn: đó là lúc nâng cấp máy cũ trước giờ thi. Phòng chờ
/// đang mở/ca đang chạy/tạm dừng/hết giờ/đang thu mới chặn, kể cả ca
/// đã lưu riêng chưa thu xong ở cùng phòng.
fn exam_blocker(shared: &ServerShared) -> Option<ExamBlockerInfo> {
    super::dispatch::exam_update_blocker(shared)
}

fn exam_blocked_error(blocker: ExamBlockerInfo) -> DispatchError {
    let uncollected = if blocker.uncollected_count == 0 {
        "đã thu đủ bài nhưng ca chưa kết thúc".to_string()
    } else {
        format!("còn {} học sinh chưa thu đủ bài", blocker.uncollected_count)
    };
    DispatchError {
        message: format!(
            "Chưa cập nhật máy học sinh được: ca kiểm tra lớp {} ở phòng {} {}, {}. Cập nhật sẽ khởi động lại máy giữa bài; thầy mở đúng ca này để thu/kết thúc ca rồi cập nhật (đợt đang chờ sẽ tự chạy lại sau ca).",
            blocker.class_name, blocker.room_name, blocker.state_label, uncollected
        ),
        skipped_exam_machine_ids: Vec::new(),
        exam_blocker: Some(blocker),
    }
}

fn exam_queued_message(blocker: &ExamBlockerInfo) -> String {
    format!(
        "Ca kiểm tra lớp {} {} (còn {} học sinh chưa thu đủ), sẽ tự cập nhật khi ca kết thúc",
        blocker.class_name, blocker.state_label, blocker.uncollected_count
    )
}

/// Đợt cập nhật có nên tự chạy lại không: chỉ khi không còn ca kiểm
/// tra chưa kết thúc, đợt chưa bị thầy tạm dừng/hủy, worker chưa chạy
/// và còn máy đang chờ phát gói. Máy lỗi/xong không tự chạy lại ở đây
/// (thầy bấm thử lại), máy ngoại tuyến trong hàng chờ vẫn tính là chờ
/// (worker bỏ qua máy chưa kết nối, máy vào lại tự kích hoạt tiếp).
fn should_resume_update(job: Option<&UpdateJob>, exam_is_active: bool) -> bool {
    !exam_is_active
        && job
            .map(|job| {
                !job.running
                    && !job.paused
                    && !job.cancelled
                    && job.targets.values().any(|t| t.state == "queued")
            })
            .unwrap_or(false)
}

/// Ca kiểm tra vừa kết thúc: đợt cập nhật bị dừng vì ca (hàng chờ tạo
/// trước ca, worker dừng ở đầu đợt phát hoặc giữa lúc phát gói) tự
/// chạy lại, thầy không phải bấm tiếp tục/thử lại. Gọi ở mọi đường ca
/// chuyển sang kết thúc; ca chưa kết thúc thì không làm gì (worker
/// cũng tự kiểm tra lại trước khi phát từng đợt).
pub(super) fn resume_update_after_exam(shared: &Arc<ServerShared>) {
    let should_run = {
        let mut job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
        if should_resume_update(job.as_ref(), exam_blocker(shared).is_some()) {
            if let Some(job) = job.as_mut() {
                for target in job.targets.values_mut() {
                    if target.state == "queued" {
                        target.message = "Ca kiểm tra đã kết thúc, tự tiếp tục cập nhật".into();
                    }
                }
            }
            true
        } else {
            false
        }
    };
    if should_run {
        persist_queue(shared);
        spawn_update_worker(Arc::clone(shared));
    }
}

fn blockers(shared: &ServerShared, targets: &[String]) -> Result<(), DispatchError> {
    if let Some(blocker) = exam_blocker(shared) {
        return Err(exam_blocked_error(blocker));
    }
    if broadcast_status_snapshot(shared).active {
        return Err(DispatchError::message_only(
            "Đang trình chiếu, chưa cập nhật được. Thầy dừng chiếu rồi thử lại.",
        ));
    }
    let stations = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
    for id in targets {
        if let Some(st) = stations.get(id) {
            if !st.collect_sessions.is_empty() {
                return Err(DispatchError::message_only(format!(
                    "Máy {id} đang thu bài/kiểm tra, chưa cập nhật được."
                )));
            }
            if st.checkin_pending {
                return Err(DispatchError::message_only(format!(
                    "Máy {id} đang điểm danh, chưa cập nhật được."
                )));
            }
        }
    }
    Ok(())
}

impl TeacherServerHandle {
    pub fn update_status(&self) -> UpdateStatusSnapshot {
        let package = load_package(&self.shared);
        let (ready, msg, source, path, package_version, size, sha) = match &package {
            Ok(package) => (
                true,
                format!(
                    "Gói MayTram.exe {} sẵn sàng ({} KB), ký Ed25519 khóa máy giáo viên này (dấu vân tay khóa công khai {}). Nguồn: {}. Dữ liệu phòng/cấu hình giáo viên: {}. Cập nhật chỉ thay chương trình học sinh, giữ nguyên phòng, số máy, khóa thiết bị, cấu hình và mật khẩu gỡ cài đặt. Máy chưa ghim khóa này cần cài thủ công một lần cuối.",
                    package.version,
                    package.data.len() / 1024,
                    self.shared.update_signing_key.public_key_fingerprint(),
                    package.source_label,
                    self.shared.data_dir.display()
                ),
                package.source_label.clone(),
                package.source_path.display().to_string(),
                package.version.clone(),
                package.data.len() as u64,
                package.sha256.clone(),
            ),
            Err(e) => (
                false,
                e.clone(),
                String::new(),
                selected_package_path(&self.shared.data_dir)
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| package_path().display().to_string()),
                String::new(),
                0,
                String::new(),
            ),
        };
        let job = self
            .shared
            .update_job
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let (active, paused, version, machines) = match job.as_ref() {
            Some(job) => (
                job.running
                    || job.targets.values().any(|t| {
                        matches!(
                            t.state.as_str(),
                            "queued" | "downloading" | "staged" | "applying"
                        )
                    }),
                job.paused,
                job.version.clone(),
                job.targets
                    .iter()
                    .map(|(id, t)| (id.clone(), t.state.clone(), t.percent, t.message.clone()))
                    .collect(),
            ),
            None => (false, false, String::new(), Vec::new()),
        };
        UpdateStatusSnapshot {
            active,
            paused,
            version,
            teacher_version: env!("CARGO_PKG_VERSION").to_string(),
            package_ready: ready,
            package_message: msg,
            package_source: source,
            package_path: path,
            package_version,
            package_size: size,
            package_sha256: sha,
            data_dir: self.shared.data_dir.display().to_string(),
            machines,
            exam_blocker: exam_blocker(&self.shared),
        }
    }

    /// Chọn file cập nhật ở thư mục bất kỳ, kiểm tra trọn gói rồi mới
    /// nhớ đường dẫn trong `server_data/update_package.conf`. Chọn sai
    /// bản/file hỏng không ghi đè lựa chọn cũ và không chạm dữ liệu
    /// phòng, cấu hình giáo viên hay máy học sinh.
    pub fn select_update_package(&self, path: &Path) -> Result<UpdateStatusSnapshot, String> {
        if update_job_unfinished(&self.shared) {
            return Err(
                "Đang có đợt cập nhật chưa xong, thầy chờ đợt này xong hoặc hủy đợt rồi chọn file khác."
                    .into(),
            );
        }
        let package = load_package_from_path(path, true)?;
        let signature = self.shared.update_signing_key.sign_manifest(
            &package.version,
            package.data.len() as u64,
            &package.sha256,
        );
        verify_package(
            Some(&self.shared.update_signing_key.public_key_hex()),
            &package.version,
            &package.data,
            &package.sha256,
            &signature,
        )?;
        fs::create_dir_all(&self.shared.data_dir)
            .map_err(|e| format!("Không tạo được thư mục dữ liệu giáo viên: {e}"))?;
        let conf = self.shared.data_dir.join(UPDATE_PACKAGE_CONF);
        let tmp = self
            .shared
            .data_dir
            .join(format!("{UPDATE_PACKAGE_CONF}.tmp"));
        let body = format!(
            "# QLPM-AI: file cap nhat may hoc sinh da chon. Chi thay MayTram.exe, giu nguyen cau hinh.\nsource_path={}\nversion={}\nsha256={}\nsize={}\n",
            package.source_path.display(),
            package.version,
            package.sha256,
            package.data.len()
        );
        fs::write(&tmp, body).map_err(|e| format!("Không nhớ được file cập nhật đã chọn: {e}"))?;
        fs::rename(&tmp, &conf)
            .map_err(|e| format!("Không lưu được lựa chọn file cập nhật: {e}"))?;
        Ok(self.update_status())
    }

    pub fn pick_update_package(&self) -> Result<Option<UpdateStatusSnapshot>, String> {
        let initial = selected_package_path(&self.shared.data_dir)
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .filter(|d| d.is_dir())
            .or_else(|| package_path().parent().map(|d| d.to_path_buf()));
        match crate::folder_picker::pick_update_package(initial.as_deref())? {
            Some(path) => Ok(Some(self.select_update_package(&path)?)),
            None => Ok(None),
        }
    }

    pub fn use_adjacent_update_package(&self) -> Result<UpdateStatusSnapshot, String> {
        if update_job_unfinished(&self.shared) {
            return Err(
                "Đang có đợt cập nhật chưa xong, thầy chờ đợt này xong hoặc hủy đợt rồi đổi nguồn gói."
                    .into(),
            );
        }
        // Kiểm tra file cạnh máy giáo viên trước khi bỏ lựa chọn cũ.
        let _ = load_package_from_path(&package_path(), false)?;
        let conf = self.shared.data_dir.join(UPDATE_PACKAGE_CONF);
        match fs::remove_file(&conf) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Không bỏ được lựa chọn file cập nhật cũ: {e}")),
        }
        Ok(self.update_status())
    }

    pub fn start_update(
        &self,
        request_id: u64,
        targets: Option<&[String]>,
        mode: u8,
        delay_minutes: u64,
    ) -> Result<usize, String> {
        self.start_update_report(request_id, targets, mode, delay_minutes)
            .map_err(|err| err.message)
    }

    /// Như `start_update`, lỗi do ca kiểm tra kèm `exam_blocker` để
    /// giao diện hiện lớp/trạng thái/số chưa thu và nút mở đúng ca.
    /// Ca chặn được báo trước lỗi gói cập nhật: giữa ca, việc cần làm
    /// là thu/kết thúc ca, không phải chọn lại file cập nhật.
    pub fn start_update_report(
        &self,
        request_id: u64,
        targets: Option<&[String]>,
        mode: u8,
        delay_minutes: u64,
    ) -> Result<usize, DispatchError> {
        if let Some(blocker) = exam_blocker(&self.shared) {
            return Err(exam_blocked_error(blocker));
        }
        let package = load_package(&self.shared).map_err(DispatchError::message_only)?;
        let version = package.version.clone();
        let generation = active_room_snapshot(&self.shared).generation;
        let (mut ids, mut target_map) = {
            let stations = self
                .shared
                .stations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let wanted: Vec<String> = match targets {
                Some(list) => list.to_vec(),
                // Cập nhật cả lớp gồm cả máy đang ngoại tuyến đã biết
                // trong phòng: chúng vào hàng chờ bền vững và tự cập
                // nhật khi kết nối lại (trước đây bị bỏ qua lặng lẽ).
                None => stations
                    .values()
                    .filter(|st| st.room_generation == generation)
                    .map(|st| st.machine_id.clone())
                    .collect(),
            };
            let mut map = BTreeMap::new();
            for id in &wanted {
                match stations
                    .get(id)
                    .filter(|st| st.ready && st.room_generation == generation)
                {
                    Some(st) if st.agent_capabilities & AGENT_CAP_SELF_UPDATE == 0 => {
                        map.insert(id.clone(), UpdateTarget { state: "failed".into(), percent: 0,
                            message: "Máy còn bản cũ chưa có bộ tự cập nhật, cần cài thủ công lần cuối".into() });
                    }
                    Some(st) if st.agent_capabilities & AGENT_CAP_SELF_UPDATE_ED25519 == 0 => {
                        // Bản v1.3.0 ký HMAC khóa phòng: không phát gói
                        // Ed25519 (agent cũ decode chữ ký 128 ký tự sẽ
                        // rớt phiên), báo rõ cài thủ công ghim khóa.
                        map.insert(id.clone(), UpdateTarget { state: "failed".into(), percent: 0,
                            message: "Máy đang bản cũ chưa ghim khóa công khai cập nhật, cần cài thủ công một lần cuối bằng bộ cài mới (chọn đúng phòng/mã phòng khi máy giáo viên đang mở) để ghim khóa".into() });
                    }
                    Some(st)
                        if !version_newer(&version, &st.agent_version)
                            && !st.agent_version.is_empty() =>
                    {
                        map.insert(
                            id.clone(),
                            UpdateTarget {
                                state: "done".into(),
                                percent: 100,
                                message: format!("Đã ở phiên bản {}", st.agent_version),
                            },
                        );
                    }
                    Some(_) => {
                        map.insert(
                            id.clone(),
                            UpdateTarget {
                                state: "queued".into(),
                                percent: 0,
                                message: "Chờ phát gói".into(),
                            },
                        );
                    }
                    None => {
                        map.insert(
                            id.clone(),
                            UpdateTarget {
                                state: "queued".into(),
                                percent: 0,
                                message: "Máy ngoại tuyến, sẽ tự cập nhật khi kết nối lại".into(),
                            },
                        );
                    }
                }
            }
            (wanted, map)
        };
        ids.retain(|id| {
            target_map
                .get(id)
                .map(|t| t.state == "queued")
                .unwrap_or(false)
        });
        blockers(&self.shared, &ids)?;
        let apply_after = if mode == UPDATE_MODE_AFTER_LESSON {
            now_unix() + delay_minutes.max(1) * 60
        } else {
            0
        };
        {
            let mut job = self
                .shared
                .update_job
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if job.as_ref().map(|j| j.running).unwrap_or(false) {
                return Err(DispatchError::message_only(
                    "Đang có đợt cập nhật chạy, thầy chờ xong hoặc hủy đợt hiện tại.",
                ));
            }
            // Giữ hàng chờ cũ chưa xong.
            if let Some(old) = job.as_ref() {
                for (id, t) in &old.targets {
                    if t.state == "queued" {
                        target_map.entry(id.clone()).or_insert_with(|| t.clone());
                    }
                }
            }
            *job = Some(UpdateJob {
                request_id,
                version,
                mode,
                apply_after_unix: apply_after,
                paused: false,
                cancelled: false,
                running: false,
                targets: target_map,
            });
        }
        persist_queue(&self.shared);
        let count = ids.len();
        spawn_update_worker(Arc::clone(&self.shared));
        Ok(count)
    }

    /// Ca kiểm tra vừa kết thúc qua giao diện giáo viên: tự chạy lại
    /// đợt cập nhật bị dừng vì ca (nếu có). Xem
    /// `resume_update_after_exam`.
    pub fn resume_update_after_exam(&self) {
        resume_update_after_exam(&self.shared);
    }

    pub fn pause_update(&self, paused: bool) -> Result<(), String> {
        {
            let mut job = self
                .shared
                .update_job
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let job = job.as_mut().ok_or("Chưa có đợt cập nhật nào")?;
            job.paused = paused;
            for t in job.targets.values_mut() {
                if paused && t.state == "downloading" {
                    t.state = "paused".into();
                    t.message = "Đã tạm dừng".into();
                }
                if !paused && t.state == "paused" {
                    t.state = "queued".into();
                    t.message = "Tiếp tục cập nhật".into();
                }
            }
        }
        if !paused {
            spawn_update_worker(Arc::clone(&self.shared));
        }
        Ok(())
    }

    pub fn cancel_update(&self) -> Result<(), String> {
        let (request_id, ids) = {
            let mut job = self
                .shared
                .update_job
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let job = job.as_mut().ok_or("Chưa có đợt cập nhật nào")?;
            job.cancelled = true;
            job.paused = false;
            let ids: Vec<String> = job
                .targets
                .iter()
                .filter(|(_, t)| {
                    matches!(
                        t.state.as_str(),
                        "queued" | "downloading" | "paused" | "staged"
                    )
                })
                .map(|(id, _)| id.clone())
                .collect();
            for t in job.targets.values_mut() {
                if matches!(
                    t.state.as_str(),
                    "queued" | "downloading" | "paused" | "staged"
                ) {
                    t.state = "cancelled".into();
                    t.message = "Thầy đã hủy cập nhật".into();
                }
            }
            (job.request_id, ids)
        };
        for id in &ids {
            let _ = self.send_to_station(id, &TeacherPacket::UpdateCancel { request_id });
        }
        persist_queue(&self.shared);
        Ok(())
    }

    pub fn retry_update(&self, request_id: u64) -> Result<usize, String> {
        self.retry_update_report(request_id)
            .map_err(|err| err.message)
    }

    /// Như `retry_update`, kèm ca chặn có cấu trúc như bắt đầu cập nhật.
    pub fn retry_update_report(&self, request_id: u64) -> Result<usize, DispatchError> {
        let ids: Vec<String> = {
            let job = self
                .shared
                .update_job
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            match job.as_ref() {
                Some(job) => job
                    .targets
                    .iter()
                    .filter(|(_, t)| t.state == "failed")
                    .map(|(id, _)| id.clone())
                    .collect(),
                None => Vec::new(),
            }
        };
        if ids.is_empty() {
            return Err(DispatchError::message_only(
                "Không có máy cập nhật lỗi để thử lại",
            ));
        }
        let mode = self
            .shared
            .update_job
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|j| j.mode)
            .unwrap_or(UPDATE_MODE_NOW);
        self.start_update_report(request_id, Some(&ids), mode, 45)
    }
}

fn spawn_update_worker(shared: Arc<ServerShared>) {
    {
        let mut job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
        match job.as_mut() {
            Some(job) if !job.running && !job.paused && !job.cancelled => job.running = true,
            _ => return,
        }
    }
    thread::spawn(move || {
        loop {
            // Lấy đợt tối đa 5 máy đang online.
            let (request_id, version, mode, apply_after, batch) = {
                let generation = active_room_snapshot(&shared).generation;
                let stations = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                let mut job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
                let Some(job) = job.as_mut() else { return };
                if let Some(blocker) = exam_blocker(&shared) {
                    // Hàng chờ tạo trước ca thi cũng không được phát
                    // gói giữa ca; giữ queued, tự chạy lại khi ca kết
                    // thúc (`resume_update_after_exam` ở mọi đường ca
                    // chuyển sang finished).
                    for target in job.targets.values_mut() {
                        if target.state == "queued" {
                            target.message = exam_queued_message(&blocker);
                        }
                    }
                    job.running = false;
                    return;
                }
                if job.paused || job.cancelled {
                    job.running = false;
                    return;
                }
                let mut batch = Vec::new();
                for (id, t) in job.targets.iter_mut() {
                    if batch.len() >= 5 {
                        break;
                    }
                    if t.state == "queued" {
                        if let Some(st) = stations
                            .get(id)
                            .filter(|st| st.ready && st.room_generation == generation)
                        {
                            if st.agent_capabilities & AGENT_CAP_SELF_UPDATE_ED25519 != 0 {
                                t.state = "downloading".into();
                                t.message = "Đang phát gói".into();
                                batch.push(id.clone());
                            }
                        }
                    }
                }
                (
                    job.request_id,
                    job.version.clone(),
                    job.mode,
                    job.apply_after_unix,
                    batch,
                )
            };
            if batch.is_empty() {
                {
                    let mut job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(job) = job.as_mut() {
                        job.running = false;
                    }
                }
                persist_queue(&shared);
                return;
            }
            if let Err(e) = blockers(&shared, &batch) {
                {
                    let mut job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(job) = job.as_mut() {
                        job.running = false;
                        for id in &batch {
                            if let Some(t) = job.targets.get_mut(id) {
                                t.state = "queued".into();
                                t.message = e.message.clone();
                            }
                        }
                    }
                }
                persist_queue(&shared);
                return;
            }
            let package = match load_package(&shared) {
                Ok(package) if package.version == version => package,
                Ok(package) => {
                    let e = format!(
                        "File cập nhật đã đổi sang phiên bản {} trong lúc đợt {} đang chờ; thầy kiểm tra lại nguồn gói rồi bắt đầu đợt mới.",
                        package.version, version
                    );
                    let mut job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(job) = job.as_mut() {
                        job.running = false;
                        for id in &batch {
                            if let Some(t) = job.targets.get_mut(id) {
                                t.state = "failed".into();
                                t.message = e.clone();
                            }
                        }
                    }
                    return;
                }
                Err(e) => {
                    let mut job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(job) = job.as_mut() {
                        job.running = false;
                        for id in &batch {
                            if let Some(t) = job.targets.get_mut(id) {
                                t.state = "failed".into();
                                t.message = e.clone();
                            }
                        }
                    }
                    return;
                }
            };
            let sha = package.sha256.clone();
            let data = Arc::new(package.data);
            // Ký bằng khóa riêng Ed25519 của máy giáo viên, không dùng
            // khóa phòng: học sinh biết khóa phòng không tự ký được.
            let signature =
                shared
                    .update_signing_key
                    .sign_manifest(&version, data.len() as u64, &sha);
            let handle = TeacherServerHandle {
                shared: Arc::clone(&shared),
            };
            let mut threads = Vec::new();
            for id in batch {
                let handle = handle.clone();
                let shared2 = Arc::clone(&shared);
                let data = Arc::clone(&data);
                let version = version.clone();
                let sha = sha.clone();
                let signature = signature.clone();
                threads.push(thread::spawn(move || {
                    // Ca kiểm tra bắt đầu sau khi đợt phát đã chọn máy:
                    // không phát gói vào giữa ca, đưa máy về hàng chờ
                    // để tự cập nhật lại khi ca kết thúc.
                    if let Some(blocker) = exam_blocker(&shared2) {
                        note_update_status(
                            &shared2,
                            &id,
                            UPDATE_STATE_QUEUED,
                            0,
                            &exam_queued_message(&blocker),
                        );
                        return;
                    }
                    let send = |packet: &TeacherPacket| handle.send_to_station(&id, packet);
                    // Gửi lỗi vì ca vừa bắt đầu (bảng quy tắc chặn gói
                    // cập nhật ở máy chủ) là hoãn, không phải lỗi máy:
                    // đưa về hàng chờ để tự chạy lại sau ca.
                    let note_send_error = |error: &str, percent: u8| {
                        if let Some(blocker) = exam_blocker(&shared2) {
                            note_update_status(
                                &shared2,
                                &id,
                                UPDATE_STATE_QUEUED,
                                percent,
                                &exam_queued_message(&blocker),
                            );
                        } else {
                            note_update_status(&shared2, &id, UPDATE_STATE_FAILED, 0, error);
                        }
                    };
                    let begin = TeacherPacket::UpdateBegin {
                        request_id,
                        version: version.clone(),
                        total_size: data.len() as u64,
                        sha256_hex: sha,
                        signature,
                        mode,
                        apply_after_unix: apply_after,
                    };
                    if let Err(e) = send(&begin) {
                        note_send_error(&e, 0);
                        return;
                    }
                    let mut offset = 0usize;
                    while offset < data.len() {
                        {
                            let job = shared2.update_job.lock().unwrap_or_else(|e| e.into_inner());
                            if job.as_ref().map(|j| j.cancelled).unwrap_or(true) {
                                return;
                            }
                            if job.as_ref().map(|j| j.paused).unwrap_or(false) {
                                drop(job);
                                note_update_status(
                                    &shared2,
                                    &id,
                                    UPDATE_STATE_PAUSED,
                                    ((offset * 100) / data.len()) as u8,
                                    "Đã tạm dừng, bấm tiếp tục để tải lại từ đầu",
                                );
                                return;
                            }
                        }
                        // Ca kiểm tra bắt đầu giữa lúc phát gói: dừng
                        // ngay, phần đã tải dở bị bỏ và tải lại từ đầu
                        // khi ca kết thúc (như tạm dừng), không để máy
                        // khởi động lại giữa bài.
                        if let Some(blocker) = exam_blocker(&shared2) {
                            note_update_status(
                                &shared2,
                                &id,
                                UPDATE_STATE_QUEUED,
                                ((offset * 100) / data.len()) as u8,
                                &exam_queued_message(&blocker),
                            );
                            return;
                        }
                        let end = (offset + UPDATE_CHUNK_BYTES).min(data.len());
                        let chunk = TeacherPacket::UpdateChunk {
                            request_id,
                            offset: offset as u64,
                            data: data[offset..end].to_vec(),
                        };
                        if let Err(e) = send(&chunk) {
                            note_send_error(&e, ((offset * 100) / data.len()) as u8);
                            return;
                        }
                        offset = end;
                    }
                    if let Err(e) = send(&TeacherPacket::UpdateCommit { request_id }) {
                        note_send_error(&e, 100);
                    }
                }));
            }
            for t in threads {
                let _ = t.join();
            }
            persist_queue(&shared);
        }
    });
}

pub(super) fn cancel_job_on_room_switch(shared: &ServerShared) {
    let mut job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(job) = job.as_mut() {
        job.cancelled = true;
        job.running = false;
    }
    *job = None;
    drop(job);
    let _ = fs::remove_file(queue_file(shared));
}

fn update_job_unfinished(shared: &ServerShared) -> bool {
    shared
        .update_job
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|job| {
            !job.cancelled
                && (job.running
                    || job.paused
                    || job.targets.values().any(|target| {
                        matches!(
                            target.state.as_str(),
                            "queued" | "downloading" | "staged" | "applying" | "paused"
                        )
                    }))
        })
        .unwrap_or(false)
}

pub(super) fn update_running(shared: &ServerShared) -> bool {
    shared
        .update_job
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|j| j.running && !j.cancelled)
        .unwrap_or(false)
}

#[cfg(test)]
mod signing_key_tests {
    use super::*;

    fn job_with(states: &[&str]) -> UpdateJob {
        UpdateJob {
            request_id: 1,
            version: env!("CARGO_PKG_VERSION").to_string(),
            mode: UPDATE_MODE_NOW,
            apply_after_unix: 0,
            paused: false,
            cancelled: false,
            running: false,
            targets: states
                .iter()
                .enumerate()
                .map(|(i, state)| {
                    (
                        format!("MAY{:02}", i + 1),
                        UpdateTarget {
                            state: state.to_string(),
                            percent: 0,
                            message: String::new(),
                        },
                    )
                })
                .collect(),
        }
    }

    #[test]
    fn update_resumes_after_exam_only_when_queued_and_not_stopped_by_teacher() {
        // Hàng chờ bị dừng vì ca: ca kết thúc là tự chạy lại, kể cả
        // khi một số máy đã xong/lỗi.
        let job = job_with(&["queued", "done", "failed"]);
        assert!(should_resume_update(Some(&job), false));
        // Ca chưa kết thúc: không chạy.
        assert!(!should_resume_update(Some(&job), true));
        // Thầy đã tạm dừng/hủy: không tự chạy lại sau ca.
        let mut paused = job_with(&["queued"]);
        paused.paused = true;
        assert!(!should_resume_update(Some(&paused), false));
        let mut cancelled = job_with(&["queued"]);
        cancelled.cancelled = true;
        assert!(!should_resume_update(Some(&cancelled), false));
        // Worker đang chạy: không spawn trùng.
        let mut running = job_with(&["queued"]);
        running.running = true;
        assert!(!should_resume_update(Some(&running), false));
        // Không còn máy chờ (xong/lỗi/tạm dừng từng máy): không chạy,
        // máy lỗi chờ thầy bấm thử lại.
        assert!(!should_resume_update(
            Some(&job_with(&["done", "failed", "paused"])),
            false
        ));
        assert!(!should_resume_update(None, false));
    }

    #[test]
    fn signing_key_generated_once_and_reloaded() {
        let dir = std::env::temp_dir().join(format!(
            "qlpm-teacher-signing-key-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let first = load_or_create_update_signing_key(&dir).unwrap();
        let second = load_or_create_update_signing_key(&dir).unwrap();
        assert_eq!(first.public_key_hex(), second.public_key_hex());
        assert!(dir.join(UPDATE_SIGNING_KEY_FILE_NAME).exists());
        // File hỏng: lỗi rõ ràng, không lặng lẽ sinh khóa mới.
        fs::write(
            dir.join(UPDATE_SIGNING_KEY_FILE_NAME),
            "update_signing_seed=xyz\n",
        )
        .unwrap();
        let err = load_or_create_update_signing_key(&dir).unwrap_err();
        assert!(err.contains("ghim lại khóa"), "{err}");
        assert!(
            !err.contains("xyz"),
            "không lộ giá trị khóa trong lỗi: {err}"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
