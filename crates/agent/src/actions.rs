//! Remote Teacher Actions executed on Student Workstations:
//! - Launch / Close applications
//! - Safe Clear Desktop (preserves shortcuts & archives student files with timestamp)
//! - Receive homework/exam files (path-traversal safe + D:\ fallback)
//! - Collect student homework files (enforces 500 MB safety cap)
//! - Remote Shutdown / Restart / Cancel power control

use qlpm_common::protocol::{ClearDesktopOptions, PowerAction, MAX_COLLECT_BYTES};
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
pub fn safe_join_filename(dest_dir: &Path, filename: &str) -> Result<PathBuf, String> {
    let candidate = Path::new(filename);
    let mut parts = candidate.components();
    match (parts.next(), parts.next()) {
        (Some(Component::Normal(base)), None) => Ok(dest_dir.join(base)),
        _ => Err(format!("Tên tệp không an toàn (chặn path traversal): '{filename}'")),
    }
}

/// Receive a file sent by the Teacher into `dest_dir` (auto-creates directory).
pub fn receive_teacher_file(dest_dir: &Path, filename: &str, data: &[u8]) -> Result<PathBuf, String> {
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Không tạo được thư mục đích '{}': {e}", dest_dir.display()))?;
    let target = safe_join_filename(dest_dir, filename)?;
    fs::write(&target, data)
        .map_err(|e| format!("Không lưu được tệp '{}': {e}", target.display()))?;
    Ok(target)
}

/// Recursively scan a student submission directory while strictly enforcing the 500 MB collection cap.
pub fn collect_student_files(source_dir: &Path, max_bytes: u64) -> Result<CollectFilesReport, String> {
    let limit = max_bytes.min(MAX_COLLECT_BYTES);
    if !source_dir.exists() {
        return Err(format!("Thư mục thu bài không tồn tại: {}", source_dir.display()));
    }

    let mut files = Vec::new();
    let mut total_bytes = 0u64;
    let mut truncated = false;
    let mut stack = vec![source_dir.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir)
            .map_err(|e| format!("Không đọc được thư mục '{}': {e}", dir.display()))?;
        for entry_res in entries {
            let entry = entry_res.map_err(|e| format!("Lỗi đọc mục trong thư mục thu bài: {e}"))?;
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file() {
                let sz = entry
                    .metadata()
                    .map_err(|e| format!("Lỗi đọc kích thước '{}': {e}", path.display()))?
                    .len();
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
    })
}

/// Build the exact Windows command line for Remote Power (Shutdown / Restart / Cancel).
pub fn build_power_command(action: &PowerAction) -> Vec<String> {
    match action {
        PowerAction::Shutdown { delay_secs, reason } => vec![
            "shutdown.exe".to_string(),
            "/s".to_string(),
            "/f".to_string(),
            "/t".to_string(),
            delay_secs.to_string(),
            "/c".to_string(),
            reason.clone(),
        ],
        PowerAction::Restart { delay_secs, reason } => vec![
            "shutdown.exe".to_string(),
            "/r".to_string(),
            "/f".to_string(),
            "/t".to_string(),
            delay_secs.to_string(),
            "/c".to_string(),
            reason.clone(),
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
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloseAllAppsPlan {
    pub processes_to_close: Vec<String>,
    pub preserved_processes: Vec<String>,
    pub commands: Vec<Vec<String>>,
}

/// Build the exact Windows command line for closing one app remotely.
pub fn build_close_app_command(process_name: &str, force: bool) -> Vec<String> {
    let mut args = vec!["taskkill.exe".to_string()];
    if force {
        args.push("/F".to_string());
    }
    args.push("/T".to_string());
    args.push("/IM".to_string());
    args.push(process_name.to_string());
    args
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

    let commands = to_close
        .iter()
        .map(|p| build_close_app_command(p, force))
        .collect();

    CloseAllAppsPlan {
        processes_to_close: to_close,
        preserved_processes: preserved,
        commands,
    }
}

/// Resolve friendly classroom app names (Word, Excel, PowerPoint, Paint, Scratch, Python...) to executables.
pub fn resolve_teaching_app_alias(program: &str) -> String {
    match program.trim().to_ascii_lowercase().as_str() {
        "word" | "winword" => "winword.exe".to_string(),
        "excel" => "excel.exe".to_string(),
        "powerpoint" | "ppt" => "powerpnt.exe".to_string(),
        "paint" => "mspaint.exe".to_string(),
        "notepad" => "notepad.exe".to_string(),
        "calc" | "calculator" => "calc.exe".to_string(),
        "scratch" | "scratch3" => "Scratch 3.exe".to_string(),
        "python" | "idle" => "pythonw.exe".to_string(),
        "chrome" => "chrome.exe".to_string(),
        "edge" => "msedge.exe".to_string(),
        other => {
            let _ = other;
            program.trim().to_string()
        }
    }
}

/// Build the Windows command line to launch 1 chosen application across student workstations.
pub fn build_launch_app_command(
    program: &str,
    args: &[String],
    maximize: bool,
) -> Result<Vec<String>, String> {
    let resolved = resolve_teaching_app_alias(program);
    if resolved.is_empty() {
        return Err("Tên hoặc đường dẫn ứng dụng cần mở không được để trống.".to_string());
    }
    let mut cmd = vec![
        "cmd.exe".to_string(),
        "/C".to_string(),
        "start".to_string(),
        String::new(),
    ];
    if maximize {
        cmd.push("/MAX".to_string());
    }
    cmd.push(resolved);
    for a in args {
        if !a.trim().is_empty() {
            cmd.push(a.trim().to_string());
        }
    }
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
    fn power_and_close_app_commands_are_exact() {
        let cmd = build_power_command(&PowerAction::Shutdown {
            delay_secs: 10,
            reason: "Giáo viên tắt máy cuối giờ".to_string(),
        });
        assert_eq!(cmd[0], "shutdown.exe");
        assert!(cmd.contains(&"/s".to_string()));
        assert!(cmd.contains(&"10".to_string()));

        let kill = build_close_app_command("WINWORD.EXE", true);
        assert_eq!(kill, vec!["taskkill.exe", "/F", "/T", "/IM", "WINWORD.EXE"]);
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
        let cmd = build_launch_app_command("word", &["D:\\BaiTap\\De1.docx".into()], true).unwrap();
        assert_eq!(cmd, vec!["cmd.exe", "/C", "start", "", "/MAX", "winword.exe", "D:\\BaiTap\\De1.docx"]);

        let py = build_launch_app_command("python", &["-m".into(), "idlelib".into()], false).unwrap();
        assert_eq!(py, vec!["cmd.exe", "/C", "start", "", "pythonw.exe", "-m", "idlelib"]);

        assert!(build_launch_app_command("   ", &[], false).is_err());
    }
}

