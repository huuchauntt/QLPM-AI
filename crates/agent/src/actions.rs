//! Remote Teacher Actions executed on Student Workstations:
//! - Launch / Close applications
//! - Safe Clear Desktop (preserves shortcuts & archives student files with timestamp)
//! - Receive homework/exam files (path-traversal safe + D:\ fallback)
//! - Collect student homework files (enforces 500 MB safety cap)
//! - Remote Shutdown / Restart / Cancel power control

use qlpm_common::crypto::{hex_encode, sha256};
use qlpm_common::protocol::{
    is_safe_path_component, ClearDesktopOptions, PowerAction, MAX_COLLECT_BYTES,
};
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClearDesktopReport {
    pub cleaned_count: usize,
    pub preserved_count: usize,
    pub archive_dir: Option<PathBuf>,
    pub cleaned_items: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectFilesReport {
    pub files: Vec<(PathBuf, u64)>,
    pub total_bytes: u64,
    pub truncated_by_500mb_cap: bool,
    /// Số mục symlink/junction (reparse point) đã bỏ qua khi quét: không
    /// bao giờ đi theo liên kết ra ngoài thư mục thu bài.
    pub skipped_link_count: usize,
}

/// True khi metadata (symlink_metadata, không đi theo liên kết) là
/// symlink hoặc Windows reparse point (junction). Junction trên Windows
/// không phải lúc nào cũng báo `is_symlink`, nên kiểm thêm thuộc tính
/// FILE_ATTRIBUTE_REPARSE_POINT (0x400).
pub fn is_link_or_reparse(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    false
}

/// Safely clean a student Desktop directory:
/// - Preserves `.lnk` teaching shortcuts when `preserve_shortcuts` is true
/// - Preserves explicitly protected names (`desktop.ini`, `BaiTap`, `NopBai`, etc.)
/// - Archives removed items into `archive_root` when `archive_first` is true, or deletes permanently.
pub fn clear_desktop(
    desktop_dir: &Path,
    archive_root: &Path,
    opts: &ClearDesktopOptions,
) -> Result<ClearDesktopReport, String> {
    if !desktop_dir.exists() {
        return Err(format!("Không tìm thấy thư mục Desktop: {}", desktop_dir.display()));
    }

    let protected_lower: Vec<String> = opts
        .protected_names
        .iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();

    let mut cleaned_items = Vec::new();
    let mut preserved_count = 0usize;
    let mut archive_created: Option<PathBuf> = None;

    let entries = fs::read_dir(desktop_dir)
        .map_err(|e| format!("Không đọc được Desktop '{}': {e}", desktop_dir.display()))?;

    for entry_res in entries {
        let entry = entry_res.map_err(|e| format!("Lỗi duyệt tệp Desktop: {e}"))?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let name_low = name.to_ascii_lowercase();

        let is_shortcut = name_low.ends_with(".lnk") || name_low.ends_with(".url");
        if (opts.preserve_shortcuts && is_shortcut) || protected_lower.contains(&name_low) {
            preserved_count += 1;
            continue;
        }

        if opts.archive_first {
            if archive_created.is_none() {
                fs::create_dir_all(archive_root)
                    .map_err(|e| format!("Không tạo được thư mục lưu tạm Desktop: {e}"))?;
                archive_created = Some(archive_root.to_path_buf());
            }
            let dest = unique_archive_dest(archive_root, &name);
            if fs::rename(&path, &dest).is_err() {
                if path.is_dir() {
                    copy_dir_all(&path, &dest).map_err(|e| {
                        format!("Không sao chép được thư mục '{}' vào lưu tạm: {e}", path.display())
                    })?;
                    fs::remove_dir_all(&path).map_err(|e| {
                        format!("Không dọn được thư mục gốc '{}': {e}", path.display())
                    })?;
                } else {
                    fs::copy(&path, &dest).map_err(|e| {
                        format!("Không sao chép được tệp '{}' vào lưu tạm: {e}", path.display())
                    })?;
                    fs::remove_file(&path).map_err(|e| {
                        format!("Không dọn được tệp gốc '{}': {e}", path.display())
                    })?;
                }
            }
        } else if path.is_dir() {
            fs::remove_dir_all(&path)
                .map_err(|e| format!("Không xóa được thư mục '{}': {e}", path.display()))?;
        } else {
            fs::remove_file(&path)
                .map_err(|e| format!("Không xóa được tệp '{}': {e}", path.display()))?;
        }
        cleaned_items.push(name);
    }

    Ok(ClearDesktopReport {
        cleaned_count: cleaned_items.len(),
        preserved_count,
        archive_dir: archive_created,
        cleaned_items,
    })
}

fn unique_archive_dest(archive_root: &Path, name: &str) -> PathBuf {
    let direct = archive_root.join(name);
    if !direct.exists() {
        return direct;
    }
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| name.to_string());
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    for idx in 1..10_000 {
        let candidate = archive_root.join(format!("{stem}_{idx}{ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    archive_root.join(format!("{name}_dup"))
}

fn copy_dir_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let dst_path = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_all(&entry.path(), &dst_path)?;
        } else {
            fs::copy(entry.path(), dst_path)?;
        }
    }
    Ok(())
}

/// Guard against path traversal (`../`) when saving a Teacher-pushed file on the Student PC.
/// `filename` must be one safe component (no `/` or `\` on any OS — the
/// folder structure of a folder send travels in `dest_subdir`, never in
/// the file name).
pub fn safe_join_filename(dest_dir: &Path, filename: &str) -> Result<PathBuf, String> {
    let candidate = Path::new(filename);
    let mut parts = candidate.components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(base)), None)
            if is_safe_path_component(&base.to_string_lossy()) =>
        {
            Ok(dest_dir.join(base))
        }
        _ => Err(format!("Tên tệp không an toàn (chặn path traversal): '{filename}'")),
    }
}

/// Create `dest_dir` and prove it really lives under `root` after
/// resolving symlinks/junctions: a student-planted junction inside
/// `Desktop\BaiTap` pointing elsewhere must not redirect a teacher file
/// send outside the allowed folder. Returns the canonical destination.
pub fn ensure_dir_under(root: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    // Gốc tự nó là junction/symlink thì canonical-check bên dưới vẫn "đạt"
    // trong khi tệp thật ra nằm ngoài: từ chối ngay.
    if let Ok(meta) = fs::symlink_metadata(root) {
        if is_link_or_reparse(&meta) {
            return Err(format!(
                "Thư mục gốc '{}' là liên kết/junction nên không lưu tệp qua đó",
                root.display()
            ));
        }
        if !meta.is_dir() {
            return Err(format!(
                "Thư mục gốc '{}' không phải thư mục",
                root.display()
            ));
        }
    }
    fs::create_dir_all(root)
        .map_err(|e| format!("Không tạo được thư mục '{}': {e}", root.display()))?;
    if let Ok(meta) = fs::symlink_metadata(root) {
        if is_link_or_reparse(&meta) {
            return Err(format!(
                "Thư mục gốc '{}' là liên kết/junction nên không lưu tệp qua đó",
                root.display()
            ));
        }
    }
    let canon_root = fs::canonicalize(root)
        .map_err(|e| format!("Không xác định được thư mục gốc '{}': {e}", root.display()))?;

    // Tạo từng cấp một và kiểm tra liên kết ở MỌI cấp trước khi đi xuống:
    // create_dir_all(dest) một mạch sẽ tạo thư mục thật ở đích của một
    // junction trung gian trước khi canonical-check kịp từ chối.
    let rel = match dest_dir.strip_prefix(root) {
        Ok(rel) => rel.to_path_buf(),
        Err(_) => {
            // Đích không nằm dưới gốc theo đường dẫn chữ: chỉ chấp nhận
            // khi nó đã tồn tại và canonical thật sự nằm trong gốc
            // (không tự tạo gì ở ngoài).
            let canon_dest = fs::canonicalize(dest_dir).map_err(|e| {
                format!(
                    "Thư mục đích '{}' nằm ngoài thư mục cho phép '{}' nên không lưu tệp ({e})",
                    dest_dir.display(),
                    root.display()
                )
            })?;
            if !canon_dest.starts_with(&canon_root) {
                return Err(format!(
                    "Thư mục đích '{}' nằm ngoài thư mục cho phép '{}' (có thể do liên kết/junction) nên không lưu tệp",
                    dest_dir.display(),
                    root.display()
                ));
            }
            return Ok(canon_dest);
        }
    };
    let mut cur = root.to_path_buf();
    for comp in rel.components() {
        let Component::Normal(seg) = comp else {
            return Err(format!(
                "Thư mục đích '{}' chứa thành phần đường dẫn không an toàn",
                dest_dir.display()
            ));
        };
        cur.push(seg);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if is_link_or_reparse(&meta) {
                    return Err(format!(
                        "Thư mục đích '{}' đi qua liên kết/junction '{}' nên không lưu tệp",
                        dest_dir.display(),
                        cur.display()
                    ));
                }
                if !meta.is_dir() {
                    return Err(format!(
                        "Đường dẫn '{}' đã tồn tại nhưng không phải thư mục",
                        cur.display()
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&cur).map_err(|e| {
                    format!("Không tạo được thư mục đích '{}': {e}", cur.display())
                })?;
            }
            Err(e) => {
                return Err(format!(
                    "Không kiểm tra được thư mục đích '{}': {e}",
                    cur.display()
                ));
            }
        }
    }
    let canon_dest = fs::canonicalize(dest_dir).map_err(|e| {
        format!("Không xác định được thư mục đích '{}': {e}", dest_dir.display())
    })?;
    if !canon_dest.starts_with(&canon_root) {
        return Err(format!(
            "Thư mục đích '{}' nằm ngoài thư mục cho phép '{}' (có thể do liên kết/junction) nên không lưu tệp",
            dest_dir.display(),
            root.display()
        ));
    }
    Ok(canon_dest)
}

/// Receive a file sent by the Teacher into `dest_dir` (auto-creates directory).
/// A pre-planted symlink at the target path is removed first so the write
/// can never follow it outside `dest_dir`.
pub fn receive_teacher_file(dest_dir: &Path, filename: &str, data: &[u8]) -> Result<PathBuf, String> {
    if let Ok(meta) = fs::symlink_metadata(dest_dir) {
        if is_link_or_reparse(&meta) {
            return Err(format!(
                "Thư mục đích '{}' là liên kết/junction nên không lưu tệp qua đó",
                dest_dir.display()
            ));
        }
    }
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Không tạo được thư mục đích '{}': {e}", dest_dir.display()))?;
    let target = safe_join_filename(dest_dir, filename)?;
    if let Ok(meta) = fs::symlink_metadata(&target) {
        if is_link_or_reparse(&meta) {
            // Junctions to directories need remove_dir on Windows.
            if fs::remove_file(&target).is_err() {
                fs::remove_dir(&target).map_err(|e| {
                    format!(
                        "Không gỡ được liên kết cũ tại '{}' để lưu tệp an toàn: {e}",
                        target.display()
                    )
                })?;
            }
        } else if meta.is_dir() {
            return Err(format!(
                "Đã có thư mục trùng tên tệp '{}' nên không lưu đè được",
                target.display()
            ));
        }
    }
    fs::write(&target, data)
        .map_err(|e| format!("Không lưu được tệp '{}': {e}", target.display()))?;
    Ok(target)
}

/// Recursively scan a student submission directory while strictly enforcing the 500 MB collection cap.
pub fn collect_student_files(source_dir: &Path, max_bytes: u64) -> Result<CollectFilesReport, String> {
    let limit = max_bytes.min(MAX_COLLECT_BYTES);
    match fs::symlink_metadata(source_dir) {
        Ok(meta) if is_link_or_reparse(&meta) => {
            return Err(format!(
                "Thư mục thu bài '{}' là liên kết/junction nên không thu qua đó",
                source_dir.display()
            ));
        }
        Ok(meta) if !meta.is_dir() => {
            return Err(format!(
                "Thư mục thu bài không tồn tại: {}",
                source_dir.display()
            ));
        }
        Ok(_) => {}
        Err(_) => {
            return Err(format!(
                "Thư mục thu bài không tồn tại: {}",
                source_dir.display()
            ));
        }
    }

    let mut files = Vec::new();
    let mut total_bytes = 0u64;
    let mut truncated = false;
    let mut skipped_link_count = 0usize;
    let mut stack = vec![source_dir.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir)
            .map_err(|e| format!("Không đọc được thư mục '{}': {e}", dir.display()))?;
        for entry_res in entries {
            let entry = entry_res.map_err(|e| format!("Lỗi đọc mục trong thư mục thu bài: {e}"))?;
            let path = entry.path();
            // symlink_metadata: không đi theo liên kết ở bất kỳ cấp nào.
            // path.is_dir()/is_file() đi theo junction/symlink nên một
            // junction trong NopBai trỏ ra ngoài sẽ thu cả tệp ngoài.
            let meta = match fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                Err(_) => continue,
            };
            if is_link_or_reparse(&meta) {
                skipped_link_count += 1;
                continue;
            }
            if meta.is_dir() {
                stack.push(path);
            } else if meta.is_file() {
                let sz = meta.len();
                if total_bytes.saturating_add(sz) > limit {
                    truncated = true;
                    continue;
                }
                total_bytes += sz;
                files.push((path, sz));
            }
        }
    }

    Ok(CollectFilesReport {
        files,
        total_bytes,
        truncated_by_500mb_cap: truncated,
        skipped_link_count,
    })
}

/// Kết quả pha 2 thu bài kiểm tra: xóa đúng các tệp đã liệt kê.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteCollectedReport {
    pub deleted: Vec<String>,
    /// `(relative_path, lý do)` cho từng tệp không xóa được/bị từ chối.
    pub failed: Vec<(String, String)>,
}

/// Xóa đúng các `relative_paths` đã thu trong `source_dir`
/// (`Desktop\NopBai`) sau khi máy giáo viên kiểm chứng nhận đủ bài.
///
/// An toàn: mỗi đường dẫn phải là đường dẫn tương đối thuần (chỉ thành
/// phần Normal, không `..`/gốc ổ đĩa), tệp đích phải nằm trong
/// `source_dir`, là tệp thường và không phải symlink (không đi theo liên
/// kết ra ngoài). Chỉ xóa tệp trong danh sách — không xóa thư mục, không
/// quét/xóa tệp khác trong NopBai. Tệp lỗi được ghi riêng, các tệp còn
/// lại vẫn xử lý để ack báo đúng từng phần.
pub fn delete_collected_files(
    source_dir: &Path,
    relative_paths: &[String],
    checks: &[(u64, String)],
) -> DeleteCollectedReport {
    let mut report = DeleteCollectedReport {
        deleted: Vec::new(),
        failed: Vec::new(),
    };
    // Thiếu checks song song (gói giáo viên cũ) thì không xóa gì cả:
    // không kiểm chứng được tệp hiện tại còn đúng bản đã thu hay không.
    if checks.len() != relative_paths.len() {
        for relative_path in relative_paths {
            report.failed.push((
                relative_path.clone(),
                "thiếu thông tin kiểm chứng size/SHA-256 từ máy giáo viên nên không xóa (fail-closed)"
                    .to_string(),
            ));
        }
        return report;
    }
    if let Ok(meta) = fs::symlink_metadata(source_dir) {
        if is_link_or_reparse(&meta) {
            for relative_path in relative_paths {
                report.failed.push((
                    relative_path.clone(),
                    "thư mục NopBai là liên kết/junction nên không xóa qua đó".to_string(),
                ));
            }
            return report;
        }
    }
    let canon_source = fs::canonicalize(source_dir).ok();
    for (relative_path, (want_size, want_sha256)) in relative_paths.iter().zip(checks.iter()) {
        let rel = Path::new(relative_path.trim());
        let mut dest = source_dir.to_path_buf();
        let mut segments = 0usize;
        let mut valid = !relative_path.trim().is_empty();
        for comp in rel.components() {
            match comp {
                Component::Normal(seg) => {
                    dest.push(seg);
                    segments += 1;
                }
                // "." ở đầu/giữa không đổi đích; mọi thành phần khác
                // (.., gốc, tiền tố ổ đĩa) đều là traversal.
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    valid = false;
                    break;
                }
            }
        }
        if !valid || segments == 0 || segments > 16 || !dest.starts_with(source_dir) {
            report.failed.push((
                relative_path.clone(),
                "đường dẫn không an toàn (chặn path traversal)".to_string(),
            ));
            continue;
        }
        // Kiểm tra liên kết ở MỌI cấp thư mục con, không chỉ tệp cuối:
        // NopBai/Nhom1 là junction ra ngoài thì tệp cuối trông vẫn
        // "thường" nhưng thật ra nằm ngoài NopBai.
        let mut cur = source_dir.to_path_buf();
        let mut link_at: Option<PathBuf> = None;
        for comp in rel.components() {
            if let Component::Normal(seg) = comp {
                cur.push(seg);
                if let Ok(meta) = fs::symlink_metadata(&cur) {
                    if is_link_or_reparse(&meta) {
                        link_at = Some(cur.clone());
                        break;
                    }
                }
            }
        }
        if let Some(link) = link_at {
            report.failed.push((
                relative_path.clone(),
                format!(
                    "đi qua liên kết/junction '{}', không xóa theo liên kết",
                    link.display()
                ),
            ));
            continue;
        }
        match fs::symlink_metadata(&dest) {
            Ok(meta) if !meta.is_file() => {
                report.failed.push((
                    relative_path.clone(),
                    "không phải tệp thường (không xóa thư mục)".to_string(),
                ));
            }
            Ok(meta) => {
                // Chỉ xóa đúng bản đã thu: size + SHA-256 phải khớp dữ
                // liệu máy giáo viên đã nhận. Học sinh sửa/thay tệp sau
                // khi thu thì bản mới được giữ lại và ack báo rõ.
                if meta.len() != *want_size {
                    report.failed.push((
                        relative_path.clone(),
                        format!(
                            "tệp đã thay đổi sau khi thu (size hiện tại {} khác size đã thu {want_size}) nên không xóa",
                            meta.len()
                        ),
                    ));
                    continue;
                }
                if let (Some(canon_source), Ok(canon_dest)) =
                    (&canon_source, fs::canonicalize(&dest))
                {
                    if !canon_dest.starts_with(canon_source) {
                        report.failed.push((
                            relative_path.clone(),
                            "tệp nằm ngoài Desktop\\NopBai sau khi giải liên kết nên không xóa"
                                .to_string(),
                        ));
                        continue;
                    }
                }
                match fs::read(&dest) {
                    Ok(bytes) => {
                        let got = hex_encode(&sha256(&bytes));
                        if bytes.len() as u64 != *want_size
                            || !got.eq_ignore_ascii_case(want_sha256.trim())
                        {
                            report.failed.push((
                                relative_path.clone(),
                                "tệp đã thay đổi sau khi thu (SHA-256 không khớp bản đã thu) nên không xóa"
                                    .to_string(),
                            ));
                            continue;
                        }
                    }
                    Err(e) => {
                        report.failed.push((
                            relative_path.clone(),
                            format!("không đọc được tệp để kiểm chứng SHA-256: {e}"),
                        ));
                        continue;
                    }
                }
                match fs::remove_file(&dest) {
                    Ok(()) => report.deleted.push(relative_path.clone()),
                    Err(e) => report
                        .failed
                        .push((relative_path.clone(), format!("không xóa được: {e}"))),
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                report.failed.push((
                    relative_path.clone(),
                    "tệp không còn tồn tại trên máy học sinh".to_string(),
                ));
            }
            Err(e) => {
                report
                    .failed
                    .push((relative_path.clone(), format!("không kiểm tra được tệp: {e}")));
            }
        }
    }
    report
}

fn sanitize_power_reason(reason: &str) -> String {
    reason
        .chars()
        .filter(|c| !c.is_control() && *c != '"')
        .take(200)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Build the exact Windows command line for Remote Power (Shutdown / Restart / Cancel).
/// Executed as an argv array (never through a shell); the reason is sanitized anyway.
pub fn build_power_command(action: &PowerAction) -> Vec<String> {
    match action {
        PowerAction::Shutdown { delay_secs, reason } => vec![
            "shutdown.exe".to_string(),
            "/s".to_string(),
            "/f".to_string(),
            "/t".to_string(),
            delay_secs.to_string(),
            "/c".to_string(),
            sanitize_power_reason(reason),
        ],
        PowerAction::Restart { delay_secs, reason } => vec![
            "shutdown.exe".to_string(),
            "/r".to_string(),
            "/f".to_string(),
            "/t".to_string(),
            delay_secs.to_string(),
            "/c".to_string(),
            sanitize_power_reason(reason),
        ],
        PowerAction::CancelPending => vec!["shutdown.exe".to_string(), "/a".to_string()],
    }
}

/// Core Windows & QLPM processes that MUST NEVER be terminated when Teacher clicks "Close All Student Apps".
pub const PROTECTED_SYSTEM_PROCESSES: &[&str] = &[
    "maytram.exe",
    "system",
    "registry",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "winlogon.exe",
    "dwm.exe",
    "svchost.exe",
    "explorer.exe",
    "sihost.exe",
    "taskhostw.exe",
    "ctfmon.exe",
    "conhost.exe",
    "runtimebroker.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "audiodg.exe",
    "spoolsv.exe",
    "unikeynt.exe",
    "evkey64.exe",
    "evkey32.exe",
    "idle",
    "fontdrvhost.exe",
    "dllhost.exe",
    "lsaiso.exe",
    "secure system",
    "memory compression",
    "systemsettings.exe",
    "textinputhost.exe",
    "applicationframehost.exe",
    "searchindexer.exe",
    "wmiprvse.exe",
    "msmpeng.exe",
    "securityhealthservice.exe",
    "nissrv.exe",
    "sppsvc.exe",
    "trustedinstaller.exe",
    "tiworker.exe",
    "vssvc.exe",
    "wudfhost.exe",
    "dashost.exe",
    "smartscreen.exe",
    "consent.exe",
    "logonui.exe",
    "csrss.exe",
];

pub fn is_protected_process(process_name: &str) -> bool {
    let low = process_name.trim().to_ascii_lowercase();
    PROTECTED_SYSTEM_PROCESSES.iter().any(|p| *p == low)
}

/// Validate a process image name for CloseApp / kill-by-image (C8): a plain
/// `name.exe` file name only — no paths, no wildcards (taskkill /IM honours
/// `*`/`?`), no quotes/control characters, and never a protected process or
/// MayTram itself. Returns the trimmed name.
pub fn validate_process_image_name(process_name: &str) -> Result<String, String> {
    let name = process_name.trim();
    if name.is_empty() {
        return Err("Tên tiến trình cần đóng không được để trống.".to_string());
    }
    if name.len() > 128 {
        return Err("Tên tiến trình quá dài.".to_string());
    }
    if name.contains(['/', '\\', '*', '?', '"', '<', '>', '|', ':', ';', '&', '%'])
        || name.chars().any(|c| c.is_control())
    {
        return Err(format!(
            "Tên tiến trình không hợp lệ (chỉ chấp nhận tên file .exe thuần, không đường dẫn/ký tự đại diện): '{process_name}'"
        ));
    }
    let low = name.to_ascii_lowercase();
    if !low.ends_with(".exe") || low.len() <= 4 {
        return Err(format!(
            "Tên tiến trình phải là tên file .exe: '{process_name}'"
        ));
    }
    let stem = &low[..low.len() - 4];
    if stem.trim().is_empty()
        || !stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-' | '+' | '(' | ')'))
    {
        return Err(format!("Tên tiến trình không hợp lệ: '{process_name}'"));
    }
    if is_protected_process(name) {
        return Err(format!(
            "Từ chối đóng tiến trình hệ thống/được bảo vệ: '{name}'"
        ));
    }
    Ok(name.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloseAllAppsPlan {
    pub processes_to_close: Vec<String>,
    pub preserved_processes: Vec<String>,
    pub commands: Vec<Vec<String>>,
}

/// Build the exact Windows argv for closing one app remotely (C8).
/// Validates the image name and never kills the process tree (`/T` removed):
/// only the named application itself is terminated.
pub fn build_close_app_command(process_name: &str, force: bool) -> Result<Vec<String>, String> {
    let name = validate_process_image_name(process_name)?;
    let mut args = vec!["taskkill.exe".to_string()];
    if force {
        args.push("/F".to_string());
    }
    args.push("/IM".to_string());
    args.push(name);
    Ok(args)
}

/// Plan closing ALL student-opened applications on a workstation while strictly protecting
/// Windows OS processes, Vietnamese IMEs, and `MayTram.exe` itself.
pub fn plan_close_all_student_apps(
    running_processes: &[String],
    extra_preserve: &[String],
    force: bool,
) -> CloseAllAppsPlan {
    let extra_low: Vec<String> = extra_preserve
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();

    let mut to_close = Vec::new();
    let mut preserved = Vec::new();
    let mut seen_close = Vec::new();

    for proc_name in running_processes {
        let trimmed = proc_name.trim();
        if trimmed.is_empty() {
            continue;
        }
        let low = trimmed.to_ascii_lowercase();
        let is_protected = PROTECTED_SYSTEM_PROCESSES.iter().any(|p| *p == low)
            || extra_low.iter().any(|p| p == &low);

        if is_protected {
            preserved.push(trimmed.to_string());
        } else if !seen_close.contains(&low) {
            seen_close.push(low);
            to_close.push(trimmed.to_string());
        }
    }

    // Every command is validated; anything invalid or protected is dropped
    // from the close list instead of reaching taskkill.
    let mut validated_close = Vec::new();
    let mut commands = Vec::new();
    for p in to_close {
        if let Ok(cmd) = build_close_app_command(&p, force) {
            validated_close.push(p);
            commands.push(cmd);
        }
    }
    let to_close = validated_close;

    CloseAllAppsPlan {
        processes_to_close: to_close,
        preserved_processes: preserved,
        commands,
    }
}

/// One allowlisted teaching application (C8): friendly aliases, the real exe
/// name, and candidate absolute install paths (`%VAR%` expanded at resolve time).
pub struct TeachingApp {
    pub aliases: &'static [&'static str],
    pub exe_name: &'static str,
    pub candidate_paths: &'static [&'static str],
}


/// LaunchApp allowlist: only these teaching applications may be started remotely.
/// Anything else (URLs, .bat/.ps1/.msi, UNC paths, protocol handlers, arbitrary
/// executables) is refused — there is no shell (`cmd /C start`) anywhere (C8).
pub const TEACHING_APPS: &[TeachingApp] = &[
    TeachingApp {
        aliases: &["word", "winword", "microsoft word"],
        exe_name: "WINWORD.EXE",
        candidate_paths: &[
            concat!(r"%ProgramFiles%\Microsoft Office\root\Office16\", "WINWORD.EXE"),
            concat!(r"%ProgramFiles(x86)%\Microsoft Office\root\Office16\", "WINWORD.EXE"),
            concat!(r"%ProgramFiles%\Microsoft Office\Office15\", "WINWORD.EXE"),
            concat!(r"%ProgramFiles(x86)%\Microsoft Office\Office15\", "WINWORD.EXE"),
        ],
    },
    TeachingApp {
        aliases: &["excel", "microsoft excel"],
        exe_name: "EXCEL.EXE",
        candidate_paths: &[
            concat!(r"%ProgramFiles%\Microsoft Office\root\Office16\", "EXCEL.EXE"),
            concat!(r"%ProgramFiles(x86)%\Microsoft Office\root\Office16\", "EXCEL.EXE"),
            concat!(r"%ProgramFiles%\Microsoft Office\Office15\", "EXCEL.EXE"),
            concat!(r"%ProgramFiles(x86)%\Microsoft Office\Office15\", "EXCEL.EXE"),
        ],
    },
    TeachingApp {
        aliases: &["powerpoint", "ppt", "powerpnt", "microsoft powerpoint"],
        exe_name: "POWERPNT.EXE",
        candidate_paths: &[
            concat!(r"%ProgramFiles%\Microsoft Office\root\Office16\", "POWERPNT.EXE"),
            concat!(r"%ProgramFiles(x86)%\Microsoft Office\root\Office16\", "POWERPNT.EXE"),
            concat!(r"%ProgramFiles%\Microsoft Office\Office15\", "POWERPNT.EXE"),
            concat!(r"%ProgramFiles(x86)%\Microsoft Office\Office15\", "POWERPNT.EXE"),
        ],
    },
    TeachingApp {
        aliases: &["onenote", "microsoft onenote"],
        exe_name: "ONENOTE.EXE",
        candidate_paths: &[
            concat!(r"%ProgramFiles%\Microsoft Office\root\Office16\", "ONENOTE.EXE"),
            concat!(r"%ProgramFiles(x86)%\Microsoft Office\root\Office16\", "ONENOTE.EXE"),
        ],
    },
    TeachingApp {
        aliases: &["paint", "mspaint"],
        exe_name: "mspaint.exe",
        candidate_paths: &[r"%SystemRoot%\System32\mspaint.exe"],
    },
    TeachingApp {
        aliases: &["notepad"],
        exe_name: "notepad.exe",
        candidate_paths: &[r"%SystemRoot%\System32\notepad.exe"],
    },
    TeachingApp {
        aliases: &["calc", "calculator"],
        exe_name: "calc.exe",
        candidate_paths: &[r"%SystemRoot%\System32\calc.exe"],
    },
    TeachingApp {
        aliases: &["explorer", "file explorer"],
        exe_name: "explorer.exe",
        candidate_paths: &[r"%SystemRoot%\explorer.exe"],
    },
    TeachingApp {
        aliases: &["scratch", "scratch3", "scratch 3"],
        exe_name: "Scratch 3.exe",
        candidate_paths: &[
            r"%ProgramFiles%\Scratch 3\Scratch 3.exe",
            r"%LOCALAPPDATA%\Programs\Scratch 3\Scratch 3.exe",
            r"%LOCALAPPDATA%\Programs\scratch-desktop\Scratch 3.exe",
        ],
    },
    TeachingApp {
        aliases: &["python", "idle", "pythonw"],
        exe_name: "pythonw.exe",
        candidate_paths: &[
            r"%LOCALAPPDATA%\Programs\Python\Python314\pythonw.exe",
            r"%LOCALAPPDATA%\Programs\Python\Python313\pythonw.exe",
            r"%LOCALAPPDATA%\Programs\Python\Python312\pythonw.exe",
            r"%LOCALAPPDATA%\Programs\Python\Python311\pythonw.exe",
            r"%LOCALAPPDATA%\Programs\Python\Python310\pythonw.exe",
            r"%ProgramFiles%\Python312\pythonw.exe",
            r"%ProgramFiles%\Python311\pythonw.exe",
        ],
    },
    TeachingApp {
        aliases: &["vscode", "vs code", "code"],
        exe_name: "Code.exe",
        candidate_paths: &[
            r"%LOCALAPPDATA%\Programs\Microsoft VS Code\Code.exe",
            r"%ProgramFiles%\Microsoft VS Code\Code.exe",
        ],
    },
    TeachingApp {
        aliases: &["visual studio", "devenv"],
        exe_name: "devenv.exe",
        candidate_paths: &[
            r"%ProgramFiles%\Microsoft Visual Studio\2022\Community\Common7\IDE\devenv.exe",
            r"%ProgramFiles%\Microsoft Visual Studio\2022\Professional\Common7\IDE\devenv.exe",
            r"%ProgramFiles%\Microsoft Visual Studio\2022\Enterprise\Common7\IDE\devenv.exe",
            r"%ProgramFiles(x86)%\Microsoft Visual Studio\2019\Community\Common7\IDE\devenv.exe",
        ],
    },
    TeachingApp {
        aliases: &["chrome", "google chrome"],
        exe_name: "chrome.exe",
        candidate_paths: &[
            r"%ProgramFiles%\Google\Chrome\Application\chrome.exe",
            r"%ProgramFiles(x86)%\Google\Chrome\Application\chrome.exe",
            r"%LOCALAPPDATA%\Google\Chrome\Application\chrome.exe",
        ],
    },
    TeachingApp {
        aliases: &["edge", "msedge", "microsoft edge"],
        exe_name: "msedge.exe",
        candidate_paths: &[
            r"%ProgramFiles(x86)%\Microsoft\Edge\Application\msedge.exe",
            r"%ProgramFiles%\Microsoft\Edge\Application\msedge.exe",
        ],
    },
    TeachingApp {
        aliases: &["coccoc", "coc coc"],
        exe_name: "browser.exe",
        candidate_paths: &[
            r"%LOCALAPPDATA%\CocCoc\Browser\Application\browser.exe",
            r"%ProgramFiles%\CocCoc\Browser\Application\browser.exe",
            r"%ProgramFiles(x86)%\CocCoc\Browser\Application\browser.exe",
        ],
    },
    TeachingApp {
        aliases: &["firefox"],
        exe_name: "firefox.exe",
        candidate_paths: &[
            r"%ProgramFiles%\Mozilla Firefox\firefox.exe",
            r"%ProgramFiles(x86)%\Mozilla Firefox\firefox.exe",
        ],
    },
    TeachingApp {
        aliases: &["libreoffice", "soffice", "writer"],
        exe_name: "soffice.exe",
        candidate_paths: &[
            r"%ProgramFiles%\LibreOffice\program\soffice.exe",
            r"%ProgramFiles(x86)%\LibreOffice\program\soffice.exe",
        ],
    },
    TeachingApp {
        aliases: &["geogebra"],
        exe_name: "GeoGebra.exe",
        candidate_paths: &[
            r"%ProgramFiles%\GeoGebra\GeoGebra.exe",
            r"%LOCALAPPDATA%\Programs\GeoGebra\GeoGebra.exe",
        ],
    },
];

fn find_teaching_app(program: &str) -> Option<&'static TeachingApp> {
    let low = program.trim().to_ascii_lowercase();
    TEACHING_APPS.iter().find(|app| {
        app.exe_name.eq_ignore_ascii_case(&low)
            || app.aliases.iter().any(|a| *a == low)
    })
}

/// Resolve friendly classroom app names to the allowlisted exe name.
/// Unknown names are returned unchanged (callers that execute must use
/// [`validate_launch_request`], which refuses anything not allowlisted).
pub fn resolve_teaching_app_alias(program: &str) -> String {
    match find_teaching_app(program) {
        Some(app) => app.exe_name.to_string(),
        None => program.trim().to_string(),
    }
}

/// A validated remote-launch request: allowlisted app + filtered arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchSpec {
    pub exe_name: String,
    /// Absolute path supplied by the teacher (already checked to name an
    /// allowlisted exe); existence is verified again at execution time.
    pub explicit_path: Option<PathBuf>,
    pub args: Vec<String>,
    pub maximize: bool,
}

fn validate_launch_arg(arg: &str) -> Result<String, String> {
    let a = arg.trim();
    if a.is_empty() {
        return Err("Tham số mở ứng dụng không được để trống.".to_string());
    }
    if a.len() > 512 {
        return Err("Tham số mở ứng dụng quá dài.".to_string());
    }
    // No shell is involved, but reject anything that could smuggle a second
    // command, a URL/protocol handler, a UNC path or an environment expansion.
    if a.chars().any(|c| c.is_control())
        || a.contains(['&', '|', ';', '<', '>', '^', '`', '"', '%', '\n', '\r'])
        || a.contains("://")
        || a.starts_with("\\\\")
    {
        return Err(format!("Tham số mở ứng dụng chứa ký tự không an toàn: '{arg}'"));
    }
    Ok(a.to_string())
}

/// pythonw -c <code> là chạy mã tùy ý từ xa, không phải mở ứng dụng dạy
/// học: từ chối mọi dạng -c (kể cả gộp cờ kiểu -Ic, -cCODE). -m idlelib
/// (mở IDLE) vẫn được phép.
fn reject_python_inline_code(exe_name: &str, args: &[String]) -> Result<(), String> {
    if !exe_name.eq_ignore_ascii_case("pythonw.exe") {
        return Ok(());
    }
    for arg in args {
        let a = arg.trim();
        let is_inline = a == "-c"
            || (a.len() > 1
                && a.starts_with('-')
                && !a.starts_with("--")
                && a[1..].chars().take_while(|c| c.is_ascii_alphabetic()).any(|c| c == 'c')
                && a[1..].chars().next().is_some_and(|c| c.is_ascii_alphabetic()));
        if is_inline {
            return Err(
                "Từ chối tham số -c cho pythonw (chạy mã inline từ xa không được phép)."
                    .to_string(),
            );
        }
    }
    Ok(())
}

/// Validate a LaunchApp request against the teaching-app allowlist (C8).
/// Accepts: a known alias, a known exe name, or an absolute local path whose
/// file name is a known exe. Rejects URLs, UNC paths, scripts/installers,
/// relative paths with separators, and dangerous argument characters.
pub fn validate_launch_request(
    program: &str,
    args: &[String],
    maximize: bool,
) -> Result<LaunchSpec, String> {
    let raw = program.trim();
    if raw.is_empty() {
        return Err("Tên hoặc đường dẫn ứng dụng cần mở không được để trống.".to_string());
    }
    if raw.contains("://") || raw.starts_with("\\\\") {
        return Err(format!(
            "Từ chối mở URL/đường dẫn mạng từ xa: '{program}'"
        ));
    }
    if raw.chars().any(|c| c.is_control() || matches!(c, '"' | '&' | '|' | ';' | '<' | '>' | '^' | '`' | '%')) {
        return Err(format!("Tên ứng dụng chứa ký tự không an toàn: '{program}'"));
    }
    if args.len() > 16 {
        return Err("Quá nhiều tham số mở ứng dụng.".to_string());
    }
    let clean_args = args
        .iter()
        .filter(|a| !a.trim().is_empty())
        .map(|a| validate_launch_arg(a))
        .collect::<Result<Vec<_>, _>>()?;

    // Alias or bare exe name.
    if !raw.contains(['/', '\\']) {
        let app = find_teaching_app(raw).ok_or_else(|| {
            format!("Ứng dụng '{program}' không nằm trong danh sách ứng dụng dạy học được phép mở từ xa.")
        })?;
        reject_python_inline_code(app.exe_name, &clean_args)?;
        return Ok(LaunchSpec {
            exe_name: app.exe_name.to_string(),
            explicit_path: None,
            args: clean_args,
            maximize,
        });
    }

    // Absolute local path: drive-letter form `X:\...\name.exe` only.
    let bytes = raw.as_bytes();
    let is_drive_abs = bytes.len() > 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/');
    if !is_drive_abs {
        return Err(format!(
            "Chỉ chấp nhận đường dẫn tuyệt đối trên ổ đĩa cục bộ cho ứng dụng dạy học: '{program}'"
        ));
    }
    let file_name = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let app = find_teaching_app(file_name).ok_or_else(|| {
        format!("Tệp '{file_name}' không nằm trong danh sách ứng dụng dạy học được phép mở từ xa.")
    })?;
    if !file_name.eq_ignore_ascii_case(app.exe_name) {
        return Err(format!(
            "Tệp '{file_name}' không khớp ứng dụng dạy học đã biết."
        ));
    }
    // Tên exe đúng chưa đủ: một tệp độc đổi tên thành WINWORD.EXE nằm ở
    // Desktop/Downloads/Temp không được chạy. Đường dẫn tường minh chỉ
    // được chấp nhận khi resolve_launch_path đối chiếu khớp đúng vị trí
    // cài đặt allowlist; ở đây chặn sớm các thư mục học sinh thả tệp.
    let normalized = raw.replace('/', "\\").to_ascii_lowercase();
    for drop_dir in ["\\desktop\\", "\\downloads\\", "\\appdata\\local\\temp\\", "\\temp\\", "\\documents\\"] {
        if normalized.contains(drop_dir) {
            return Err(format!(
                "Từ chối chạy ứng dụng từ thư mục thả tệp của học sinh: '{program}' (chỉ chạy bản cài đặt ở vị trí hệ thống/allowlist)"
            ));
        }
    }
    reject_python_inline_code(app.exe_name, &clean_args)?;
    Ok(LaunchSpec {
        exe_name: app.exe_name.to_string(),
        explicit_path: Some(PathBuf::from(raw)),
        args: clean_args,
        maximize,
    })
}

/// Expand `%VAR%` references from the process environment; `None` if a variable
/// is unset (candidate path then cannot exist).
pub fn expand_env_vars(template: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after.find('%')?;
        let var = &after[..end];
        if var.is_empty() {
            return None;
        }
        out.push_str(&std::env::var(var).ok()?);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// Resolve a validated launch spec to an existing absolute executable path
/// at a known install location only (no PATH scan, no renamed exe).
pub fn resolve_launch_path(spec: &LaunchSpec) -> Result<PathBuf, String> {
    let app = find_teaching_app(&spec.exe_name)
        .ok_or_else(|| format!("Ứng dụng '{}' không nằm trong danh sách cho phép.", spec.exe_name))?;
    // Chỉ các vị trí cài đặt allowlist thật mới được chạy. Không còn
    // fallback quét PATH (thư mục trong PATH có thể do học sinh kiểm
    // soát) và đường dẫn tường minh phải khớp đúng một vị trí cài đặt
    // allowlist sau khi mở rộng biến môi trường — exe đổi tên ở bất kỳ
    // đâu khác đều bị từ chối dù tên khớp.
    let normalize = |path: &Path| {
        path.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase()
    };
    let candidates: Vec<PathBuf> = app
        .candidate_paths
        .iter()
        .filter_map(|template| expand_env_vars(template).map(PathBuf::from))
        .collect();
    if let Some(path) = &spec.explicit_path {
        let wanted = normalize(path);
        let matched = candidates.iter().find(|c| normalize(c) == wanted);
        match matched {
            Some(candidate) if candidate.is_file() => {
                if let Ok(meta) = fs::symlink_metadata(candidate) {
                    if is_link_or_reparse(&meta) {
                        return Err(format!(
                            "Từ chối chạy ứng dụng qua liên kết/junction: {}",
                            candidate.display()
                        ));
                    }
                }
                return Ok(candidate.clone());
            }
            Some(candidate) => {
                return Err(format!(
                    "Không tìm thấy ứng dụng tại đường dẫn đã chỉ định: {}",
                    candidate.display()
                ));
            }
            None => {
                return Err(format!(
                    "Từ chối chạy '{}': không phải vị trí cài đặt hệ thống/allowlist của {} (exe đổi tên ngoài vị trí cài đặt không được chạy)",
                    path.display(),
                    app.exe_name
                ));
            }
        }
    }
    for candidate in candidates {
        if candidate.is_file() {
            if let Ok(meta) = fs::symlink_metadata(&candidate) {
                if is_link_or_reparse(&meta) {
                    continue;
                }
            }
            return Ok(candidate);
        }
    }
    Err(format!(
        "Không tìm thấy '{}' trên máy học sinh (chưa cài đặt hoặc cài ở vị trí lạ).",
        spec.exe_name
    ))
}

/// Build the argv for a validated launch (no shell). First element is the
/// explicit absolute path when given, otherwise the allowlisted exe name;
/// real execution resolves it via [`resolve_launch_path`] first.
pub fn build_launch_app_command(
    program: &str,
    args: &[String],
    maximize: bool,
) -> Result<Vec<String>, String> {
    let spec = validate_launch_request(program, args, maximize)?;
    let mut cmd = vec![match &spec.explicit_path {
        Some(path) => path.to_string_lossy().into_owned(),
        None => spec.exe_name.clone(),
    }];
    cmd.extend(spec.args.iter().cloned());
    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_test_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("qlpm_test_{tag}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn clear_desktop_preserves_shortcuts_and_archives_student_files() {
        let root = temp_test_dir("clear_desktop");
        let desktop = root.join("Desktop");
        let archive = root.join("Archive");
        fs::create_dir_all(&desktop).unwrap();

        fs::write(desktop.join("Word.lnk"), b"shortcut").unwrap();
        fs::write(desktop.join("BaiTap"), b"protected").unwrap();
        fs::write(desktop.join("game_tai_ve.exe"), b"junk").unwrap();
        fs::write(desktop.join("nhap_linh_tinh.txt"), b"junk2").unwrap();

        let report = clear_desktop(&desktop, &archive, &ClearDesktopOptions::default()).unwrap();
        assert_eq!(report.cleaned_count, 2);
        assert_eq!(report.preserved_count, 2);
        assert!(desktop.join("Word.lnk").exists());
        assert!(desktop.join("BaiTap").exists());
        assert!(!desktop.join("game_tai_ve.exe").exists());
        assert!(archive.join("game_tai_ve.exe").exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn send_and_collect_files_enforce_path_guard_and_size_cap() {
        let root = temp_test_dir("files");
        assert!(safe_join_filename(&root, "../evil.exe").is_err());

        let saved = receive_teacher_file(&root, "De_Le_Tin7.docx", b"hello-exam").unwrap();
        assert!(saved.exists());
        receive_teacher_file(&root, "big_video.bin", &vec![0u8; 2048]).unwrap();

        let col = collect_student_files(&root, 100).unwrap();
        assert_eq!(col.files.len(), 1);
        assert!(col.truncated_by_500mb_cap);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn receive_teacher_file_blocks_traversal_and_symlink_escape() {
        let root = temp_test_dir("receive_guard");
        let baitap = root.join("BaiTap");
        let nested = baitap.join("BaiTapTin7").join("HinhAnh");
        // Thư mục con lồng nhau hợp lệ (gửi cả thư mục) được tạo và lưu.
        ensure_dir_under(&baitap, &nested).unwrap();
        let saved = receive_teacher_file(&nested, "Hinh1.png", b"png").unwrap();
        assert_eq!(fs::read(&saved).unwrap(), b"png");

        for bad in ["../evil.exe", "ThuMucCon/evil.exe", "ThuMucCon\\evil.exe", "..", "CON.txt"] {
            assert!(receive_teacher_file(&baitap, bad, b"x").is_err(), "{bad}");
        }

        #[cfg(unix)]
        {
            // Junction/symlink trong BaiTap trỏ ra ngoài: ensure_dir_under
            // phải chặn, không ghi theo liên kết.
            let outside = root.join("outside");
            fs::create_dir_all(&outside).unwrap();
            std::os::unix::fs::symlink(&outside, baitap.join("lien-ket")).unwrap();
            assert!(ensure_dir_under(&baitap, &baitap.join("lien-ket")).is_err());
            assert!(ensure_dir_under(&baitap, &baitap.join("lien-ket").join("con")).is_err());

            // Symlink trùng tên tệp đích bị gỡ, ghi thành tệp thường.
            let victim = root.join("victim.txt");
            fs::write(&victim, b"original").unwrap();
            std::os::unix::fs::symlink(&victim, baitap.join("De.txt")).unwrap();
            receive_teacher_file(&baitap, "De.txt", b"new").unwrap();
            assert_eq!(fs::read(&victim).unwrap(), b"original");
            assert_eq!(fs::read(baitap.join("De.txt")).unwrap(), b"new");
            assert!(!fs::symlink_metadata(baitap.join("De.txt"))
                .unwrap()
                .file_type()
                .is_symlink());
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn delete_collected_files_only_deletes_listed_files_and_blocks_traversal() {
        let root = temp_test_dir("delete_collected");
        let nopbai = root.join("NopBai");
        fs::create_dir_all(nopbai.join("Nhom1")).unwrap();
        fs::write(nopbai.join("BaiLam.docx"), b"bai").unwrap();
        fs::write(nopbai.join("Nhom1").join("Bai2.py"), b"code").unwrap();
        fs::write(nopbai.join("ChuaThu.txt"), b"giu lai").unwrap();
        fs::write(root.join("ngoai.txt"), b"ngoai nopbai").unwrap();

        let check = |data: &[u8]| (data.len() as u64, hex_encode(&sha256(data)));
        let report = delete_collected_files(
            &nopbai,
            &[
                "BaiLam.docx".to_string(),
                "Nhom1/Bai2.py".to_string(),
                "../ngoai.txt".to_string(),
                "/etc/passwd".to_string(),
                "Nhom1".to_string(),
                "KhongCo.txt".to_string(),
            ],
            &[
                check(b"bai"),
                check(b"code"),
                check(b"ngoai nopbai"),
                check(b""),
                check(b""),
                check(b""),
            ],
        );
        assert_eq!(report.deleted, vec!["BaiLam.docx", "Nhom1/Bai2.py"]);
        assert_eq!(report.failed.len(), 4, "{:?}", report.failed);
        assert!(!nopbai.join("BaiLam.docx").exists());
        assert!(!nopbai.join("Nhom1").join("Bai2.py").exists());
        // Tệp chưa thu, thư mục và tệp ngoài NopBai giữ nguyên.
        assert!(nopbai.join("ChuaThu.txt").exists());
        assert!(nopbai.join("Nhom1").is_dir());
        assert!(root.join("ngoai.txt").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn delete_collected_refuses_changed_files_and_missing_checks() {
        let root = temp_test_dir("delete_hash");
        let nopbai = root.join("NopBai");
        fs::create_dir_all(&nopbai).unwrap();
        fs::write(nopbai.join("SuaSau.txt"), b"ban moi dai hon").unwrap();
        fs::write(nopbai.join("CungSize.txt"), b"XXXX").unwrap();
        let check = |data: &[u8]| (data.len() as u64, hex_encode(&sha256(data)));
        // Size lệch và cùng size nhưng hash lệch: giữ cả hai.
        let report = delete_collected_files(
            &nopbai,
            &["SuaSau.txt".to_string(), "CungSize.txt".to_string()],
            &[check(b"ban cu"), check(b"YYYY")],
        );
        assert!(report.deleted.is_empty(), "{report:?}");
        assert_eq!(report.failed.len(), 2);
        assert!(nopbai.join("SuaSau.txt").exists());
        assert!(nopbai.join("CungSize.txt").exists());
        // Thiếu checks (gói cũ): không xóa gì.
        let report = delete_collected_files(&nopbai, &["CungSize.txt".to_string()], &[]);
        assert!(report.deleted.is_empty());
        assert!(nopbai.join("CungSize.txt").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn collect_and_delete_never_follow_symlinked_subdirs() {
        let root = temp_test_dir("link_subdir");
        let nopbai = root.join("NopBai");
        let outside = root.join("ngoai");
        fs::create_dir_all(&nopbai).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("bi_mat.txt"), b"ngoai").unwrap();
        fs::write(nopbai.join("bai.txt"), b"bai").unwrap();
        std::os::unix::fs::symlink(&outside, nopbai.join("Nhom1")).unwrap();

        let col = collect_student_files(&nopbai, 1_000_000).unwrap();
        assert_eq!(col.files.len(), 1, "chỉ thu tệp thật trong NopBai: {:?}", col.files);
        assert_eq!(col.skipped_link_count, 1);

        let check = |data: &[u8]| (data.len() as u64, hex_encode(&sha256(data)));
        let report = delete_collected_files(
            &nopbai,
            &["Nhom1/bi_mat.txt".to_string()],
            &[check(b"ngoai")],
        );
        assert!(report.deleted.is_empty(), "{report:?}");
        assert!(outside.join("bi_mat.txt").exists(), "không xóa tệp ngoài qua junction/symlink trung gian");
        // ensure_dir_under không tạo thư mục ở đích của liên kết trung gian.
        assert!(ensure_dir_under(&nopbai, &nopbai.join("Nhom1").join("con")).is_err());
        assert!(!outside.join("con").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn launch_app_rejects_python_inline_code_and_renamed_exe_paths() {
        assert!(build_launch_app_command("python", &["-c".into(), "print(1)".into()], false).is_err());
        assert!(build_launch_app_command("pythonw.exe", &["-Ic".into(), "print(1)".into()], false).is_err());
        assert!(build_launch_app_command("python", &["-m".into(), "idlelib".into()], false).is_ok());
        // Exe đổi tên ở Desktop: chặn ngay khi validate.
        assert!(validate_launch_request(
            r"C:\Users\hocsinh\Desktop\WINWORD.EXE",
            &[],
            false
        )
        .is_err());
        // Đường dẫn tường minh ngoài vị trí cài đặt allowlist: resolve từ chối
        // dù tên exe khớp.
        let spec = validate_launch_request(r"D:\PhanMem\WINWORD.EXE", &[], false).unwrap();
        assert!(resolve_launch_path(&spec).is_err());
    }

    #[test]
    fn power_and_close_app_commands_are_exact() {
        let cmd = build_power_command(&PowerAction::Shutdown {
            delay_secs: 10,
            reason: "Giáo viên tắt máy cuối giờ".to_string(),
        });
        assert_eq!(cmd[0], "shutdown.exe");
        assert!(cmd.contains(&"/s".to_string()));
        assert!(cmd.contains(&"10".to_string()));

        let kill = build_close_app_command("WINWORD.EXE", true).unwrap();
        // No /T: never kill the whole process tree by default (C7/C8).
        assert_eq!(kill, vec!["taskkill.exe", "/F", "/IM", "WINWORD.EXE"]);
    }

    #[test]
    fn close_all_student_apps_never_kills_maytram_or_windows_core() {
        let running = vec![
            "MayTram.exe".into(),
            "explorer.exe".into(),
            "lsass.exe".into(),
            "UnikeyNT.exe".into(),
            "browser.exe".into(),
            "chrome.exe".into(),
            "WINWORD.EXE".into(),
            "RobloxPlayerBeta.exe".into(),
            "browser.exe".into(), // duplicate process instance
        ];
        let plan = plan_close_all_student_apps(&running, &[], true);
        assert_eq!(
            plan.processes_to_close,
            vec!["browser.exe", "chrome.exe", "WINWORD.EXE", "RobloxPlayerBeta.exe"]
        );
        assert!(plan.preserved_processes.iter().any(|p| p == "MayTram.exe"));
        assert!(plan.preserved_processes.iter().any(|p| p == "explorer.exe"));
        assert_eq!(plan.commands.len(), 4);
    }

    #[test]
    fn launch_app_resolves_classroom_aliases_and_rejects_empty() {
        // No cmd /C start anywhere: argv is the allowlisted exe + filtered args.
        let cmd = build_launch_app_command("word", &["D:\\BaiTap\\De1.docx".into()], true).unwrap();
        assert_eq!(cmd, vec!["WINWORD.EXE", "D:\\BaiTap\\De1.docx"]);

        let py = build_launch_app_command("python", &["-m".into(), "idlelib".into()], false).unwrap();
        assert_eq!(py, vec!["pythonw.exe", "-m", "idlelib"]);

        assert!(build_launch_app_command("   ", &[], false).is_err());
    }

    #[test]
    fn launch_app_allowlist_rejects_injection_and_unknown_programs() {
        for bad in [
            "calc.exe&shutdown.exe",
            "word&calc",
            "https://example.com/evil.exe",
            "\\\\server\\share\\WINWORD.EXE",
            "C:\\Windows\\System32\\cmd.exe",
            "C:\\Temp\\evil.bat",
            "C:\\Temp\\evil.ps1",
            "setup.msi",
            "robloxplayerbeta.exe",
            "..\\WINWORD.EXE",
            "WINWORD.EXE /c calc",
            "mshta.exe",
            "rundll32.exe",
        ] {
            assert!(
                validate_launch_request(bad, &[], false).is_err(),
                "must reject launch program: {bad}"
            );
        }
        // Dangerous arguments are rejected even for an allowlisted app.
        for bad_arg in ["a&b", "x|y", "https://evil.example", "\\\\srv\\share", "%PATH%", "a;b"] {
            assert!(
                validate_launch_request("word", &[bad_arg.into()], false).is_err(),
                "must reject launch arg: {bad_arg}"
            );
        }
        // Known alias / exe / absolute allowlisted path pass validation.
        assert!(validate_launch_request("scratch", &[], true).is_ok());
        assert!(validate_launch_request("POWERPNT.EXE", &[], false).is_ok());
        let spec = validate_launch_request(
            "C:\\Program Files\\Microsoft Office\\root\\Office16\\WINWORD.EXE",
            &["D:\\BaiTap\\De1.docx".into()],
            false,
        )
        .unwrap();
        assert_eq!(spec.exe_name, "WINWORD.EXE");
        assert!(spec.explicit_path.is_some());
        // Resolving a nonexistent explicit path fails honestly.
        assert!(resolve_launch_path(&spec).is_err());
    }

    #[test]
    fn close_app_validation_blocks_wildcards_paths_and_protected() {
        assert_eq!(
            validate_process_image_name("Scratch 3.exe").unwrap(),
            "Scratch 3.exe"
        );
        for bad in [
            "*.exe",
            "win*.exe",
            "C:\\Windows\\WINWORD.EXE",
            "winword",
            "winword.exe /F",
            "MayTram.exe",
            "lsass.exe",
            "explorer.exe",
            "svchost.exe",
            "",
            ".exe",
            "a|b.exe",
        ] {
            assert!(
                validate_process_image_name(bad).is_err(),
                "must reject close target: {bad}"
            );
            assert!(build_close_app_command(bad, true).is_err());
        }
    }
}
