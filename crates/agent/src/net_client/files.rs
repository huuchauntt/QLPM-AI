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

pub(super) fn resolve_student_folder(
    paths: &StudentPaths,
    subdir: &str,
) -> Result<PathBuf, String> {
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

/// File khóa (owner/lock file) do ứng dụng văn phòng tạo cạnh file đang
/// mở: Word/Excel/PowerPoint dùng `~$...`, LibreOffice dùng
/// `.~lock.<tên file>#`. Đây không phải bài làm: không thu, không xóa,
/// và sự hiện diện của nó cũng không phải lỗi thu bài — nó chỉ cho biết
/// ứng dụng có thể còn đang mở (phần chưa lưu chưa nằm trên đĩa).
/// Nhận cả đường dẫn tương đối (`Nhom1/~$iLam.docx`) lẫn tên file thuần.
pub(crate) fn is_office_lock_file_name(name_or_relative_path: &str) -> bool {
    // Một định nghĩa duy nhất ở common để máy giáo viên (validate lúc
    // phát đề) và máy học sinh (thu/xóa) không lệch nhau.
    qlpm_common::exam::is_office_lock_file_name(name_or_relative_path)
}

/// Các tên file khóa có thể đi kèm một file chính trong cùng thư mục.
/// Office đặt tên owner file là `~$` + tên file bỏ hai ký tự đầu (ví dụ
/// `BaiLam.docx` → `~$iLam.docx`); một số bản/ứng dụng giữ nguyên tên
/// sau `~$`. LibreOffice dùng `.~lock.<tên file>#`. Dùng để chặn xóa
/// file chính khi ứng dụng còn đang mở file đó.
pub(crate) fn office_lock_file_names_for(main_file_name: &str) -> Vec<String> {
    let base = main_file_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(main_file_name)
        .trim();
    let mut names = vec![format!("~${base}"), format!(".~lock.{base}#")];
    let rest: String = base.chars().skip(2).collect();
    if !rest.is_empty() {
        let truncated = format!("~${rest}");
        if !names.contains(&truncated) {
            names.push(truncated);
        }
    }
    names
}

/// Cảnh báo tách riêng khỏi lỗi thu bài khi còn file khóa: lượt thu vẫn
/// trọn vẹn với bản đã lưu trên đĩa, nhưng học sinh/giáo viên cần biết
/// ứng dụng đang mở để lưu và đóng trước khi nộp/thu/chuyển máy, và
/// file chính sẽ được giữ lại trên máy học sinh tới khi ứng dụng đóng.
pub(crate) fn office_lock_warning(lock_relative_paths: &[String]) -> Option<String> {
    if lock_relative_paths.is_empty() {
        return None;
    }
    Some(format!(
        "Cảnh báo (không phải lỗi thu bài): ứng dụng đang mở file (còn file khóa {}). \
         Bản đã thu là bản đã lưu trên đĩa; hãy lưu file và đóng Word/Excel/PowerPoint/LibreOffice \
         trước khi nộp/thu/chuyển máy để không mất phần chưa lưu. File khóa không bị thu/xóa, \
         file chính được giữ lại trên máy học sinh cho tới khi ứng dụng đã đóng.",
        lock_relative_paths.join(", ")
    ))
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

#[cfg(test)]
mod office_lock_tests {
    use super::*;

    #[test]
    fn detects_office_and_libreoffice_lock_files_only() {
        for lock in [
            "~$iLam.docx",
            "~$BaiLam.docx",
            "~$angDiem.xlsx",
            "Nhom1/~$aiTrinhChieu.pptx",
            r"Nhom1\~$iLam.docx",
            ".~lock.BaiLam.docx#",
            ".~lock.BangDiem.ods#",
            "Nhom1/.~lock.BaiLam.odt#",
        ] {
            assert!(is_office_lock_file_name(lock), "{lock} phải là file khóa");
        }
        for main in [
            "BaiLam.docx",
            "BangDiem.xlsx",
            "BaiTrinhChieu.pptx",
            "~ghi-chu.docx",
            "$BaiLam.docx",
            ".~lock",
            "lock.BaiLam.docx",
            "BaiLam.docx#",
        ] {
            assert!(
                !is_office_lock_file_name(main),
                "{main} không phải file khóa"
            );
        }
    }

    #[test]
    fn lock_names_cover_office_truncation_and_libreoffice() {
        let names = office_lock_file_names_for("BaiLam.docx");
        assert!(names.contains(&"~$BaiLam.docx".to_string()));
        // Owner file thật của Word bỏ hai ký tự đầu của tên file.
        assert!(names.contains(&"~$iLam.docx".to_string()));
        assert!(names.contains(&".~lock.BaiLam.docx#".to_string()));
        for name in &names {
            assert!(is_office_lock_file_name(name), "{name}");
        }
    }

    #[test]
    fn warning_is_separate_from_collect_errors() {
        assert!(office_lock_warning(&[]).is_none());
        let warning = office_lock_warning(&["~$iLam.docx".to_string()]).unwrap();
        assert!(warning.contains("không phải lỗi thu bài"), "{warning}");
        assert!(warning.contains("lưu file và đóng"), "{warning}");
        assert!(
            warning.contains("trước khi nộp/thu/chuyển máy"),
            "{warning}"
        );
    }
}
