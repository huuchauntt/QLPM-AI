use super::*;

pub(super) fn safe_resolve_subdir(base: &Path, subdir: &str) -> Result<PathBuf, String> {
    let trimmed = subdir.trim();
    if trimmed.is_empty() || trimmed == "." {
        return Ok(base.to_path_buf());
    }
    if trimmed.contains('\\') {
        return Err(format!(
            "Đường dẫn thư mục con không an toàn (chặn path traversal): '{subdir}'"
        ));
    }
    let rel = Path::new(trimmed);
    let mut resolved = base.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::Normal(seg) => {
                if !is_safe_path_component(&seg.to_string_lossy()) {
                    return Err(format!(
                        "Tên thư mục con không an toàn: '{}' trong '{subdir}'",
                        seg.to_string_lossy()
                    ));
                }
                resolved.push(seg)
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "Đường dẫn thư mục con không an toàn (chặn path traversal): '{subdir}'"
                ));
            }
        }
    }
    Ok(resolved)
}

pub(super) fn resolve_student_folder(paths: &StudentPaths, subdir: &str) -> Result<PathBuf, String> {
    let trimmed = subdir.trim();
    // Đoạn đầu BaiTap/NopBai khớp không phân biệt hoa/thường và được
    // chuẩn hóa về đúng thư mục gốc: "baitap/BaiTapTin7" không tạo thư
    // mục "baitap" riêng (trên hệ tệp phân biệt hoa/thường) và không
    // lệch gốc kiểm tra ensure_dir_under.
    let (first, rest) = match trimmed.split_once('/') {
        Some((first, rest)) => (first, Some(rest)),
        None => (trimmed, None),
    };
    let known_root = if first.eq_ignore_ascii_case("BaiTap") {
        Some(&paths.baitap)
    } else if first.eq_ignore_ascii_case("NopBai") {
        Some(&paths.nopbai)
    } else {
        None
    };
    if let Some(root) = known_root {
        return match rest {
            None | Some("") => Ok(root.clone()),
            Some(rest) => safe_resolve_subdir(root, rest),
        };
    }
    if paths.is_override {
        let base = paths.desktop.parent().unwrap_or(&paths.desktop);
        safe_resolve_subdir(base, trimmed)
    } else {
        safe_resolve_subdir(&paths.desktop, trimmed)
    }
}

/// The allowed root a resolved student folder must stay under (after
/// symlink resolution): `BaiTap/...` -> the BaiTap folder, `NopBai/...`
/// -> NopBai, anything else -> Desktop (or the override base).
pub(super) fn student_folder_root(paths: &StudentPaths, subdir: &str) -> PathBuf {
    let first = subdir.trim().split('/').next().unwrap_or_default();
    if first.eq_ignore_ascii_case("BaiTap") {
        paths.baitap.clone()
    } else if first.eq_ignore_ascii_case("NopBai") {
        paths.nopbai.clone()
    } else if paths.is_override {
        paths
            .desktop
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| paths.desktop.clone())
    } else {
        paths.desktop.clone()
    }
}

pub(super) fn violation_code(cat: &ViolationCategory) -> u8 {
    match cat {
        ViolationCategory::SensitiveAdultOrViolence => 1,
        ViolationCategory::GameEmulator => 2,
        ViolationCategory::BlockedGame => 3,
        ViolationCategory::CocCocBackgroundBypass => 4,
        ViolationCategory::BlockedWebsite => 5,
        ViolationCategory::TamperAttempt => 6,
    }
}

