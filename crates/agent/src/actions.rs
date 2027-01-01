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
    /// File khóa Office/LibreOffice (`~$...`, `.~lock...#`) đã bỏ qua:
    /// không thu, không tính là bài làm/lỗi thu; chỉ để cảnh báo ứng
    /// dụng có thể còn đang mở file chính.
    pub lock_files: Vec<String>,
}

/// File khóa đi kèm file chính trong cùng thư mục, nếu có (so khớp
/// không phân biệt hoa/thường như hệ tệp Windows). Không đọc được thư
/// mục để kiểm tra thì coi như chưa chắc chắn và giữ file chính
/// (fail-closed), trả lí do thay vì tên file khóa.
pub fn office_lock_sibling(target: &Path, relative: &str) -> Option<String> {
    let wanted: Vec<String> = crate::net_client::files::office_lock_file_names_for(relative)
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();
    let Some(parent) = target.parent() else {
        return Some("không xác định được thư mục chứa file".to_string());
    };
    match fs::read_dir(parent) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if wanted.contains(&name.to_ascii_lowercase()) {
                    return Some(name);
                }
            }
            None
        }
        Err(e) => Some(format!("không kiểm tra được file khóa đi kèm: {e}")),
    }
}

/// Reparse tag nguy hiểm: junction (`IO_REPARSE_TAG_MOUNT_POINT`),
/// symlink (`IO_REPARSE_TAG_SYMLINK`) và mọi tag lạ (fail-closed) có thể
/// trỏ ra ngoài thư mục cho phép. Tag trong suốt/không đổi đích thì cho
/// qua, nếu không OneDrive Files On-Demand và MSIX alias bị chặn oan:
/// - `IO_REPARSE_TAG_CLOUD*` (0x9000001A, biến thể 1..F ở bit 12..15):
///   placeholder OneDrive, đọc/ghi vẫn đúng tệp đó (có thể hydrate).
/// - `IO_REPARSE_TAG_APPEXECLINK` (0x8000001B): alias ứng dụng MSIX.
/// - `IO_REPARSE_TAG_WOF` (0x80000017): nén hệ thống Windows Overlay
///   Filter, trong suốt với ứng dụng.
/// - `IO_REPARSE_TAG_DEDUP` (0x80000013) / `IO_REPARSE_TAG_SIS`
///   (0x80000007): khử trùng lặp phía máy chủ, nội dung vẫn là tệp đó.
pub fn reparse_tag_is_dangerous(tag: u32) -> bool {
    const IO_REPARSE_TAG_WOF: u32 = 0x8000_0017;
    const IO_REPARSE_TAG_DEDUP: u32 = 0x8000_0013;
    const IO_REPARSE_TAG_SIS: u32 = 0x8000_0007;
    const IO_REPARSE_TAG_APPEXECLINK: u32 = 0x8000_001B;
    const IO_REPARSE_TAG_CLOUD: u32 = 0x9000_001A;
    // Biến thể cloud 1..F nằm ở nibble bit 12..15 của tag.
    if tag & !0x0000_F000 == IO_REPARSE_TAG_CLOUD {
        return false;
    }
    !matches!(
        tag,
        IO_REPARSE_TAG_WOF | IO_REPARSE_TAG_DEDUP | IO_REPARSE_TAG_SIS | IO_REPARSE_TAG_APPEXECLINK
    )
}

/// Bỏ dấu gạch chéo cuối trước `FindFirstFileW`: đường dẫn thư mục dạng
/// `...\Nhom1\` làm API trả lỗi/đích của junction thay vì chính liên
/// kết, khiến tag không đọc được. Giữ nguyên gốc ổ đĩa (`C:\`,
/// `\\?\C:\`) và tiền tố UNC.
pub fn trim_trailing_separators_wide(wide: &[u16]) -> &[u16] {
    let mut end = wide.len();
    while end > 1 && matches!(wide[end - 1], 0x5C | 0x2F) {
        // Gốc ổ đĩa `C:\` (3) và `\\?\C:\` (7) phải giữ dấu gạch.
        if end == 3 && wide[1] == b':' as u16 {
            break;
        }
        if end == 7
            && wide[..4] == [b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16]
            && wide[5] == b':' as u16
        {
            break;
        }
        // Tiền tố UNC `\\` đứng một mình.
        if end == 2 && wide[0] == b'\\' as u16 {
            break;
        }
        end -= 1;
    }
    &wide[..end]
}

/// Dựng đường dẫn wide cho `FindFirstFileW`: bỏ gạch cuối, và khi
/// đường dẫn tuyệt đối dài hơn 240 ký tự thì ghép tiền tố verbatim
/// `\\?\` (UNC: `\\?\UNC\`) để vượt MAX_PATH. Đường dẫn verbatim
/// không chấp nhận dấu `/` (Windows không chuẩn hóa nữa) nên mọi
/// `/` phải đổi thành `\` khi ghép tiền tố — trước đây giữ nguyên
/// `/` làm `FindFirstFileW` thất bại và tệp dài bị coi là liên kết
/// nguy hiểm oan (fail-closed). Đường dẫn tương đối dài không ghép
/// được tiền tố verbatim nên giữ nguyên.
pub fn verbatim_wide_path(raw: &[u16]) -> Vec<u16> {
    let raw = trim_trailing_separators_wide(raw);
    let backslash = b'\\' as u16;
    let slash = b'/' as u16;
    let is_sep = |c: u16| c == backslash || c == slash;
    let is_verbatim = raw.len() >= 3 && is_sep(raw[0]) && is_sep(raw[1]) && raw[2] == b'?' as u16;
    let is_device = raw.len() >= 4
        && is_sep(raw[0])
        && is_sep(raw[1])
        && raw[2] == b'.' as u16
        && is_sep(raw[3]);
    let is_unc = raw.len() >= 2 && is_sep(raw[0]) && is_sep(raw[1]) && !is_verbatim && !is_device;
    let is_drive_absolute = raw.len() >= 3
        && raw[0] < 128
        && (raw[0] as u8).is_ascii_alphabetic()
        && raw[1] == b':' as u16
        && is_sep(raw[2]);
    let mut wide: Vec<u16> = Vec::with_capacity(raw.len() + 8);
    if raw.len() > 240 && !is_verbatim && !is_device && (is_unc || is_drive_absolute) {
        if is_unc {
            wide.extend(r"\\?\UNC\".encode_utf16());
            wide.extend(
                raw[2..]
                    .iter()
                    .map(|c| if *c == slash { backslash } else { *c }),
            );
        } else {
            wide.extend(r"\\?\".encode_utf16());
            wide.extend(raw.iter().map(|c| if *c == slash { backslash } else { *c }));
        }
    } else if is_verbatim || is_device {
        // Đã verbatim/device sẵn mà còn `/` thì cũng đổi, nếu không API
        // từ chối đường dẫn (và không bao giờ ghép nhầm thành \\?\UNC\.\).
        wide.extend(raw.iter().map(|c| if *c == slash { backslash } else { *c }));
    } else {
        wide.extend_from_slice(raw);
    }
    wide
}

/// Đọc reparse tag của `path` qua `FindFirstFileW`
/// (`WIN32_FIND_DATAW.dwReserved0` chứa tag khi có
/// FILE_ATTRIBUTE_REPARSE_POINT). `None` khi không đọc được.
#[cfg(windows)]
fn reparse_tag_of(path: &Path) -> Option<u32> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    #[repr(C)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    #[repr(C)]
    struct FindDataW {
        file_attributes: u32,
        creation_time: FileTime,
        last_access_time: FileTime,
        last_write_time: FileTime,
        file_size_high: u32,
        file_size_low: u32,
        reserved0: u32, // reparse tag khi là reparse point
        reserved1: u32,
        file_name: [u16; 260],
        alternate_file_name: [u16; 14],
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn FindFirstFileW(name: *const u16, data: *mut FindDataW) -> *mut c_void;
        fn FindClose(handle: *mut c_void) -> i32;
    }
    // Đường dẫn dài hơn MAX_PATH cần tiền tố \\?\ kèm đổi `/`
    // thành `\` (xem verbatim_wide_path).
    let raw_owned: Vec<u16> = path.as_os_str().encode_wide().collect();
    let mut wide = verbatim_wide_path(&raw_owned);
    wide.push(0);
    unsafe {
        let mut data: FindDataW = std::mem::zeroed();
        let handle = FindFirstFileW(wide.as_ptr(), &mut data);
        if handle.is_null() || handle as isize == -1 {
            return None;
        }
        let tag = data.reserved0;
        FindClose(handle);
        Some(tag)
    }
}

/// True khi `path` là liên kết nguy hiểm phải chặn: symlink, junction
/// hoặc reparse point có tag lạ/nguy hiểm. Reparse trong suốt (OneDrive
/// cloud placeholder, MSIX appexec alias, WOF...) trả `false` để gửi/thu
/// bài qua thư mục OneDrive không bị chặn oan. Không đọc được tag thì
/// fail-closed (coi là nguy hiểm). `meta` phải từ `symlink_metadata`.
pub fn is_dangerous_link(path: &Path, meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT = 0x400: quyết định theo tag,
        // không theo is_symlink (std có thể báo cả cloud placeholder
        // là symlink tùy phiên bản, và junction có thể không báo).
        if meta.file_attributes() & 0x400 != 0 {
            return match reparse_tag_of(path) {
                Some(tag) => reparse_tag_is_dangerous(tag),
                None => true,
            };
        }
        return meta.file_type().is_symlink();
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        meta.file_type().is_symlink()
    }
}

/// `meta` là thư mục, kể cả thư mục reparse trong suốt (OneDrive
/// cloud): xét bit FILE_ATTRIBUTE_DIRECTORY trực tiếp thay vì
/// `is_dir()` có thể trả false cho reparse point.
pub fn metadata_is_dir(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        return meta.file_attributes() & 0x10 != 0;
    }
    #[cfg(not(windows))]
    {
        meta.is_dir()
    }
}

/// `meta` là tệp (không phải thư mục), kể cả tệp cloud/WOF/appexec.
pub fn metadata_is_file(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        return meta.file_attributes() & 0x10 == 0;
    }
    #[cfg(not(windows))]
    {
        meta.is_file()
    }
}

/// Bản bảo thủ khi không có đường dẫn để đọc tag: mọi reparse point đều
/// bị coi là liên kết. Ưu tiên [`is_dangerous_link`] khi có `path`.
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

/// Thư mục bài thi thực hành do QLPM-AI tạo trên Desktop
/// (`ThiThucHanh_<Lớp>_<mã ca>`). So khớp tiền tố không phân biệt
/// hoa/thường như hệ tệp Windows.
pub fn is_practical_exam_folder_name(name: &str) -> bool {
    // Không cắt `name` theo byte: tên tiếng Việt có ký tự nhiều byte,
    // cắt giữa ký tự sẽ panic. So khớp trên lát byte an toàn.
    name.as_bytes()
        .get(.."ThiThucHanh_".len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"ThiThucHanh_"))
}

/// Safely clean a student Desktop directory:
/// - Preserves `.lnk` teaching shortcuts when `preserve_shortcuts` is true
/// - Preserves explicitly protected names (`desktop.ini`, `BaiTap`, `NopBai`, etc.)
/// - Always preserves practical-exam folders (`ThiThucHanh_*`), even
///   after the exam session has ended and work has not been fully
///   collected yet; this guard lives on the student agent so no
///   teacher-side option can accidentally move uncollected work.
/// - Archives removed items into `archive_root` when `archive_first` is true, or deletes permanently.
pub fn clear_desktop(
    desktop_dir: &Path,
    archive_root: &Path,
    opts: &ClearDesktopOptions,
) -> Result<ClearDesktopReport, String> {
    if !desktop_dir.exists() {
        return Err(format!(
            "Không tìm thấy thư mục Desktop: {}",
            desktop_dir.display()
        ));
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

        // Thư mục thi thực hành luôn được giữ nguyên tại chỗ, kể cả
        // sau khi ca đã kết thúc mà bài chưa thu đủ. Chỉ giữ thư mục
        // (kể cả thư mục reparse trong suốt như OneDrive); tệp thường
        // mang tiền tố này vẫn dọn như tệp rác. Không đọc được siêu
        // dữ liệu thì giữ lại theo hướng an toàn, không dời/xóa khi
        // chưa chắc chắn đó không phải thư mục bài thi.
        let entry_meta = fs::symlink_metadata(&path).ok();
        if is_practical_exam_folder_name(&name)
            && entry_meta.as_ref().is_none_or(|meta| metadata_is_dir(meta))
        {
            preserved_count += 1;
            continue;
        }

        // Symlink/junction trên Desktop: chỉ gỡ chính liên kết, tuyệt
        // đối không sao chép/xóa đệ quy theo đích (đích có thể nằm
        // ngoài Desktop). Reparse trong suốt (OneDrive/WOF) xử lý như
        // tệp/thư mục thường ở nhánh dưới.
        if entry_meta
            .as_ref()
            .is_some_and(|meta| is_dangerous_link(&path, meta))
        {
            if fs::remove_file(&path).is_err() {
                fs::remove_dir(&path)
                    .map_err(|e| format!("Không gỡ được liên kết '{}': {e}", path.display()))?;
            }
            cleaned_items.push(name);
            continue;
        }
        let entry_is_dir = entry_meta
            .as_ref()
            .is_some_and(|meta| metadata_is_dir(meta));

        if opts.archive_first {
            if archive_created.is_none() {
                fs::create_dir_all(archive_root)
                    .map_err(|e| format!("Không tạo được thư mục lưu tạm Desktop: {e}"))?;
                archive_created = Some(archive_root.to_path_buf());
            }
            let dest = unique_archive_dest(archive_root, &name);
            if fs::rename(&path, &dest).is_err() {
                if entry_is_dir {
                    copy_dir_all(&path, &dest).map_err(|e| {
                        format!(
                            "Không sao chép được thư mục '{}' vào lưu tạm: {e}",
                            path.display()
                        )
                    })?;
                    fs::remove_dir_all(&path).map_err(|e| {
                        format!("Không dọn được thư mục gốc '{}': {e}", path.display())
                    })?;
                } else {
                    fs::copy(&path, &dest).map_err(|e| {
                        format!(
                            "Không sao chép được tệp '{}' vào lưu tạm: {e}",
                            path.display()
                        )
                    })?;
                    fs::remove_file(&path)
                        .map_err(|e| format!("Không dọn được tệp gốc '{}': {e}", path.display()))?;
                }
            }
        } else if entry_is_dir {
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
        let src_path = entry.path();
        // Không đi theo symlink/junction lồng trong thư mục lưu tạm:
        // đích ngoài Desktop không bị sao chép vào archive (và bước
        // xóa gốc sau đó chỉ xóa cây thật trong Desktop).
        let meta = fs::symlink_metadata(&src_path)?;
        if is_dangerous_link(&src_path, &meta) {
            continue;
        }
        let dst_path = dst.join(entry.file_name());
        if metadata_is_dir(&meta) {
            copy_dir_all(&src_path, &dst_path)?;
        } else if metadata_is_file(&meta) {
            fs::copy(&src_path, dst_path)?;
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
        _ => Err(format!(
            "Tên tệp không an toàn (chặn path traversal): '{filename}'"
        )),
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
        if is_dangerous_link(root, &meta) {
            return Err(format!(
                "Thư mục gốc '{}' là liên kết/junction nên không lưu tệp qua đó",
                root.display()
            ));
        }
        if !metadata_is_dir(&meta) {
            return Err(format!(
                "Thư mục gốc '{}' không phải thư mục",
                root.display()
            ));
        }
    }
    fs::create_dir_all(root)
        .map_err(|e| format!("Không tạo được thư mục '{}': {e}", root.display()))?;
    if let Ok(meta) = fs::symlink_metadata(root) {
        if is_dangerous_link(root, &meta) {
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
    // dest_subdir hoa/thường khác gốc ("baitap/BaiTapTin7" so với gốc
    // "Desktop\BaiTap") vẫn là cùng thư mục trên Windows: khớp tiền tố
    // không phân biệt hoa/thường để tạo đúng cấp con trong gốc thay vì
    // rơi vào nhánh canonical (thư mục chưa tồn tại thì bị từ chối oan).
    let rel = match dest_dir
        .strip_prefix(root)
        .map(|rel| rel.to_path_buf())
        .ok()
        .or_else(|| relative_under_case_insensitive(root, dest_dir))
    {
        Some(rel) => rel,
        None => {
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
                if is_dangerous_link(&cur, &meta) {
                    return Err(format!(
                        "Thư mục đích '{}' đi qua liên kết/junction '{}' nên không lưu tệp",
                        dest_dir.display(),
                        cur.display()
                    ));
                }
                if !metadata_is_dir(&meta) {
                    return Err(format!(
                        "Đường dẫn '{}' đã tồn tại nhưng không phải thư mục",
                        cur.display()
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&cur)
                    .map_err(|e| format!("Không tạo được thư mục đích '{}': {e}", cur.display()))?;
            }
            Err(e) => {
                return Err(format!(
                    "Không kiểm tra được thư mục đích '{}': {e}",
                    cur.display()
                ));
            }
        }
    }
    // Canonical của `cur` (đã tạo từng cấp trong gốc), không phải của
    // dest_dir chữ: hai đường dẫn có thể khác hoa/thường.
    let canon_dest = fs::canonicalize(&cur).map_err(|e| {
        format!(
            "Không xác định được thư mục đích '{}': {e}",
            dest_dir.display()
        )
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

/// Phần tương đối của `dest` dưới `root` khi khớp từng thành phần không
/// phân biệt hoa/thường (hệ tệp Windows). `None` khi không nằm dưới gốc.
fn relative_under_case_insensitive(root: &Path, dest: &Path) -> Option<PathBuf> {
    let root_comps: Vec<Component> = root.components().collect();
    let dest_comps: Vec<Component> = dest.components().collect();
    if dest_comps.len() < root_comps.len() {
        return None;
    }
    for (want, got) in root_comps.iter().zip(dest_comps.iter()) {
        let want = want.as_os_str().to_string_lossy().to_lowercase();
        let got = got.as_os_str().to_string_lossy().to_lowercase();
        if want != got {
            return None;
        }
    }
    let mut rel = PathBuf::new();
    for comp in &dest_comps[root_comps.len()..] {
        rel.push(comp.as_os_str());
    }
    Some(rel)
}

/// Receive a file sent by the Teacher into `dest_dir` (auto-creates directory).
/// A pre-planted symlink at the target path is removed first so the write
/// can never follow it outside `dest_dir`.
pub fn receive_teacher_file(
    dest_dir: &Path,
    filename: &str,
    data: &[u8],
) -> Result<PathBuf, String> {
    if let Ok(meta) = fs::symlink_metadata(dest_dir) {
        if is_dangerous_link(dest_dir, &meta) {
            return Err(format!(
                "Thư mục đích '{}' là liên kết/junction nên không lưu tệp qua đó",
                dest_dir.display()
            ));
        }
    }
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Không tạo được thư mục đích '{}': {e}", dest_dir.display()))?;
    let target = safe_join_filename(dest_dir, filename)?;
    // Ghi qua handle mở không đi theo liên kết và chỉ cắt/ghi sau khi
    // kiểm chứng handle là tệp thường: học sinh tráo đích thành
    // symlink/junction giữa lúc kiểm tra và lúc ghi (TOCTOU) thì mở
    // handle chạm chính liên kết và bị từ chối, không ghi ra ngoài.
    for _attempt in 0..3 {
        let existing = fs::symlink_metadata(&target).ok();
        if let Some(meta) = &existing {
            if is_dangerous_link(&target, meta) {
                // Junctions to directories need remove_dir on Windows.
                if fs::remove_file(&target).is_err() {
                    fs::remove_dir(&target).map_err(|e| {
                        format!(
                            "Không gỡ được liên kết cũ tại '{}' để lưu tệp an toàn: {e}",
                            target.display()
                        )
                    })?;
                }
                continue;
            }
            if metadata_is_dir(&meta) {
                return Err(format!(
                    "Đã có thư mục trùng tên tệp '{}' nên không lưu đè được",
                    target.display()
                ));
            }
        }
        match open_target_for_write(&target, existing.is_some()) {
            Ok(mut file) => {
                use std::io::Write;
                file.set_len(0)
                    .and_then(|()| file.write_all(data))
                    .map_err(|e| format!("Không lưu được tệp '{}': {e}", target.display()))?;
                return Ok(target);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(format!("Không lưu được tệp '{}': {e}", target.display()));
            }
        }
    }
    Err(format!(
        "Không lưu được tệp '{}': đích liên tục thay đổi trong lúc ghi",
        target.display()
    ))
}

/// Mở `target` để ghi đè mà không đi theo symlink/junction tráo vào
/// giữa chừng. Chưa tồn tại thì `create_new` (tráo liên kết vào sẽ
/// AlreadyExists thay vì bị đi theo). Đã tồn tại tệp thường/cloud/WOF
/// thì mở không cắt trước, kiểm chứng handle rồi mới để caller cắt.
fn open_target_for_write(target: &Path, exists: bool) -> std::io::Result<fs::File> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true);
    if !exists {
        opts.create_new(true);
    }
    // Không cắt tại lúc mở: nếu đích bị tráo thành liên kết trước khi
    // mở, handle có thể trỏ ra ngoài nhưng kiểm chứng ngay dưới đây
    // từ chối trước khi caller set_len/ghi, nên tệp ngoài không bị
    // sửa. Sau khi mở, set_len/ghi tác động lên đúng tệp của handle
    // dù đường dẫn bị tráo tiếp. Không dùng FILE_FLAG_OPEN_REPARSE_POINT
    // để tệp OneDrive cloud/WOF vẫn ghi qua bộ lọc bình thường.
    let file = opts.open(target)?;
    let meta = file.metadata()?;
    if !metadata_is_file(&meta) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "đích không phải tệp thường",
        ));
    }
    // Handle chạm reparse point nguy hiểm (liên kết tráo vào sau kiểm
    // tra) thì từ chối trước khi caller cắt/ghi.
    if let Ok(path_meta) = fs::symlink_metadata(target) {
        if is_dangerous_link(target, &path_meta) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "đích là liên kết/junction",
            ));
        }
    }
    Ok(file)
}

/// Recursively scan a student submission directory while strictly enforcing the 500 MB collection cap.
pub fn collect_student_files(
    source_dir: &Path,
    max_bytes: u64,
) -> Result<CollectFilesReport, String> {
    let limit = max_bytes.min(MAX_COLLECT_BYTES);
    match fs::symlink_metadata(source_dir) {
        Ok(meta) if is_dangerous_link(source_dir, &meta) => {
            return Err(format!(
                "Thư mục thu bài '{}' là liên kết/junction nên không thu qua đó",
                source_dir.display()
            ));
        }
        Ok(meta) if !metadata_is_dir(&meta) => {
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

    // Fail-closed: không canonicalize được gốc thì không thu gì cả,
    // thay vì thu theo đường dẫn chữ không chứng minh được nằm trong
    // thư mục cho phép.
    let canon_root = fs::canonicalize(source_dir).map_err(|e| {
        format!(
            "Không xác định được thư mục thu bài '{}' nên không thu (fail-closed): {e}",
            source_dir.display()
        )
    })?;

    let mut files = Vec::new();
    let mut total_bytes = 0u64;
    let mut truncated = false;
    let mut skipped_link_count = 0usize;
    let mut lock_files: Vec<String> = Vec::new();
    let mut stack = vec![source_dir.to_path_buf()];

    while let Some(dir) = stack.pop() {
        // Kiểm tra lại thư mục con sát lúc duyệt: bị tráo thành
        // junction sau khi phát hiện thì dừng thu (fail-closed), không
        // quét theo liên kết ra ngoài.
        match fs::symlink_metadata(&dir) {
            Ok(meta) if is_dangerous_link(&dir, &meta) || !metadata_is_dir(&meta) => {
                return Err(format!(
                    "Thư mục thu bài '{}' đã thay đổi thành liên kết/không còn là thư mục nên không thu (fail-closed)",
                    dir.display()
                ));
            }
            Ok(_) => {}
            Err(e) => {
                return Err(format!(
                    "Không kiểm tra được thư mục thu bài '{}' nên không thu (fail-closed): {e}",
                    dir.display()
                ));
            }
        }
        match fs::canonicalize(&dir) {
            Ok(canon_dir) if canon_dir.starts_with(&canon_root) => {}
            Ok(_) => {
                return Err(format!(
                    "Thư mục thu bài '{}' nằm ngoài thư mục gốc sau khi giải liên kết nên không thu (fail-closed)",
                    dir.display()
                ));
            }
            Err(e) => {
                return Err(format!(
                    "Không xác định được thư mục thu bài '{}' nên không thu (fail-closed): {e}",
                    dir.display()
                ));
            }
        }
        let entries = fs::read_dir(&dir)
            .map_err(|e| format!("Không đọc được thư mục '{}': {e}", dir.display()))?;
        for entry_res in entries {
            let entry = entry_res.map_err(|e| format!("Lỗi đọc mục trong thư mục thu bài: {e}"))?;
            let path = entry.path();
            // symlink_metadata: không đi theo liên kết ở bất kỳ cấp nào.
            // path.is_dir()/is_file() đi theo junction/symlink nên một
            // junction trong NopBai trỏ ra ngoài sẽ thu cả tệp ngoài.
            // Lỗi metadata là fail-closed: bỏ qua lặng lẽ sẽ làm bài
            // thu thiếu mà máy giáo viên tưởng đã đủ.
            let meta = fs::symlink_metadata(&path).map_err(|e| {
                format!(
                    "Không kiểm tra được mục '{}' trong thư mục thu bài nên không thu (fail-closed): {e}",
                    path.display()
                )
            })?;
            if is_dangerous_link(&path, &meta) {
                skipped_link_count += 1;
                continue;
            }
            if metadata_is_dir(&meta) {
                stack.push(path);
            } else if metadata_is_file(&meta)
                && crate::net_client::files::is_office_lock_file_name(
                    &path.file_name().unwrap_or_default().to_string_lossy(),
                )
            {
                // File khóa của Word/Excel/PowerPoint/LibreOffice đang
                // mở: không thu (không phải bài làm), không tính dung
                // lượng/lỗi; ghi lại để cảnh báo lưu và đóng ứng dụng.
                let relative = path
                    .strip_prefix(source_dir)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|_| {
                        path.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    });
                lock_files.push(relative);
            } else if metadata_is_file(&meta) {
                // Canonicalize lỗi hoặc đích ra ngoài gốc: không đưa
                // vào danh sách thu. Lỗi canonicalize là fail-closed
                // toàn bộ lượt thu; đích ngoài gốc (liên kết tráo)
                // đếm là liên kết đã bỏ qua để ack báo thu thiếu.
                match fs::canonicalize(&path) {
                    Ok(canon_file) if canon_file.starts_with(&canon_root) => {}
                    Ok(_) => {
                        skipped_link_count += 1;
                        continue;
                    }
                    Err(e) => {
                        return Err(format!(
                            "Không xác định được tệp thu bài '{}' nên không thu (fail-closed): {e}",
                            path.display()
                        ));
                    }
                }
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

    lock_files.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()));
    Ok(CollectFilesReport {
        files,
        total_bytes,
        truncated_by_500mb_cap: truncated,
        skipped_link_count,
        lock_files,
    })
}

/// Kết quả pha 2 thu bài kiểm tra: xóa đúng các tệp đã liệt kê.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteCollectedReport {
    pub deleted: Vec<String>,
    /// `(relative_path, lý do)` cho từng tệp không xóa được/bị từ chối.
    pub failed: Vec<(String, String)>,
    /// Cảnh báo ứng dụng còn mở/file khóa: file khóa và file chính đi
    /// kèm được giữ lại, giáo viên/học sinh cần lưu và đóng ứng dụng.
    pub warnings: Vec<String>,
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
        warnings: Vec::new(),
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
        if is_dangerous_link(source_dir, &meta) {
            for relative_path in relative_paths {
                report.failed.push((
                    relative_path.clone(),
                    "thư mục NopBai là liên kết/junction nên không xóa qua đó".to_string(),
                ));
            }
            return report;
        }
    }
    // Fail-closed: không canonicalize được NopBai thì không xóa tệp
    // nào, thay vì bỏ qua kiểm tra nằm-trong-gốc như trước.
    let canon_source = match fs::canonicalize(source_dir) {
        Ok(canon) => canon,
        Err(e) => {
            for relative_path in relative_paths {
                report.failed.push((
                    relative_path.clone(),
                    format!("không xác định được thư mục NopBai nên không xóa (fail-closed): {e}"),
                ));
            }
            return report;
        }
    };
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
        // Không bao giờ xóa file khóa; file chính còn file khóa đi
        // kèm (ứng dụng đang mở, phần chưa lưu chưa nằm trên đĩa)
        // cũng được giữ lại và báo cảnh báo riêng.
        if crate::net_client::files::is_office_lock_file_name(relative_path.trim()) {
            let warning = format!(
                "Cảnh báo: '{relative_path}' là file khóa của ứng dụng đang mở nên không xóa; hãy lưu file và đóng Word/Excel/PowerPoint/LibreOffice rồi thu/xóa lại"
            );
            report.warnings.push(warning.clone());
            report.failed.push((relative_path.clone(), warning));
            continue;
        }
        if let Some(lock_name) = office_lock_sibling(&dest, relative_path.trim()) {
            let warning = format!(
                "Cảnh báo: chưa xóa '{relative_path}' vì ứng dụng còn đang mở file (còn file khóa {lock_name}); hãy lưu file và đóng Word/Excel/PowerPoint/LibreOffice rồi thu/xóa lại"
            );
            report.warnings.push(warning.clone());
            report.failed.push((relative_path.clone(), warning));
            continue;
        }
        // Kiểm tra liên kết ở MỌI cấp thư mục con, không chỉ tệp cuối:
        // NopBai/Nhom1 là junction ra ngoài thì tệp cuối trông vẫn
        // "thường" nhưng thật ra nằm ngoài NopBai.
        let mut cur = source_dir.to_path_buf();
        let mut link_at: Option<PathBuf> = None;
        let mut verify_error: Option<String> = None;
        for comp in rel.components() {
            if let Component::Normal(seg) = comp {
                cur.push(seg);
                match fs::symlink_metadata(&cur) {
                    Ok(meta) => {
                        if is_dangerous_link(&cur, &meta) {
                            link_at = Some(cur.clone());
                            break;
                        }
                    }
                    // Chưa tồn tại: nhánh metadata đích bên dưới báo
                    // đúng lý do. Lỗi khác (quyền/IO): fail-closed.
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => {
                        verify_error = Some(format!(
                            "không kiểm tra được thành phần '{}' nên không xóa (fail-closed): {e}",
                            cur.display()
                        ));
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
        if let Some(reason) = verify_error {
            report.failed.push((relative_path.clone(), reason));
            continue;
        }
        match fs::symlink_metadata(&dest) {
            Ok(meta) if !metadata_is_file(&meta) => {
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
                match fs::canonicalize(&dest) {
                    Ok(canon_dest) if canon_dest.starts_with(&canon_source) => {}
                    Ok(_) => {
                        report.failed.push((
                            relative_path.clone(),
                            "tệp nằm ngoài Desktop\\NopBai sau khi giải liên kết nên không xóa"
                                .to_string(),
                        ));
                        continue;
                    }
                    Err(e) => {
                        report.failed.push((
                            relative_path.clone(),
                            format!(
                                "không xác định được tệp trong NopBai nên không xóa (fail-closed): {e}"
                            ),
                        ));
                        continue;
                    }
                }
                // Mở handle rồi đọc/hash qua chính handle đó, kiểm tra
                // lại danh tính đường dẫn sát lúc xóa: tráo tệp/thư mục
                // thành liên kết giữa kiểm chứng và xóa (TOCTOU) bị
                // phát hiện qua danh tính lệch, và trên Windows xóa
                // theo handle (FileDispositionInfo) chạm đúng tệp đã
                // kiểm chứng kể cả khi đường dẫn đã bị tráo.
                let mut file = match open_collected_for_delete(&dest) {
                    Ok(file) => file,
                    Err(e) => {
                        report.failed.push((
                            relative_path.clone(),
                            format!("không mở được tệp để kiểm chứng SHA-256: {e}"),
                        ));
                        continue;
                    }
                };
                // Fail-closed về danh tính: không đọc được identity
                // của handle thì không xóa, thay vì coi None == None
                // là "vẫn đúng tệp".
                let Some(handle_identity) = file_identity(&file) else {
                    report.failed.push((
                        relative_path.clone(),
                        "không xác định được danh tính tệp nên không xóa (fail-closed)".to_string(),
                    ));
                    continue;
                };
                let bytes = {
                    use std::io::Read;
                    let mut buf = Vec::new();
                    match file
                        .by_ref()
                        .take(want_size.saturating_add(1))
                        .read_to_end(&mut buf)
                    {
                        Ok(_) => buf,
                        Err(e) => {
                            report.failed.push((
                                relative_path.clone(),
                                format!("không đọc được tệp để kiểm chứng SHA-256: {e}"),
                            ));
                            continue;
                        }
                    }
                };
                let got = hex_encode(&sha256(&bytes));
                if bytes.len() as u64 != *want_size || !got.eq_ignore_ascii_case(want_sha256.trim())
                {
                    report.failed.push((
                        relative_path.clone(),
                        "tệp đã thay đổi sau khi thu (SHA-256 không khớp bản đã thu) nên không xóa"
                            .to_string(),
                    ));
                    continue;
                }
                // Kiểm tra lại sát xóa: vẫn đúng tệp của handle, không
                // phải liên kết nguy hiểm, vẫn nằm trong NopBai.
                let still_same = match fs::symlink_metadata(&dest) {
                    Ok(now_meta) => {
                        metadata_is_file(&now_meta)
                            && now_meta.len() == *want_size
                            && !is_dangerous_link(&dest, &now_meta)
                            && path_identity(&dest) == Some(handle_identity)
                    }
                    Err(_) => false,
                };
                // Canonicalize lỗi sát lúc xóa cũng là fail-closed,
                // không còn mặc định "vẫn nằm trong" như trước.
                let still_inside = match fs::canonicalize(&dest) {
                    Ok(canon_dest) => canon_dest.starts_with(&canon_source),
                    Err(_) => false,
                };
                if !still_same || !still_inside {
                    report.failed.push((
                        relative_path.clone(),
                        "tệp đã thay đổi trong lúc kiểm chứng nên không xóa".to_string(),
                    ));
                    continue;
                }
                match delete_open_file(file, &dest) {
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
                report.failed.push((
                    relative_path.clone(),
                    format!("không kiểm tra được tệp: {e}"),
                ));
            }
        }
    }
    report
}

/// Đọc một tệp thu bài đã chứng minh nằm trong `canon_root`, kiểm
/// chứng danh tính handle với đường dẫn trước và sau khi đọc.
/// Canonicalize/identity lỗi đều là Err (fail-closed): tệp bị tráo
/// thành liên kết ra ngoài giữa quét và đọc không được gửi đi.
pub fn read_collected_file_under_root(
    canon_root: &Path,
    file_path: &Path,
    max_bytes: u64,
) -> Result<Vec<u8>, String> {
    let verify = |stage: &str| -> Result<(), String> {
        let meta = fs::symlink_metadata(file_path).map_err(|e| {
            format!(
                "không kiểm tra được tệp thu bài '{}' ({stage}) nên không thu (fail-closed): {e}",
                file_path.display()
            )
        })?;
        if !metadata_is_file(&meta) || is_dangerous_link(file_path, &meta) {
            return Err(format!(
                "tệp thu bài '{}' đã thay đổi thành liên kết/không còn là tệp thường ({stage}) nên không thu",
                file_path.display()
            ));
        }
        match fs::canonicalize(file_path) {
            Ok(canon_file) if canon_file.starts_with(canon_root) => Ok(()),
            Ok(_) => Err(format!(
                "tệp thu bài '{}' nằm ngoài thư mục thu bài ({stage}) nên không thu",
                file_path.display()
            )),
            Err(e) => Err(format!(
                "không xác định được tệp thu bài '{}' ({stage}) nên không thu (fail-closed): {e}",
                file_path.display()
            )),
        }
    };
    verify("trước khi đọc")?;
    let mut file = fs::File::open(file_path)
        .map_err(|e| format!("không mở được tệp thu bài '{}': {e}", file_path.display()))?;
    let Some(handle_identity) = file_identity(&file) else {
        return Err(format!(
            "không xác định được danh tính tệp thu bài '{}' nên không thu (fail-closed)",
            file_path.display()
        ));
    };
    if path_identity(file_path) != Some(handle_identity) {
        return Err(format!(
            "tệp thu bài '{}' đã thay đổi trong lúc mở nên không thu (fail-closed)",
            file_path.display()
        ));
    }
    let bytes = {
        use std::io::Read;
        let mut buf = Vec::new();
        file.by_ref()
            .take(max_bytes.saturating_add(1))
            .read_to_end(&mut buf)
            .map_err(|e| format!("không đọc được tệp thu bài '{}': {e}", file_path.display()))?;
        buf
    };
    verify("sau khi đọc")?;
    if path_identity(file_path) != Some(handle_identity) {
        return Err(format!(
            "tệp thu bài '{}' đã thay đổi trong lúc đọc nên không thu (fail-closed)",
            file_path.display()
        ));
    }
    Ok(bytes)
}

/// Danh tính ổn định của một tệp (thiết bị + inode/file-index) để phát
/// hiện tráo tệp giữa kiểm chứng và xóa. `None` khi nền tảng không cho
/// đọc danh tính — khi đó chỉ còn kiểm tra liên kết/size/canonical.
fn file_identity(file: &fs::File) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = file.metadata().ok()?;
        Some((meta.dev(), meta.ino()))
    }
    #[cfg(windows)]
    {
        windows_file_identity(file)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = file;
        None
    }
}

fn path_identity(path: &Path) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::symlink_metadata(path).ok()?;
        Some((meta.dev(), meta.ino()))
    }
    #[cfg(windows)]
    {
        // Mở đường dẫn hiện tại (đi theo liên kết nếu bị tráo) và so
        // danh tính với handle đã kiểm chứng: lệch là bị tráo.
        let file = fs::File::open(path).ok()?;
        windows_file_identity(&file)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        None
    }
}

#[cfg(windows)]
fn windows_file_identity(file: &fs::File) -> Option<(u64, u64)> {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;

    #[repr(C)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    #[repr(C)]
    struct ByHandleFileInformation {
        file_attributes: u32,
        creation_time: FileTime,
        last_access_time: FileTime,
        last_write_time: FileTime,
        volume_serial_number: u32,
        file_size_high: u32,
        file_size_low: u32,
        number_of_links: u32,
        file_index_high: u32,
        file_index_low: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetFileInformationByHandle(
            handle: *mut c_void,
            info: *mut ByHandleFileInformation,
        ) -> i32;
    }
    unsafe {
        let mut info: ByHandleFileInformation = std::mem::zeroed();
        if GetFileInformationByHandle(file.as_raw_handle(), &mut info) == 0 {
            return None;
        }
        let index = ((info.file_index_high as u64) << 32) | info.file_index_low as u64;
        Some((info.volume_serial_number as u64, index))
    }
}

/// Chỉ chia sẻ đọc khi mở tệp đã thu để kiểm chứng/xóa:
/// `FILE_SHARE_READ`, không `FILE_SHARE_WRITE`/`FILE_SHARE_DELETE`.
/// Chia sẻ cả ghi/xóa (0x7 như trước) cho học sinh sửa/tráo tệp
/// ngay trong lúc agent đang hash và sắp xóa theo handle.
pub const COLLECTED_DELETE_SHARE_MODE: u32 = 0x0000_0001; // FILE_SHARE_READ

/// Mở tệp đã thu để đọc kiểm chứng và xóa. Trên Windows xin thêm quyền
/// DELETE để xóa theo handle được; không được (chia sẻ/khóa tệp, ví
/// dụ học sinh đang mở tệp để ghi) thì mở chỉ-đọc — vẫn chỉ chia sẻ
/// đọc, không nới về chia sẻ mặc định của `File::open` — và xóa
/// theo đường dẫn sau kiểm tra danh tính. Cả hai đều không mở được
/// thì báo lỗi (fail-closed, không xóa tệp đang bị giữ ghi).
fn open_collected_for_delete(dest: &Path) -> std::io::Result<fs::File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const GENERIC_READ: u32 = 0x8000_0000;
        const DELETE: u32 = 0x0001_0000;
        if let Ok(file) = fs::OpenOptions::new()
            .access_mode(GENERIC_READ | DELETE)
            .share_mode(COLLECTED_DELETE_SHARE_MODE)
            .open(dest)
        {
            return Ok(file);
        }
        return fs::OpenOptions::new()
            .access_mode(GENERIC_READ)
            .share_mode(COLLECTED_DELETE_SHARE_MODE)
            .open(dest);
    }
    #[cfg(not(windows))]
    fs::File::open(dest)
}

/// Xóa đúng tệp của `file`. Windows: `FileDispositionInfo` đánh dấu xóa
/// theo handle (đóng handle là xóa, bất kể đường dẫn đã bị tráo); không
/// có quyền DELETE trên handle thì xóa theo đường dẫn như thường.
fn delete_open_file(file: fs::File, dest: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::os::windows::io::AsRawHandle;
        #[repr(C)]
        struct FileDispositionInfo {
            delete_file: u8,
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn SetFileInformationByHandle(
                handle: *mut c_void,
                class: i32,
                info: *const c_void,
                size: u32,
            ) -> i32;
        }
        const FILE_DISPOSITION_INFO: i32 = 4;
        let info = FileDispositionInfo { delete_file: 1 };
        let ok = unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle(),
                FILE_DISPOSITION_INFO,
                &info as *const FileDispositionInfo as *const c_void,
                std::mem::size_of::<FileDispositionInfo>() as u32,
            )
        };
        if ok != 0 {
            drop(file); // đóng handle hoàn tất việc xóa
            return Ok(());
        }
    }
    drop(file);
    fs::remove_file(dest)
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

/// Chuẩn hóa đường dẫn Windows để so khớp: bỏ tiền tố `\\?\`, `/` thành
/// `\`, chữ thường. Không giải liên kết — chỉ dạng chữ.
pub fn normalize_windows_path(path: &str) -> String {
    let mut p = path.trim().replace('/', "\\");
    if let Some(rest) = p.strip_prefix(r"\\?\UNC\") {
        p = format!(r"\\{rest}");
    } else if let Some(rest) = p.strip_prefix(r"\\?\") {
        p = rest.to_string();
    }
    p.to_ascii_lowercase()
}

/// `%SystemRoot%` đã chuẩn hóa (`c:\windows` khi không đọc được biến
/// môi trường, ví dụ test ngoài Windows). Đường dẫn hệ thống phải neo
/// đúng thư mục này: `D:\Windows\System32\svchost.exe` trên máy mà
/// SystemRoot là `C:\Windows` chỉ là thư mục học sinh tự tạo.
pub fn system_root_normalized() -> String {
    for var in ["SystemRoot", "windir", "WINDIR"] {
        if let Ok(value) = std::env::var(var) {
            let normalized = normalize_windows_path(&value);
            let normalized = normalized.trim_end_matches('\\').to_string();
            let bytes = normalized.as_bytes();
            if bytes.len() >= 4
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && bytes[2] == b'\\'
            {
                return normalized;
            }
        }
    }
    r"c:\windows".to_string()
}

/// Đường dẫn hệ thống thật: neo đúng `%SystemRoot%` và chỉ ở các cây
/// thư mục hệ thống đã biết (`System32`, `SysWOW64`, `SystemApps`,
/// `servicing`, `WinSxS`, `ImmersiveControlPanel`, `Microsoft.NET`,
/// `explorer.exe`/`notepad.exe` ngay gốc SystemRoot), hoặc Windows
/// Defender trên ổ hệ thống. `Desktop\windows\system32\...`,
/// `C:\Windows\Temp\...`, `C:\Windows\evil\...` và `D:\Windows\...`
/// (khi SystemRoot ở C:) đều không khớp.
pub fn is_anchored_system_path(normalized_path: &str) -> bool {
    is_anchored_system_path_with_root(normalized_path, &system_root_normalized())
}

/// Như [`is_anchored_system_path`] với SystemRoot cho trước (test được
/// cả máy SystemRoot ở ổ khác C:).
pub fn is_anchored_system_path_with_root(normalized_path: &str, system_root: &str) -> bool {
    let root = system_root.trim_end_matches('\\');
    let root_bytes = root.as_bytes();
    if root_bytes.len() < 3 || !root_bytes[0].is_ascii_alphabetic() || root_bytes[1] != b':' {
        return false;
    }
    // Thành phần `.`/`..` không bao giờ là đường dẫn hệ thống thật
    // (exe_path thật từ Windows không chứa chúng; có là giả mạo).
    if normalized_path
        .split('\\')
        .any(|seg| matches!(seg, "." | ".."))
    {
        return false;
    }
    // Windows Defender: Program Files / ProgramData trên ổ hệ thống.
    let drive = &root[..2];
    for defender_root in [
        format!(r"{drive}\program files\windows defender\"),
        format!(r"{drive}\program files (x86)\windows defender\"),
        format!(r"{drive}\programdata\microsoft\windows defender\"),
    ] {
        if normalized_path.starts_with(&defender_root) {
            return true;
        }
    }
    let Some(rest) = normalized_path
        .strip_prefix(root)
        .and_then(|rest| rest.strip_prefix('\\'))
    else {
        return false;
    };
    if matches!(rest, "explorer.exe" | "notepad.exe") {
        return true;
    }
    // Thư mục thả tệp lồng trong cây hệ thống không bao giờ là vị trí
    // hệ thống thật (học sinh ghi được vào một số thư mục Temp).
    if rest.split('\\').any(|seg| {
        matches!(
            seg,
            "temp" | "tmp" | "downloads" | "desktop" | "documents" | "appdata"
        )
    }) {
        return false;
    }
    [
        r"system32\",
        r"syswow64\",
        r"systemapps\",
        r"servicing\",
        r"winsxs\",
        r"immersivecontrolpanel\",
        r"microsoft.net\",
    ]
    .iter()
    .any(|prefix| rest.starts_with(prefix))
}

/// Các đoạn của đường dẫn Windows đã chuẩn hóa (`c:`, `users`, ...).
fn path_segments(normalized_path: &str) -> Vec<&str> {
    normalized_path
        .split('\\')
        .filter(|seg| !seg.is_empty())
        .collect()
}

/// Vị trí cài đặt theo người dùng hợp lệ, neo chặt cấu trúc hồ sơ
/// thật: `X:\Users\<tên>\AppData\Local\Programs\<app>\<exe>`,
/// `...\AppData\Local\Microsoft\WindowsApps\<exe>` (alias MSIX) hoặc
/// `...\AppData\Local\GeoGebra\<exe>`. Thư mục giả kiểu
/// `C:\Temp\Users\x\AppData\Local\Programs\...`,
/// `D:\Downloads\appdata\local\programs\...` hay
/// `C:\Users\x\Downloads\appdata\local\programs\...` không khớp vì
/// `Users`/`AppData` không nằm đúng vị trí neo.
pub fn is_anchored_user_install_path(normalized_path: &str) -> bool {
    let seg = path_segments(normalized_path);
    if seg.len() < 7
        || seg[0].len() != 2
        || !seg[0].ends_with(':')
        || seg[1] != "users"
        // Hồ sơ dùng chung/mặc định học sinh ghi được, không phải
        // vị trí cài đặt theo người dùng đáng tin.
        || matches!(seg[2], "." | ".." | "public" | "default" | "default user" | "all users")
        || seg[3] != "appdata"
        || seg[4] != "local"
        || seg.iter().any(|s| matches!(*s, "." | ".."))
    {
        return false;
    }
    // Programs phải có thư mục ứng dụng con, không thả exe trực tiếp.
    (seg.len() >= 8 && seg[5] == "programs")
        || (seg.len() >= 8 && seg[5] == "microsoft" && seg[6] == "windowsapps")
        || seg[5] == "geogebra"
}

/// Alias MSIX trong hồ sơ thật:
/// `X:\Users\<tên>\AppData\Local\Microsoft\WindowsApps\<exe>`.
pub fn is_anchored_profile_windowsapps_path(normalized_path: &str) -> bool {
    // Chuẩn hóa lại (dấu `/`, chữ hoa, tiền tố `\\?\`) rồi từ chối
    // mọi đoạn `.`/`..` ở bất kỳ vị trí nào, không chỉ tên hồ sơ:
    // `...\WindowsApps\..\..\evil\notepad.exe` đủ dài và đúng các
    // đoạn neo đầu nhưng thật ra chạy ngoài WindowsApps.
    let path = normalize_windows_path(normalized_path);
    let seg = path_segments(&path);
    seg.len() == 8
        && !seg.iter().any(|s| matches!(*s, "." | ".."))
        && seg[0].len() == 2
        && seg[0].ends_with(':')
        && seg[1] == "users"
        && !matches!(seg[2], "public" | "default" | "default user" | "all users")
        && seg[3] == "appdata"
        && seg[4] == "local"
        && seg[5] == "microsoft"
        && seg[6] == "windowsapps"
}

/// Đường dẫn học sinh thả tệp được / không đáng tin làm vị trí cài
/// đặt: thư mục thả tệp ở bất kỳ ổ nào (`C:\Temp`, `D:\Downloads`,
/// Desktop/Documents/Pictures/...), hồ sơ người dùng ngoài vị trí
/// cài đặt neo chặt, thư mục giả `appdata`/`windows`/`program files`
/// không neo đúng gốc, UNC, đường dẫn tương đối và exe ở gốc ổ đĩa.
/// Vị trí hệ thống thật và cài đặt theo người dùng neo chặt thì không
/// phải thư mục thả tệp.
pub fn is_user_drop_path(normalized_path: &str) -> bool {
    if normalized_path.is_empty() {
        return false; // không biết đường dẫn: caller tự quyết fail-safe
    }
    if is_anchored_system_path(normalized_path) || is_anchored_user_install_path(normalized_path) {
        // Vẫn chặn nếu lồng thư mục thả tệp trong vị trí hợp lệ, ví dụ
        // Programs\<app>\Downloads\WINWORD.EXE.
        let seg = path_segments(normalized_path);
        return seg[..seg.len().saturating_sub(1)]
            .iter()
            .any(|s| matches!(*s, "desktop" | "downloads" | "temp" | "tmp" | "documents"));
    }
    // UNC / tương đối / không phải dạng ổ đĩa tuyệt đối: không đáng tin.
    let bytes = normalized_path.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return true;
    }
    let seg = path_segments(normalized_path);
    // Exe ngay gốc ổ đĩa (D:\WINWORD.EXE) là tệp thả.
    if seg.len() < 3 {
        return true;
    }
    let dirs = &seg[1..seg.len() - 1];
    if dirs.iter().any(|s| matches!(*s, "." | "..")) {
        return true;
    }
    if dirs.iter().any(|s| {
        matches!(
            *s,
            "desktop"
                | "downloads"
                | "download"
                | "temp"
                | "tmp"
                | "documents"
                | "my documents"
                | "pictures"
                | "videos"
                | "music"
                | "$recycle.bin"
                | "system volume information"
        )
    }) {
        return true;
    }
    // `appdata` ở bất kỳ đâu ngoài cấu trúc hồ sơ neo chặt (đã xử lý
    // ở trên) là thư mục giả mạo vị trí cài đặt.
    if dirs.contains(&"appdata") {
        return true;
    }
    match seg[1] {
        // Hồ sơ người dùng: chỉ vị trí cài đặt neo chặt (ở trên) mới
        // được miễn; còn lại đều là nơi học sinh ghi được.
        "users" => true,
        // `windows`/`program files` không neo đúng SystemRoot/ổ hệ
        // thống là thư mục giả (D:\Windows, D:\Program Files khi hệ
        // thống ở C:; C:\Windows\evil khi SystemRoot là C:\Windows
        // nhưng ngoài cây hệ thống đã biết).
        "windows" => true,
        "program files" | "program files (x86)" => {
            !normalized_path.starts_with(&system_root_normalized()[..2])
        }
        // ProgramData học sinh ghi được một phần; Defender thật đã
        // được is_anchored_system_path miễn ở trên.
        "programdata" => true,
        _ => false,
    }
}

/// Tiến trình được bảo vệ theo cả tên lẫn đường dẫn exe thật: một game
/// đổi tên thành `explorer.exe`/`svchost.exe` ở Desktop không còn được
/// miễn đóng/kiểm tra. Không đọc được đường dẫn (rỗng) thì giữ bảo vệ
/// theo tên (fail-safe: không giết nhầm tiến trình hệ thống thật).
/// Bộ gõ tiếng Việt được bảo vệ khi cài ngoài thư mục thả tệp. Riêng
/// MayTram đang chạy được bảo vệ tuyệt đối theo own PID + đường dẫn
/// exe đang chạy ở tầng kế hoạch/validate kill (xem
/// [`plan_close_all_student_apps_with_own`]), kể cả khi cài trong hồ
/// sơ người dùng; một bản MayTram giả ở Downloads vẫn đóng được theo
/// PID vì không trùng exe đang chạy.
pub fn is_protected_process_at(process_name: &str, exe_path: &str) -> bool {
    if !is_protected_process(process_name) {
        return false;
    }
    let path = normalize_windows_path(exe_path);
    if path.is_empty() {
        return true;
    }
    if is_anchored_system_path(&path) {
        return true;
    }
    let low = process_name.trim().to_ascii_lowercase();
    matches!(
        low.as_str(),
        "maytram.exe" | "unikeynt.exe" | "evkey64.exe" | "evkey32.exe"
    ) && !is_user_drop_path(&path)
}

/// Validate a process image name for CloseApp / kill-by-image (C8): a plain
/// `name.exe` file name only — no paths, no wildcards (taskkill /IM honours
/// `*`/`?`), no quotes/control characters, and never a protected process or
/// MayTram itself. Returns the trimmed name.
/// Tên file exe của chính agent đang chạy (nếu đọc được).
pub fn own_exe_name() -> Option<String> {
    std::env::current_exe().ok().and_then(|exe| {
        exe.file_name()
            .map(|name| name.to_string_lossy().into_owned())
    })
}

/// Đường dẫn exe của chính agent đang chạy, đã chuẩn hóa để so khớp.
pub fn own_exe_path_normalized() -> Option<String> {
    std::env::current_exe()
        .ok()
        .map(|exe| normalize_windows_path(&exe.to_string_lossy()))
}

pub fn validate_process_image_name(process_name: &str) -> Result<String, String> {
    validate_process_image_name_with_own(process_name, own_exe_name().as_deref())
}

/// Như [`validate_process_image_name`] nhưng từ chối cả tên exe đang
/// chạy của chính agent (kể cả khi bị đổi tên khác MayTram.exe): đóng
/// theo tên ảnh (`taskkill /IM`) sẽ giết chính agent.
pub fn validate_process_image_name_with_own(
    process_name: &str,
    own_exe_name: Option<&str>,
) -> Result<String, String> {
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
        || !stem.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-' | '+' | '(' | ')')
        })
    {
        return Err(format!("Tên tiến trình không hợp lệ: '{process_name}'"));
    }
    if is_protected_process(name) {
        return Err(format!(
            "Từ chối đóng tiến trình hệ thống/được bảo vệ: '{name}'"
        ));
    }
    if let Some(own) = own_exe_name {
        if low == own.trim().to_ascii_lowercase() {
            return Err(format!("Từ chối tự đóng chính MayTram đang chạy: '{name}'"));
        }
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

/// Một tiến trình ứng viên đóng hàng loạt, kèm PID và đường dẫn exe
/// thật để phân biệt tiến trình hệ thống thật với exe đổi tên giả mạo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloseCandidate {
    pub pid: Option<u32>,
    pub exe_name: String,
    pub exe_path: String,
}

/// Plan closing ALL student-opened applications on a workstation while strictly protecting
/// Windows OS processes, Vietnamese IMEs, and `MayTram.exe` itself.
pub fn plan_close_all_student_apps(
    running_processes: &[String],
    extra_preserve: &[String],
    force: bool,
) -> CloseAllAppsPlan {
    let candidates: Vec<CloseCandidate> = running_processes
        .iter()
        .map(|name| CloseCandidate {
            pid: None,
            exe_name: name.clone(),
            exe_path: String::new(),
        })
        .collect();
    plan_close_all_student_apps_at(&candidates, extra_preserve, force)
}

/// Như [`plan_close_all_student_apps`] nhưng xét bảo vệ theo đường dẫn:
/// exe giả mạo tên hệ thống (đường dẫn ngoài vị trí hệ thống) bị đóng
/// theo PID — không dùng `taskkill /IM` vì sẽ giết cả tiến trình hệ
/// thống thật trùng tên. Không có PID thì không đóng được an toàn nên
/// giữ lại. Own PID và exe đang chạy của agent luôn được loại khỏi
/// kế hoạch, kể cả khi MayTram cài trong hồ sơ người dùng/ProgramData.
pub fn plan_close_all_student_apps_at(
    candidates: &[CloseCandidate],
    extra_preserve: &[String],
    force: bool,
) -> CloseAllAppsPlan {
    plan_close_all_student_apps_with_own(
        candidates,
        extra_preserve,
        force,
        Some(std::process::id()),
        own_exe_path_normalized().as_deref(),
    )
}

/// Bản test được của [`plan_close_all_student_apps_at`] với own
/// PID/đường dẫn exe đang chạy cho trước.
///
/// Bảo vệ chính agent ở mọi nhánh:
/// - Ứng viên trùng own PID hoặc trùng đường dẫn exe đang chạy
///   (watchdog/worker cùng một exe) không bao giờ vào kế hoạch đóng,
///   bất kể tên/đường dẫn bị xếp là giả mạo.
/// - Tên ảnh trùng với tiến trình của chính agent không bao giờ bị
///   đóng bằng `/IM` (sẽ giết cả agent); bản sao khác tên đó chỉ đóng
///   theo đúng PID, không có PID thì giữ lại.
pub fn plan_close_all_student_apps_with_own(
    candidates: &[CloseCandidate],
    extra_preserve: &[String],
    force: bool,
    own_pid: Option<u32>,
    own_exe_path: Option<&str>,
) -> CloseAllAppsPlan {
    let extra_low: Vec<String> = extra_preserve
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();
    let own_path = own_exe_path
        .map(normalize_windows_path)
        .filter(|path| !path.is_empty())
        .or_else(|| {
            // Không đọc được current_exe: lấy đường dẫn từ chính ứng
            // viên own PID trong danh sách làm mốc exe đang chạy.
            candidates
                .iter()
                .find(|candidate| own_pid.is_some() && candidate.pid == own_pid)
                .map(|candidate| normalize_windows_path(&candidate.exe_path))
                .filter(|path| !path.is_empty())
        });
    let is_own_candidate = |candidate: &CloseCandidate| -> bool {
        if own_pid.is_some() && candidate.pid == own_pid {
            return true;
        }
        match &own_path {
            Some(own) => {
                !candidate.exe_path.trim().is_empty()
                    && normalize_windows_path(&candidate.exe_path) == *own
            }
            None => false,
        }
    };
    // Tên ảnh của chính agent: cấm đóng theo /IM ở mọi nhánh.
    let mut own_image_names: Vec<String> = candidates
        .iter()
        .filter(|candidate| is_own_candidate(candidate))
        .map(|candidate| candidate.exe_name.trim().to_ascii_lowercase())
        .filter(|name| !name.is_empty())
        .collect();
    // Kể cả khi chính agent không nằm trong danh sách ứng viên (không
    // có tiêu đề cửa sổ nên bị lọc ở tầng gọi), tên exe đang chạy vẫn
    // cấm đóng theo /IM.
    if let Some(own) = &own_path {
        if let Some(file_name) = own.rsplit('\\').next() {
            if !file_name.is_empty() && !own_image_names.contains(&file_name.to_string()) {
                own_image_names.push(file_name.to_string());
            }
        }
    }

    let mut to_close: Vec<String> = Vec::new();
    let mut preserved: Vec<String> = Vec::new();
    let mut commands: Vec<Vec<String>> = Vec::new();
    let mut seen_close: Vec<String> = Vec::new();
    let mut seen_pid: Vec<u32> = Vec::new();

    let close_by_pid = |pid: u32,
                        trimmed: &str,
                        commands: &mut Vec<Vec<String>>,
                        to_close: &mut Vec<String>,
                        seen_pid: &mut Vec<u32>| {
        if pid <= 4 || Some(pid) == own_pid || seen_pid.contains(&pid) {
            return false;
        }
        seen_pid.push(pid);
        let mut cmd = vec!["taskkill.exe".to_string()];
        if force {
            cmd.push("/F".to_string());
        }
        cmd.push("/PID".to_string());
        cmd.push(pid.to_string());
        commands.push(cmd);
        to_close.push(trimmed.to_string());
        true
    };

    for candidate in candidates {
        let trimmed = candidate.exe_name.trim();
        if is_own_candidate(candidate) {
            if !trimmed.is_empty() {
                preserved.push(trimmed.to_string());
            }
            continue;
        }
        if trimmed.is_empty() {
            continue;
        }
        // PID hệ thống (Idle/System...) không bao giờ đóng, bất kể tên.
        if candidate.pid.is_some_and(|pid| pid <= 4) {
            preserved.push(trimmed.to_string());
            continue;
        }
        let low = trimmed.to_ascii_lowercase();
        if is_protected_process_at(trimmed, &candidate.exe_path)
            || extra_low.iter().any(|p| p == &low)
        {
            preserved.push(trimmed.to_string());
            continue;
        }
        if is_protected_process(trimmed) || own_image_names.contains(&low) {
            // Tên hệ thống nhưng đường dẫn chứng minh là giả mạo, hoặc
            // tên trùng exe đang chạy của agent: chỉ đóng đúng PID
            // đó, không bao giờ /IM theo tên. Tên trùng exe đang chạy
            // mà không đọc được đường dẫn thì giữ lại (fail-closed):
            // không phân biệt được bản giả với watchdog/worker.
            let own_name_unverified = own_image_names.contains(&low)
                && (candidate.exe_path.trim().is_empty()
                    || own_path
                        .as_ref()
                        .is_some_and(|own| normalize_windows_path(&candidate.exe_path) == *own));
            match candidate.pid {
                _ if own_name_unverified => preserved.push(trimmed.to_string()),
                Some(pid)
                    if close_by_pid(pid, trimmed, &mut commands, &mut to_close, &mut seen_pid) => {}
                _ => preserved.push(trimmed.to_string()),
            }
            continue;
        }
        if seen_close.contains(&low) {
            continue;
        }
        // Every command is validated; anything invalid is dropped from
        // the close list instead of reaching taskkill.
        if let Ok(cmd) = build_close_app_command(trimmed, force) {
            seen_close.push(low);
            to_close.push(trimmed.to_string());
            commands.push(cmd);
        }
    }

    CloseAllAppsPlan {
        processes_to_close: to_close,
        preserved_processes: preserved,
        commands,
    }
}

/// Lệnh đóng ứng dụng có chạm chính agent không (phòng thủ tầng thực
/// thi, kể cả khi kế hoạch bị dựng ở nơi khác): `/PID` trùng own PID,
/// hoặc `/IM` trùng tên exe đang chạy/`MayTram.exe`.
pub fn command_targets_own_process(
    command: &[String],
    own_pid: Option<u32>,
    own_exe_name: Option<&str>,
) -> bool {
    let mut iter = command.iter().peekable();
    while let Some(arg) = iter.next() {
        if arg.eq_ignore_ascii_case("/PID") {
            if let Some(value) = iter.next() {
                if own_pid.is_some() && value.trim().parse::<u32>().ok() == own_pid {
                    return true;
                }
            }
        } else if arg.eq_ignore_ascii_case("/IM") {
            if let Some(value) = iter.next() {
                let low = value.trim().to_ascii_lowercase();
                if low == "maytram.exe"
                    || own_exe_name.is_some_and(|own| low == own.trim().to_ascii_lowercase())
                {
                    return true;
                }
            }
        }
    }
    false
}

// ---------------------------------------------------------------------
// Đóng cửa sổ File Explorer mà KHÔNG giết shell explorer.exe.
//
// explorer.exe vừa là shell (Desktop/taskbar/start menu) vừa host các
// cửa sổ thư mục File Explorer. Nó nằm trong PROTECTED_SYSTEM_PROCESSES
// nên CloseAllStudentApps giữ lại và CloseApp từ chối — hệ quả cũ:
// cửa sổ thư mục học sinh mở vẫn còn nguyên sau "Đóng tất cả ứng dụng".
// Cách đúng: chỉ gửi WM_CLOSE tới từng cửa sổ thư mục (lớp
// CabinetWClass/ExploreWClass) thuộc về explorer.exe THẬT
// (%SystemRoot%\explorer.exe); desktop (Progman/WorkerW), taskbar
// (Shell_TrayWnd) và tiến trình shell không bao giờ bị chạm tới, và
// tuyệt đối không taskkill explorer.exe.
// ---------------------------------------------------------------------

/// Lớp cửa sổ thư mục của File Explorer (cửa sổ duyệt thư mục/file).
/// Desktop/taskbar dùng lớp khác (Progman, WorkerW, Shell_TrayWnd)
/// nên không bao giờ khớp danh sách này.
pub const EXPLORER_FILE_WINDOW_CLASSES: &[&str] = &["CabinetWClass", "ExploreWClass"];

/// Tên tiến trình/alias mà CloseApp hiểu là "đóng cửa sổ File
/// Explorer" (không phải giết tiến trình): `explorer.exe` và các
/// alias LaunchApp của nó. Mọi tên khác đi đường taskkill như cũ,
/// và `validate_process_image_name` vẫn từ chối explorer.exe ở mọi
/// đường giết tiến trình.
pub fn is_explorer_close_target(process_name: &str) -> bool {
    matches!(
        process_name.trim().to_ascii_lowercase().as_str(),
        "explorer.exe" | "explorer" | "file explorer"
    )
}

/// Giáo viên có yêu cầu giữ File Explorer trong CloseAllStudentApps
/// không (`extra_preserve` chứa explorer.exe/alias): có thì không
/// đóng cửa sổ thư mục nào.
pub fn explorer_preserved(extra_preserve: &[String]) -> bool {
    extra_preserve
        .iter()
        .any(|name| is_explorer_close_target(name))
}

/// Lớp cửa sổ có phải cửa sổ thư mục File Explorer không (không phân
/// biệt hoa/thường, bỏ khoảng trắng thừa).
pub fn is_explorer_file_window_class(class_name: &str) -> bool {
    let class = class_name.trim();
    EXPLORER_FILE_WINDOW_CLASSES
        .iter()
        .any(|known| class.eq_ignore_ascii_case(known))
}

/// Tiến trình có phải explorer.exe THẬT của Windows không: đúng tên
/// và đúng đường dẫn `%SystemRoot%\explorer.exe`. Exe đổi tên thành
/// explorer.exe ở Desktop/Downloads, explorer.exe trong System32 hay
/// ở ổ Windows giả đều không phải shell thật — cửa sổ của chúng
/// không được đóng theo đường này (bản giả vẫn bị CloseAll đóng theo
/// PID như trước).
pub fn is_real_explorer_process(exe_name: &str, exe_path: &str) -> bool {
    is_real_explorer_process_at(exe_name, exe_path, &system_root_normalized())
}

/// Như [`is_real_explorer_process`] với SystemRoot cho trước (test
/// được cả máy SystemRoot ở ổ khác C:).
pub fn is_real_explorer_process_at(exe_name: &str, exe_path: &str, system_root: &str) -> bool {
    if !exe_name.trim().eq_ignore_ascii_case("explorer.exe") {
        return false;
    }
    let root = normalize_windows_path(system_root);
    let root = root.trim_end_matches('\\');
    if root.is_empty() {
        return false;
    }
    normalize_windows_path(exe_path) == format!("{root}\\explorer.exe")
}

/// Một cửa sổ top-level ứng viên xét đóng File Explorer, kèm lớp cửa
/// sổ, PID chủ sở hữu và tên/đường dẫn exe thật của PID đó.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplorerWindowCandidate {
    /// HWND dạng số (tầng Windows giữ nguyên để PostMessage).
    pub hwnd: usize,
    pub class_name: String,
    pub pid: u32,
    pub exe_name: String,
    pub exe_path: String,
    /// Cửa sổ đang hiện (kể cả thu nhỏ/minimized vẫn là visible).
    /// Cửa sổ ẩn nội bộ của shell không tính là cửa sổ thư mục học
    /// sinh đang mở và không bị đóng/đếm.
    pub visible: bool,
}

/// Chọn đúng các HWND cửa sổ thư mục được phép gửi WM_CLOSE: hiện,
/// lớp CabinetWClass/ExploreWClass, chủ sở hữu là explorer.exe thật
/// (đúng `%SystemRoot%\explorer.exe`), không trùng lặp. Mọi cửa sổ
/// khác — desktop/taskbar của chính shell, cửa sổ cùng lớp của exe
/// giả mạo, cửa sổ ẩn — đều bị loại. Logic thuần để kiểm thử không
/// cần Windows; tầng Windows chỉ liệt kê cửa sổ rồi PostMessage
/// WM_CLOSE tới đúng danh sách này.
pub fn select_explorer_windows_to_close(
    candidates: &[ExplorerWindowCandidate],
    system_root: &str,
) -> Vec<usize> {
    let mut selected: Vec<usize> = Vec::new();
    for candidate in candidates {
        if candidate.hwnd == 0
            || !candidate.visible
            || candidate.pid <= 4
            || !is_explorer_file_window_class(&candidate.class_name)
            || !is_real_explorer_process_at(&candidate.exe_name, &candidate.exe_path, system_root)
        {
            continue;
        }
        if !selected.contains(&candidate.hwnd) {
            selected.push(candidate.hwnd);
        }
    }
    selected
}

/// Kết quả một lượt đóng cửa sổ File Explorer: đếm thật số cửa sổ
/// thấy, số WM_CLOSE gửi thành công, số gửi lỗi và số cửa sổ còn lại
/// khi đếm lại sau khi gửi. Không suy diễn "đã đóng" từ việc gửi
/// lệnh: còn lại bao nhiêu báo đúng bấy nhiêu.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExplorerCloseReport {
    pub found: usize,
    pub posted: usize,
    pub post_failed: usize,
    pub remaining: usize,
}

/// Câu tóm tắt trung thực cho giáo viên về lượt đóng File Explorer,
/// luôn nói rõ shell explorer.exe không bị đóng.
pub fn explorer_close_summary(report: &ExplorerCloseReport) -> String {
    if report.found == 0 {
        return "File Explorer: không có cửa sổ thư mục nào đang mở                 (không đóng tiến trình explorer.exe/shell)"
            .to_string();
    }
    let mut summary = format!(
        "File Explorer: đã gửi lệnh đóng {}/{} cửa sổ thư mục, còn lại {} cửa sổ",
        report.posted, report.found, report.remaining
    );
    if report.post_failed > 0 {
        summary.push_str(&format!(
            " ({} lệnh gửi không thành công)",
            report.post_failed
        ));
    }
    if report.remaining > 0 {
        summary.push_str(" chưa đóng được");
    }
    summary.push_str(" (không đóng tiến trình explorer.exe/shell)");
    summary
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
            concat!(
                r"%ProgramFiles%\Microsoft Office\root\Office16\",
                "WINWORD.EXE"
            ),
            concat!(
                r"%ProgramFiles(x86)%\Microsoft Office\root\Office16\",
                "WINWORD.EXE"
            ),
            concat!(r"%ProgramFiles%\Microsoft Office\Office15\", "WINWORD.EXE"),
            concat!(
                r"%ProgramFiles(x86)%\Microsoft Office\Office15\",
                "WINWORD.EXE"
            ),
        ],
    },
    TeachingApp {
        aliases: &["excel", "microsoft excel"],
        exe_name: "EXCEL.EXE",
        candidate_paths: &[
            concat!(
                r"%ProgramFiles%\Microsoft Office\root\Office16\",
                "EXCEL.EXE"
            ),
            concat!(
                r"%ProgramFiles(x86)%\Microsoft Office\root\Office16\",
                "EXCEL.EXE"
            ),
            concat!(r"%ProgramFiles%\Microsoft Office\Office15\", "EXCEL.EXE"),
            concat!(
                r"%ProgramFiles(x86)%\Microsoft Office\Office15\",
                "EXCEL.EXE"
            ),
        ],
    },
    TeachingApp {
        aliases: &["powerpoint", "ppt", "powerpnt", "microsoft powerpoint"],
        exe_name: "POWERPNT.EXE",
        candidate_paths: &[
            concat!(
                r"%ProgramFiles%\Microsoft Office\root\Office16\",
                "POWERPNT.EXE"
            ),
            concat!(
                r"%ProgramFiles(x86)%\Microsoft Office\root\Office16\",
                "POWERPNT.EXE"
            ),
            concat!(r"%ProgramFiles%\Microsoft Office\Office15\", "POWERPNT.EXE"),
            concat!(
                r"%ProgramFiles(x86)%\Microsoft Office\Office15\",
                "POWERPNT.EXE"
            ),
        ],
    },
    TeachingApp {
        aliases: &["onenote", "microsoft onenote"],
        exe_name: "ONENOTE.EXE",
        candidate_paths: &[
            concat!(
                r"%ProgramFiles%\Microsoft Office\root\Office16\",
                "ONENOTE.EXE"
            ),
            concat!(
                r"%ProgramFiles(x86)%\Microsoft Office\root\Office16\",
                "ONENOTE.EXE"
            ),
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
        app.exe_name.eq_ignore_ascii_case(&low) || app.aliases.iter().any(|a| *a == low)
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
        return Err(format!(
            "Tham số mở ứng dụng chứa ký tự không an toàn: '{arg}'"
        ));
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
                && a[1..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphabetic())
                    .any(|c| c == 'c')
                && a[1..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic()));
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
        return Err(format!("Từ chối mở URL/đường dẫn mạng từ xa: '{program}'"));
    }
    if raw
        .chars()
        .any(|c| c.is_control() || matches!(c, '"' | '&' | '|' | ';' | '<' | '>' | '^' | '`' | '%'))
    {
        return Err(format!(
            "Tên ứng dụng chứa ký tự không an toàn: '{program}'"
        ));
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
    // Neo chặt như is_user_drop_path: C:\Temp, D:\Downloads, thư mục
    // giả appdata/windows/program files không lách được bằng chuỗi con.
    let normalized = normalize_windows_path(raw);
    if is_user_drop_path(&normalized) {
        return Err(format!(
            "Từ chối chạy ứng dụng từ thư mục thả tệp của học sinh: '{program}' (chỉ chạy bản cài đặt ở vị trí hệ thống/allowlist)"
        ));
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
    let app = find_teaching_app(&spec.exe_name).ok_or_else(|| {
        format!(
            "Ứng dụng '{}' không nằm trong danh sách cho phép.",
            spec.exe_name
        )
    })?;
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
                    if is_dangerous_link(candidate, &meta) {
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
                if is_dangerous_link(&candidate, &meta) {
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
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("qlpm_test_{tag}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn practical_exam_folder_name_handles_vietnamese_names() {
        // Tên tiếng Việt dài hơn tiền tố: cắt theo byte từng panic
        // khi điểm cắt nằm giữa ký tự nhiều byte.
        assert!(!is_practical_exam_folder_name("Đề thi học kì.docx"));
        assert!(!is_practical_exam_folder_name("Bảng điểm lớp.xlsx"));
        assert!(is_practical_exam_folder_name("ThiThucHanh_7A_x"));
        assert!(is_practical_exam_folder_name("thithuchanh_7a"));
        assert!(!is_practical_exam_folder_name("ThiThucHanh"));
        assert!(!is_practical_exam_folder_name(""));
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
    fn clear_desktop_always_preserves_practical_exam_folders() {
        // Kể cả sau khi ca kết thúc mà bài chưa thu đủ, và kể cả khi
        // máy giáo viên gửi tùy chọn không bảo vệ tên nào: thư mục
        // ThiThucHanh_* ở lại nguyên chỗ, nội dung không bị dời.
        for archive_first in [true, false] {
            let root = temp_test_dir("clear_desktop_exam");
            let desktop = root.join("Desktop");
            let archive = root.join("Archive");
            fs::create_dir_all(&desktop).unwrap();
            for folder in ["ThiThucHanh_7A9_ca1", "thithuchanh_8A9_ca2"] {
                fs::create_dir_all(desktop.join(folder)).unwrap();
                fs::write(desktop.join(folder).join("BaiLam.docx"), b"bai chua thu").unwrap();
            }
            // Tệp thường mang tiền tố này không phải thư mục bài thi,
            // vẫn dọn như thường; thư mục khác cũng vẫn dọn.
            fs::write(desktop.join("ThiThucHanh_ghi_chu.txt"), b"rac").unwrap();
            fs::create_dir_all(desktop.join("ThuMucRac")).unwrap();
            fs::write(desktop.join("ThuMucRac").join("x.txt"), b"rac").unwrap();

            let opts = ClearDesktopOptions {
                archive_first,
                preserve_shortcuts: false,
                protected_names: Vec::new(),
            };
            let report = clear_desktop(&desktop, &archive, &opts).unwrap();
            assert_eq!(report.preserved_count, 2, "archive_first={archive_first}");
            assert_eq!(report.cleaned_count, 2, "archive_first={archive_first}");
            for folder in ["ThiThucHanh_7A9_ca1", "thithuchanh_8A9_ca2"] {
                assert_eq!(
                    fs::read(desktop.join(folder).join("BaiLam.docx")).unwrap(),
                    b"bai chua thu"
                );
                assert!(!archive.join(folder).exists());
            }
            assert!(!desktop.join("ThiThucHanh_ghi_chu.txt").exists());
            assert!(!desktop.join("ThuMucRac").exists());
            let _ = fs::remove_dir_all(&root);
        }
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

        for bad in [
            "../evil.exe",
            "ThuMucCon/evil.exe",
            "ThuMucCon\\evil.exe",
            "..",
            "CON.txt",
        ] {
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

    #[test]
    fn collect_and_delete_skip_office_lock_files_and_keep_open_main_file() {
        let root = temp_test_dir("office_lock_nopbai");
        let nopbai = root.join("NopBai");
        fs::create_dir_all(nopbai.join("Nhom1")).unwrap();
        fs::write(nopbai.join("BaiLam.docx"), b"bai lam").unwrap();
        // Owner file Word bỏ hai ký tự đầu; LibreOffice dùng .~lock...#
        fs::write(nopbai.join("~$iLam.docx"), b"lock").unwrap();
        fs::write(nopbai.join("Nhom1").join("BangDiem.xlsx"), b"bang diem").unwrap();
        fs::write(nopbai.join("Nhom1").join(".~lock.BangDiem.xlsx#"), b"lock").unwrap();
        fs::write(nopbai.join("DaDong.txt"), b"da dong").unwrap();

        let col = collect_student_files(&nopbai, 1_000_000).unwrap();
        let collected: Vec<String> = col
            .files
            .iter()
            .map(|(path, _)| {
                path.strip_prefix(&nopbai)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(collected.len(), 3, "{collected:?}");
        assert!(
            collected
                .iter()
                .all(|name| !name.contains("~$") && !name.contains(".~lock")),
            "không thu file khóa: {collected:?}"
        );
        assert_eq!(
            col.lock_files,
            vec![
                "Nhom1/.~lock.BangDiem.xlsx#".to_string(),
                "~$iLam.docx".to_string()
            ],
            "{:?}",
            col.lock_files
        );

        let check = |data: &[u8]| (data.len() as u64, hex_encode(&sha256(data)));
        let report = delete_collected_files(
            &nopbai,
            &[
                "BaiLam.docx".to_string(),
                "~$iLam.docx".to_string(),
                "Nhom1/BangDiem.xlsx".to_string(),
                "DaDong.txt".to_string(),
            ],
            &[
                check(b"bai lam"),
                check(b"lock"),
                check(b"bang diem"),
                check(b"da dong"),
            ],
        );
        // Chỉ file đã đóng ứng dụng mới bị xóa; file chính còn khóa và
        // chính file khóa đều được giữ, kèm cảnh báo riêng.
        assert_eq!(report.deleted, vec!["DaDong.txt"], "{report:?}");
        assert_eq!(report.failed.len(), 3, "{report:?}");
        assert_eq!(report.warnings.len(), 3, "{report:?}");
        assert!(
            report.warnings.iter().all(|w| w.starts_with("Cảnh báo:")),
            "{:?}",
            report.warnings
        );
        assert!(nopbai.join("BaiLam.docx").exists());
        assert!(nopbai.join("~$iLam.docx").exists());
        assert!(nopbai.join("Nhom1").join("BangDiem.xlsx").exists());
        assert!(!nopbai.join("DaDong.txt").exists());

        // Đóng ứng dụng (file khóa biến mất) thì xóa được file chính.
        fs::remove_file(nopbai.join("~$iLam.docx")).unwrap();
        let report =
            delete_collected_files(&nopbai, &["BaiLam.docx".to_string()], &[check(b"bai lam")]);
        assert_eq!(report.deleted, vec!["BaiLam.docx"], "{report:?}");
        assert!(report.warnings.is_empty(), "{report:?}");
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
        assert_eq!(
            col.files.len(),
            1,
            "chỉ thu tệp thật trong NopBai: {:?}",
            col.files
        );
        assert_eq!(col.skipped_link_count, 1);

        let check = |data: &[u8]| (data.len() as u64, hex_encode(&sha256(data)));
        let report = delete_collected_files(
            &nopbai,
            &["Nhom1/bi_mat.txt".to_string()],
            &[check(b"ngoai")],
        );
        assert!(report.deleted.is_empty(), "{report:?}");
        assert!(
            outside.join("bi_mat.txt").exists(),
            "không xóa tệp ngoài qua junction/symlink trung gian"
        );
        // ensure_dir_under không tạo thư mục ở đích của liên kết trung gian.
        assert!(ensure_dir_under(&nopbai, &nopbai.join("Nhom1").join("con")).is_err());
        assert!(!outside.join("con").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn launch_app_rejects_python_inline_code_and_renamed_exe_paths() {
        assert!(
            build_launch_app_command("python", &["-c".into(), "print(1)".into()], false).is_err()
        );
        assert!(
            build_launch_app_command("pythonw.exe", &["-Ic".into(), "print(1)".into()], false)
                .is_err()
        );
        assert!(
            build_launch_app_command("python", &["-m".into(), "idlelib".into()], false).is_ok()
        );
        // Exe đổi tên ở Desktop: chặn ngay khi validate.
        assert!(
            validate_launch_request(r"C:\Users\hocsinh\Desktop\WINWORD.EXE", &[], false).is_err()
        );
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
            vec![
                "browser.exe",
                "chrome.exe",
                "WINWORD.EXE",
                "RobloxPlayerBeta.exe"
            ]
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

        let py =
            build_launch_app_command("python", &["-m".into(), "idlelib".into()], false).unwrap();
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
        for bad_arg in [
            "a&b",
            "x|y",
            "https://evil.example",
            "\\\\srv\\share",
            "%PATH%",
            "a;b",
        ] {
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

    #[test]
    fn reparse_tag_classification_allows_cloud_appexec_wof_only() {
        // Junction/symlink/tag lạ: chặn.
        assert!(reparse_tag_is_dangerous(0xA000_0003)); // MOUNT_POINT
        assert!(reparse_tag_is_dangerous(0xA000_000C)); // SYMLINK
        assert!(reparse_tag_is_dangerous(0x8000_000A)); // DFS
        assert!(reparse_tag_is_dangerous(0xDEAD_BEEF));
        // OneDrive cloud + biến thể 1..F, MSIX appexec, WOF: cho qua.
        assert!(!reparse_tag_is_dangerous(0x9000_001A));
        assert!(!reparse_tag_is_dangerous(0x9000_101A));
        assert!(!reparse_tag_is_dangerous(0x9000_F01A));
        assert!(!reparse_tag_is_dangerous(0x8000_001B)); // APPEXECLINK
        assert!(!reparse_tag_is_dangerous(0x8000_0017)); // WOF
    }

    #[test]
    fn protected_process_by_path_rejects_desktop_fakes() {
        assert!(is_protected_process_at(
            "explorer.exe",
            r"C:\Windows\explorer.exe"
        ));
        assert!(is_protected_process_at(
            "svchost.exe",
            r"C:\Windows\System32\svchost.exe"
        ));
        assert!(!is_protected_process_at(
            "explorer.exe",
            r"C:\Users\hocsinh\Desktop\explorer.exe"
        ));
        assert!(!is_protected_process_at(
            "svchost.exe",
            r"C:\Users\hocsinh\Desktop\windows\system32\svchost.exe"
        ));
        // Không đọc được đường dẫn: giữ bảo vệ theo tên.
        assert!(is_protected_process_at("lsass.exe", ""));
        assert!(is_protected_process_at(
            "UniKeyNT.exe",
            r"C:\Program Files (x86)\UniKey\UniKeyNT.exe"
        ));
        assert!(!is_protected_process_at(
            "UniKeyNT.exe",
            r"C:\Users\hocsinh\Downloads\UniKeyNT.exe"
        ));
    }

    #[test]
    fn close_all_fake_system_exe_killed_by_pid_never_by_image() {
        let candidates = vec![
            CloseCandidate {
                pid: Some(100),
                exe_name: "explorer.exe".into(),
                exe_path: r"C:\Windows\explorer.exe".into(),
            },
            CloseCandidate {
                pid: Some(200),
                exe_name: "explorer.exe".into(),
                exe_path: r"C:\Users\hocsinh\Desktop\explorer.exe".into(),
            },
            CloseCandidate {
                pid: None,
                exe_name: "svchost.exe".into(),
                exe_path: r"C:\Users\hocsinh\Desktop\svchost.exe".into(),
            },
            CloseCandidate {
                pid: Some(300),
                exe_name: "RobloxPlayerBeta.exe".into(),
                exe_path: r"C:\Users\hocsinh\AppData\Local\Roblox\RobloxPlayerBeta.exe".into(),
            },
        ];
        let plan = plan_close_all_student_apps_at(&candidates, &[], true);
        assert!(plan.commands.contains(&vec![
            "taskkill.exe".into(),
            "/F".into(),
            "/PID".into(),
            "200".into()
        ]));
        assert!(!plan
            .commands
            .iter()
            .any(|cmd| cmd.contains(&"explorer.exe".to_string())));
        assert!(plan
            .preserved_processes
            .contains(&"svchost.exe".to_string()));
        assert!(plan
            .processes_to_close
            .contains(&"RobloxPlayerBeta.exe".to_string()));
    }

    #[test]
    fn explorer_close_selects_only_real_explorer_file_windows() {
        let real = |hwnd: usize, class: &str| ExplorerWindowCandidate {
            hwnd,
            class_name: class.into(),
            pid: 100,
            exe_name: "explorer.exe".into(),
            exe_path: r"C:\Windows\explorer.exe".into(),
            visible: true,
        };
        let candidates = vec![
            real(1, "CabinetWClass"),
            real(2, "ExploreWClass"),
            real(2, "CabinetWClass"), // trùng HWND: chỉ đóng một lần
            real(3, "cabinetwclass"), // lớp không phân biệt hoa/thường
            // Shell của chính explorer thật: desktop/taskbar không bao
            // giờ bị đóng.
            real(4, "Progman"),
            real(5, "Shell_TrayWnd"),
            real(6, "WorkerW"),
            // Cửa sổ ẩn nội bộ của shell: không tính, không đóng.
            ExplorerWindowCandidate {
                visible: false,
                ..real(7, "CabinetWClass")
            },
            // Exe giả mạo explorer.exe ở Desktop mở cửa sổ cùng lớp:
            // không phải shell thật, không đóng theo đường này.
            ExplorerWindowCandidate {
                hwnd: 8,
                class_name: "CabinetWClass".into(),
                pid: 200,
                exe_name: "explorer.exe".into(),
                exe_path: r"C:\Users\hocsinh\Desktop\explorer.exe".into(),
                visible: true,
            },
            // explorer.exe ở ổ Windows giả / trong System32: không
            // phải %SystemRoot%\explorer.exe.
            ExplorerWindowCandidate {
                hwnd: 9,
                class_name: "CabinetWClass".into(),
                pid: 300,
                exe_name: "explorer.exe".into(),
                exe_path: r"D:\Windows\explorer.exe".into(),
                visible: true,
            },
            ExplorerWindowCandidate {
                hwnd: 10,
                class_name: "CabinetWClass".into(),
                pid: 400,
                exe_name: "explorer.exe".into(),
                exe_path: r"C:\Windows\System32\explorer.exe".into(),
                visible: true,
            },
            // Ứng dụng khác tự đăng ký lớp CabinetWClass: loại.
            ExplorerWindowCandidate {
                hwnd: 11,
                class_name: "CabinetWClass".into(),
                pid: 500,
                exe_name: "game.exe".into(),
                exe_path: r"C:\Windows\explorer.exe".into(),
                visible: true,
            },
            // Không đọc được đường dẫn exe: fail-closed, không đóng.
            ExplorerWindowCandidate {
                hwnd: 12,
                class_name: "CabinetWClass".into(),
                pid: 600,
                exe_name: "explorer.exe".into(),
                exe_path: String::new(),
                visible: true,
            },
        ];
        assert_eq!(
            select_explorer_windows_to_close(&candidates, r"c:\windows"),
            vec![1, 2, 3]
        );
        // SystemRoot ở ổ khác: chỉ explorer thật ở ổ đó mới khớp.
        assert!(is_real_explorer_process_at(
            "EXPLORER.EXE",
            r"D:\Windows\explorer.exe",
            r"d:\windows\"
        ));
        assert!(!is_real_explorer_process_at(
            "explorer.exe",
            r"C:\Windows\explorer.exe",
            r"d:\windows"
        ));
    }

    #[test]
    fn explorer_close_target_and_summary_are_honest() {
        for name in [
            "explorer.exe",
            "Explorer.EXE",
            " explorer ",
            "file explorer",
        ] {
            assert!(is_explorer_close_target(name), "{name}");
        }
        for name in ["WINWORD.EXE", "explorer.exe ", "svchost.exe", ""] {
            // "explorer.exe " có khoảng trắng cuối vẫn là explorer
            // sau trim; các tên còn lại không phải.
            assert_eq!(
                is_explorer_close_target(name),
                name == "explorer.exe ",
                "{name}"
            );
        }
        assert!(explorer_preserved(&["explorer.exe".to_string()]));
        assert!(explorer_preserved(&["File Explorer".to_string()]));
        assert!(!explorer_preserved(&["WINWORD.EXE".to_string()]));
        assert!(!explorer_preserved(&[]));
        // Đường giết tiến trình vẫn từ chối explorer.exe tuyệt đối.
        assert!(build_close_app_command("explorer.exe", true).is_err());
        assert!(validate_process_image_name("explorer.exe").is_err());

        let none = explorer_close_summary(&ExplorerCloseReport::default());
        assert!(none.contains("không có cửa sổ thư mục nào"), "{none}");
        assert!(
            none.contains("không đóng tiến trình explorer.exe/shell"),
            "{none}"
        );
        let done = explorer_close_summary(&ExplorerCloseReport {
            found: 3,
            posted: 3,
            post_failed: 0,
            remaining: 0,
        });
        assert!(done.contains("3/3"), "{done}");
        assert!(done.contains("còn lại 0"), "{done}");
        let partial = explorer_close_summary(&ExplorerCloseReport {
            found: 3,
            posted: 2,
            post_failed: 1,
            remaining: 1,
        });
        assert!(partial.contains("2/3"), "{partial}");
        assert!(partial.contains("còn lại 1"), "{partial}");
        assert!(partial.contains("chưa đóng được"), "{partial}");
        assert!(partial.contains("1 lệnh gửi không thành công"), "{partial}");
    }

    #[test]
    fn ensure_dir_under_matches_root_case_insensitively() {
        let root = temp_test_dir("ensure_case");
        let baitap = root.join("BaiTap");
        let dest = root.join("baitap").join("BaiTapTin7");
        let canon = ensure_dir_under(&baitap, &dest).unwrap();
        assert!(canon.ends_with("BaiTapTin7"));
        assert!(baitap.join("BaiTapTin7").is_dir());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn close_all_never_kills_own_pid_or_running_exe() {
        // MayTram cài trong hồ sơ người dùng/ProgramData: theo đường
        // dẫn thì trông như giả mạo, nhưng own PID + exe đang chạy
        // (watchdog cùng file, PID khác) tuyệt đối không bị đóng.
        // Bản MayTram giả ở Downloads vẫn đóng được theo PID.
        let own_exe = r"c:\users\hocsinh\appdata\local\qlpm-ai\maytram.exe";
        let candidates = vec![
            CloseCandidate {
                pid: Some(4242),
                exe_name: "MayTram.exe".into(),
                exe_path: r"C:\Users\hocsinh\AppData\Local\QLPM-AI\MayTram.exe".into(),
            },
            CloseCandidate {
                pid: Some(4243), // watchdog: cùng exe, PID khác
                exe_name: "MayTram.exe".into(),
                exe_path: r"C:\Users\hocsinh\AppData\Local\QLPM-AI\MayTram.exe".into(),
            },
            CloseCandidate {
                pid: Some(5000), // bản giả ở Downloads
                exe_name: "MayTram.exe".into(),
                exe_path: r"C:\Users\hocsinh\Downloads\MayTram.exe".into(),
            },
            CloseCandidate {
                pid: Some(6000),
                exe_name: "RobloxPlayerBeta.exe".into(),
                exe_path: r"C:\Users\hocsinh\AppData\Local\Roblox\RobloxPlayerBeta.exe".into(),
            },
        ];
        let plan =
            plan_close_all_student_apps_with_own(&candidates, &[], true, Some(4242), Some(own_exe));
        assert!(
            !plan
                .commands
                .iter()
                .any(|cmd| cmd.contains(&"4242".to_string()) || cmd.contains(&"4243".to_string())),
            "không đóng own/watchdog: {:?}",
            plan.commands
        );
        assert!(plan.commands.contains(&vec![
            "taskkill.exe".into(),
            "/F".into(),
            "/PID".into(),
            "5000".into()
        ]));
        assert_eq!(plan.preserved_processes.len(), 2);

        // Agent bị đổi tên thành browser.exe và không nằm trong danh
        // sách ứng viên: browser khác chỉ đóng theo PID, không /IM.
        let candidates = vec![
            CloseCandidate {
                pid: Some(7000),
                exe_name: "browser.exe".into(),
                exe_path: r"C:\Users\hocsinh\AppData\Local\CocCoc\Browser\Application\browser.exe"
                    .into(),
            },
            CloseCandidate {
                pid: None,
                exe_name: "browser.exe".into(),
                exe_path: String::new(),
            },
        ];
        let plan = plan_close_all_student_apps_with_own(
            &candidates,
            &[],
            true,
            Some(4242),
            Some(r"c:\qlpm-ai\browser.exe"),
        );
        assert_eq!(
            plan.commands,
            vec![vec![
                "taskkill.exe".to_string(),
                "/F".into(),
                "/PID".into(),
                "7000".into()
            ]]
        );
        assert!(plan
            .preserved_processes
            .contains(&"browser.exe".to_string()));

        // Tên trùng exe đang chạy, có PID nhưng không đọc được đường
        // dẫn: giữ lại, không giết theo PID mù.
        let candidates = vec![CloseCandidate {
            pid: Some(8000),
            exe_name: "browser.exe".into(),
            exe_path: String::new(),
        }];
        let plan = plan_close_all_student_apps_with_own(
            &candidates,
            &[],
            true,
            Some(4242),
            Some(r"c:\qlpm-ai\browser.exe"),
        );
        assert!(plan.commands.is_empty(), "{:?}", plan.commands);
        assert_eq!(plan.preserved_processes, vec!["browser.exe".to_string()]);

        // Tầng thực thi cũng chặn lệnh chạm chính agent.
        assert!(command_targets_own_process(
            &[
                "taskkill.exe".into(),
                "/F".into(),
                "/PID".into(),
                "4242".into()
            ],
            Some(4242),
            Some("MayTram.exe"),
        ));
        assert!(command_targets_own_process(
            &["taskkill.exe".into(), "/IM".into(), "browser.exe".into()],
            Some(4242),
            Some("browser.exe"),
        ));
        assert!(command_targets_own_process(
            &["taskkill.exe".into(), "/IM".into(), "MayTram.exe".into()],
            None,
            None,
        ));
        assert!(!command_targets_own_process(
            &[
                "taskkill.exe".into(),
                "/F".into(),
                "/PID".into(),
                "7000".into()
            ],
            Some(4242),
            Some("MayTram.exe"),
        ));
        // Đóng theo tên cũng từ chối tên exe đang chạy đã đổi tên.
        assert!(validate_process_image_name_with_own("browser.exe", Some("browser.exe")).is_err());
        assert!(validate_process_image_name_with_own("chrome.exe", Some("browser.exe")).is_ok());
    }

    #[test]
    fn anchored_system_and_drop_paths_reject_fakes() {
        // SystemRoot ở C:: D:\Windows là thư mục giả.
        assert!(is_anchored_system_path_with_root(
            r"c:\windows\system32\svchost.exe",
            r"c:\windows"
        ));
        assert!(is_anchored_system_path_with_root(
            r"c:\windows\explorer.exe",
            r"c:\windows"
        ));
        assert!(!is_anchored_system_path_with_root(
            r"d:\windows\system32\svchost.exe",
            r"c:\windows"
        ));
        assert!(!is_anchored_system_path_with_root(
            r"c:\windows\temp\svchost.exe",
            r"c:\windows"
        ));
        assert!(!is_anchored_system_path_with_root(
            r"c:\windows\evil\notepad.exe",
            r"c:\windows"
        ));
        assert!(!is_anchored_system_path_with_root(
            r"d:\program files\windows defender\msmpeng.exe",
            r"c:\windows"
        ));
        // SystemRoot thật ở D: thì ngược lại.
        assert!(is_anchored_system_path_with_root(
            r"d:\windows\system32\svchost.exe",
            r"d:\windows"
        ));
        assert!(!is_anchored_system_path_with_root(
            r"c:\windows\system32\svchost.exe",
            r"d:\windows"
        ));

        // Thư mục thả tệp mọi ổ + thư mục giả không lách được.
        for fake in [
            r"c:\temp\winword.exe",
            r"d:\downloads\winword.exe",
            r"d:\program files\microsoft office\root\office16\winword.exe",
            r"d:\windows\system32\winword.exe",
            r"c:\temp\users\hocsinh\appdata\local\programs\microsoft vs code\code.exe",
            r"d:\downloads\appdata\local\programs\microsoft vs code\code.exe",
            r"c:\users\hocsinh\downloads\appdata\local\programs\microsoft vs code\code.exe",
            r"c:\users\hocsinh\appdata\local\programs\code.exe",
            r"c:\users\hocsinh\appdata\roaming\code.exe",
            r"\\server\share\winword.exe",
            r"phanmem\winword.exe",
            r"d:\winword.exe",
            r"c:\programdata\winword.exe",
            r"c:\users\public\appdata\local\programs\microsoft vs code\code.exe",
            r"c:\users\hocsinh\appdata\local\programs\..\..\downloads\code.exe",
        ] {
            assert!(is_user_drop_path(fake), "{fake} phải là thư mục thả tệp");
        }
        for real in [
            r"c:\program files\microsoft office\root\office16\winword.exe",
            r"c:\users\hocsinh\appdata\local\programs\microsoft vs code\code.exe",
            r"c:\users\hocsinh\appdata\local\microsoft\windowsapps\notepad.exe",
            r"d:\phanmem\scratch 3\scratch 3.exe",
            r"c:\windows\system32\notepad.exe",
        ] {
            assert!(!is_user_drop_path(real), "{real} là vị trí cài đặt thật");
        }

        // LaunchApp tường minh cũng chặn các đường dẫn giả trên.
        for fake in [
            r"C:\Temp\WINWORD.EXE",
            r"D:\Downloads\WINWORD.EXE",
            r"C:\Temp\Users\hocsinh\AppData\Local\Programs\Microsoft VS Code\Code.exe",
        ] {
            assert!(validate_launch_request(fake, &[], false).is_err(), "{fake}");
        }
    }

    #[test]
    fn anchored_profile_windowsapps_rejects_dot_segments() {
        assert!(is_anchored_profile_windowsapps_path(
            r"c:\users\hocsinh\appdata\local\microsoft\windowsapps\notepad.exe"
        ));
        // Chuẩn hóa dấu `/`/chữ hoa trước khi xét.
        assert!(is_anchored_profile_windowsapps_path(
            "C:/Users/hocsinh/AppData/Local/Microsoft/WindowsApps/notepad.exe"
        ));
        for fake in [
            r"c:\users\hocsinh\appdata\local\microsoft\windowsapps\..\..\evil\notepad.exe",
            r"c:\users\hocsinh\appdata\local\microsoft\windowsapps\.\notepad.exe",
            r"c:\users\..\appdata\local\microsoft\windowsapps\notepad.exe",
            r"c:\users\hocsinh\appdata\local\microsoft\windowsapps\evil\notepad.exe",
            "c:/users/hocsinh/appdata/local/microsoft/windowsapps/../../evil/notepad.exe",
        ] {
            assert!(!is_anchored_profile_windowsapps_path(fake), "{fake}");
        }
    }

    #[test]
    fn reparse_tag_path_trailing_separator_trimmed() {
        let wide = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        let trimmed =
            |s: &str| String::from_utf16(trim_trailing_separators_wide(&wide(s))).unwrap();
        assert_eq!(
            trimmed(r"C:\Users\hocsinh\Desktop\NopBai\Nhom1\"),
            r"C:\Users\hocsinh\Desktop\NopBai\Nhom1"
        );
        assert_eq!(
            trimmed(r"C:\Users\hocsinh\Desktop\NopBai\\"),
            r"C:\Users\hocsinh\Desktop\NopBai"
        );
        assert_eq!(trimmed(r"C:\"), r"C:\");
        assert_eq!(trimmed(r"\\?\C:\"), r"\\?\C:\");
        assert_eq!(trimmed(r"\\server\share\"), r"\\server\share");
        assert_eq!(trimmed(r"C:\NopBai\bai.txt"), r"C:\NopBai\bai.txt");
    }

    #[test]
    fn verbatim_wide_path_converts_slashes_for_long_paths() {
        let wide = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        let text = |s: &str| String::from_utf16(&verbatim_wide_path(&wide(s))).unwrap();
        let long_dir = "a".repeat(230);
        // Ổ đĩa tuyệt đối >240: ghép \\?\ và đổi mọi / thành \.
        assert_eq!(
            text(&format!("C:/Users/hocsinh/{long_dir}/bai.txt")),
            format!(r"\\?\C:\Users\hocsinh\{long_dir}\bai.txt")
        );
        // UNC >240 (kể cả //server/share): \\?\UNC\ + đổi dấu.
        assert_eq!(
            text(&format!("\\\\server/share/{long_dir}/bai.txt")),
            format!(r"\\?\UNC\server\share\{long_dir}\bai.txt")
        );
        assert_eq!(
            text(&format!("//server/share/{long_dir}/bai.txt")),
            format!(r"\\?\UNC\server\share\{long_dir}\bai.txt")
        );
        // Device path >240 (\\.\ hoặc //./): giữ nguyên tiền tố thiết bị, đổi / thành \.
        assert_eq!(
            text(&format!(r"\\.\pipe/{long_dir}/chan")),
            format!(r"\\.\pipe\{long_dir}\chan")
        );
        // Đã verbatim sẵn: chỉ đổi dấu, không ghép thêm tiền tố.
        assert_eq!(
            text(&format!(r"\\?\C:/Users/{long_dir}/bai.txt")),
            format!(r"\\?\C:\Users\{long_dir}\bai.txt")
        );
        // Ngắn: giữ nguyên (kể cả dấu /), chỉ bỏ gạch cuối.
        assert_eq!(text("C:/Users/hocsinh/bai.txt"), "C:/Users/hocsinh/bai.txt");
        assert_eq!(
            text(r"C:\Users\hocsinh\NopBai\"),
            r"C:\Users\hocsinh\NopBai"
        );
        // Tương đối dài: không ghép verbatim (không hợp lệ).
        let relative = format!("{long_dir}/bai.txt");
        assert_eq!(text(&relative), relative);
    }

    #[test]
    fn collected_delete_share_mode_is_read_only() {
        // FILE_SHARE_READ, không chia sẻ ghi/xóa trong lúc hash/xóa.
        assert_eq!(COLLECTED_DELETE_SHARE_MODE, 0x1);
    }

    #[test]
    fn collect_and_delete_fail_closed_on_canonicalize_error() {
        let root = temp_test_dir("fail_closed");
        let missing = root.join("KhongTonTai");
        // Xóa: không canonicalize được NopBai -> không xóa, báo failed.
        let check = (3u64, hex_encode(&sha256(b"bai")));
        let report = delete_collected_files(&missing, &["Bai.txt".to_string()], &[check]);
        assert!(report.deleted.is_empty());
        assert_eq!(report.failed.len(), 1);
        assert!(
            report.failed[0].1.contains("fail-closed"),
            "{:?}",
            report.failed
        );
        // Thu: gốc không tồn tại -> Err, không thu lặng lẽ.
        assert!(collect_student_files(&missing, 1_000_000).is_err());

        // Đọc kiểm chứng: tệp ngoài gốc canonical bị từ chối.
        let nopbai = root.join("NopBai");
        fs::create_dir_all(&nopbai).unwrap();
        fs::write(nopbai.join("bai.txt"), b"bai").unwrap();
        let outside = root.join("ngoai.txt");
        fs::write(&outside, b"ngoai").unwrap();
        let canon_root = fs::canonicalize(&nopbai).unwrap();
        assert_eq!(
            read_collected_file_under_root(&canon_root, &nopbai.join("bai.txt"), 1024).unwrap(),
            b"bai"
        );
        assert!(read_collected_file_under_root(&canon_root, &outside, 1024).is_err());
        assert!(
            read_collected_file_under_root(&canon_root, &nopbai.join("khongco.txt"), 1024).is_err()
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, nopbai.join("lien-ket.txt")).unwrap();
            assert!(
                read_collected_file_under_root(&canon_root, &nopbai.join("lien-ket.txt"), 1024)
                    .is_err(),
                "không đọc theo symlink ra ngoài NopBai"
            );
        }
        let _ = fs::remove_dir_all(&root);
    }
}
