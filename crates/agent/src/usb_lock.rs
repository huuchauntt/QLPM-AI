//! Khóa/mở USB lưu trữ thật trên máy học sinh (không còn mô phỏng UI).
//!
//! Cơ chế Windows dùng ở đây, theo đúng thứ tự ưu tiên:
//! 1. **Bắt buộc** — policy `RemovableStorageDevices` trong HKCU của tài
//!    khoản học sinh đang đăng nhập:
//!    `HKCU\Software\Policies\Microsoft\Windows\RemovableStorageDevices\
//!    {53f5630d-b6bf-11d0-94f2-00a0c91efb8b}` (GUID lớp đĩa tháo rời) với
//!    `Deny_Read=1`, `Deny_Write=1`. Agent chạy trong phiên học sinh nên
//!    ghi HKCU không cần quyền quản trị.
//! 2. **Thử thêm khi có quyền** — `HKLM\SYSTEM\CurrentControlSet\Services\
//!    USBSTOR` `Start=4` (tắt driver USB mass storage cho mọi tài khoản).
//!    Thiếu quyền quản trị thì bước này lỗi "Access is denied": đó là
//!    cảnh báo trong ack, không làm hỏng khóa HKCU đã kiểm chứng.
//!
//! An toàn/hoàn nguyên:
//! - Trước khi ghi, giá trị cũ của mọi mục (kể cả "chưa có giá trị") được
//!   sao lưu vào `logs/qlpm_usb_lock_state.tsv` cạnh config (thư mục
//!   `logs` là nơi duy nhất agent ghi được với ACL cài đặt hiện tại).
//!   File trạng thái ghi **trước** khi sửa registry, nên agent/máy tắt
//!   giữa chừng vẫn còn bản sao lưu để mở khóa/hoàn nguyên.
//! - Sau khi ghi luôn đọc lại registry để kiểm chứng; chỉ khi
//!   `Deny_Read`/`Deny_Write` đọc lại đúng `1` mới báo khóa thành công.
//!   Ghi lỗi hoặc kiểm chứng lệch thì rollback theo bản sao lưu và ack
//!   `ok=false` kèm lý do thật — không bao giờ báo thành công giả.
//! - Mở khóa khôi phục đúng giá trị gốc (giá trị vốn không có thì xóa
//!   lại), kể cả `USBSTOR Start` nếu QLPM đã đổi được nó. Nếu chính sách
//!   gốc của trường vốn đã `Deny=1` từ trước, mở khóa xong USB vẫn khóa
//!   theo chính sách gốc và ack nói rõ điều đó thay vì báo "đã mở".
//! - Trạng thái khóa lưu bền vững: agent khởi động lại (kể cả học sinh
//!   khác đăng nhập, HKCU khác) tự áp lại nếu đang khóa.
//!
//! Giới hạn thật, ghi rõ trong ack/docs: USB **đã cắm từ trước** khi khóa
//! có thể vẫn dùng được cho tới khi rút ra cắm lại (policy áp dụng khi
//! thiết bị được nhận diện); khóa HKCU theo từng tài khoản và học sinh
//! biết sửa registry của chính mình có thể gỡ policy HKCU — lớp cứng cho
//! mọi tài khoản là `USBSTOR Start=4` khi agent có quyền quản trị.

#[cfg(windows)]
use crate::coccoc_lock::parse_reg_query_value;
use crate::coccoc_lock::{
    parse_registry_backup_with, serialize_registry_backup, write_file_atomic, RegistryBackupEntry,
};
use std::path::{Path, PathBuf};

pub const USB_STATE_FILE_NAME: &str = "qlpm_usb_lock_state.tsv";
/// GUID lớp thiết bị đĩa tháo rời (removable disk) trong policy
/// RemovableStorageDevices.
pub const REMOVABLE_DISK_GUID: &str = "{53f5630d-b6bf-11d0-94f2-00a0c91efb8b}";
pub const HKCU_REMOVABLE_KEY: &str = r"HKCU\Software\Policies\Microsoft\Windows\RemovableStorageDevices\{53f5630d-b6bf-11d0-94f2-00a0c91efb8b}";
pub const HKLM_USBSTOR_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\USBSTOR";

/// Một mục registry của khóa USB. `required=false` là lớp tăng cường
/// USBSTOR: lỗi do thiếu quyền chỉ là cảnh báo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbRegEntry {
    pub hive_key: &'static str,
    pub value_name: &'static str,
    pub lock_data: &'static str, // REG_DWORD decimal khi khóa
    pub required: bool,
}

pub fn usb_lock_entries() -> Vec<UsbRegEntry> {
    vec![
        UsbRegEntry {
            hive_key: HKCU_REMOVABLE_KEY,
            value_name: "Deny_Read",
            lock_data: "1",
            required: true,
        },
        UsbRegEntry {
            hive_key: HKCU_REMOVABLE_KEY,
            value_name: "Deny_Write",
            lock_data: "1",
            required: true,
        },
        UsbRegEntry {
            hive_key: HKLM_USBSTOR_KEY,
            value_name: "Start",
            lock_data: "4",
            required: false,
        },
    ]
}

/// Allowlist chặt cho tệp trạng thái/sao lưu USB: chỉ đúng ba mục
/// (hive_key, value_name) QLPM tự ghi. Khóa ngoài danh sách trong tệp
/// (bị sửa/thay) làm parse thất bại và không được khôi phục.
pub fn is_allowed_usb_backup_entry(hive_key: &str, value_name: &str) -> bool {
    usb_lock_entries()
        .iter()
        .any(|e| e.hive_key == hive_key && e.value_name == value_name)
}

/// Ràng buộc kiểu + dữ liệu sao lưu USB theo đúng mục: cả ba mục đều
/// REG_DWORD, `Deny_Read`/`Deny_Write` chỉ 0/1, `USBSTOR Start` chỉ
/// 0..=4 (kiểu khởi động dịch vụ). Tệp trạng thái bị sửa không khôi
/// phục được kiểu/dữ liệu tùy ý vào các khóa này. `(None, None)` =
/// giá trị vốn không có; cặp lệch bị từ chối.
pub fn is_valid_usb_backup_entry(
    hive_key: &str,
    value_name: &str,
    value_type: Option<&str>,
    value_data: Option<&str>,
) -> bool {
    if !is_allowed_usb_backup_entry(hive_key, value_name) {
        return false;
    }
    let (ty, data) = match (value_type, value_data) {
        (None, None) => return true,
        (Some(ty), Some(data)) => (ty, data),
        _ => return false,
    };
    if ty != "REG_DWORD" {
        return false;
    }
    match dword_value(data) {
        Some(v) if value_name == "Start" => v <= 4,
        Some(v) => v <= 1,
        None => false,
    }
}

fn is_valid_usb_backup(e: &RegistryBackupEntry) -> bool {
    is_valid_usb_backup_entry(
        &e.hive_key,
        &e.value_name,
        e.value_type.as_deref(),
        e.value_data.as_deref(),
    )
}

/// Trạng thái bền vững: đang khóa hay không + giá trị gốc trước khi khóa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbLockState {
    pub locked: bool,
    pub backup: Vec<RegistryBackupEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbLockOutcome {
    /// Trạng thái mong muốn đã đạt và đã kiểm chứng chưa.
    pub ok: bool,
    /// Trạng thái khóa thật đã kiểm chứng sau thao tác.
    pub locked: bool,
    pub summary: String,
    /// Lý do lỗi/cảnh báo ngắn cho `usb_lock_error` ("" khi sạch).
    pub error: String,
}

/// Đường dẫn file trạng thái: `logs/` cạnh config agent (nơi agent ghi
/// được), hoặc trong workdir khi chạy test/`--workdir`.
pub fn usb_state_path(workdir_override: Option<&Path>) -> PathBuf {
    if let Some(dir) = workdir_override {
        return dir.join("logs").join(USB_STATE_FILE_NAME);
    }
    if let Some(cfg) = std::env::var_os("QLPM_AGENT_CONFIG") {
        let cfg = PathBuf::from(cfg);
        if let Some(dir) = cfg.parent() {
            if !dir.as_os_str().is_empty() {
                return dir.join("logs").join(USB_STATE_FILE_NAME);
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("logs").join(USB_STATE_FILE_NAME);
        }
    }
    std::env::temp_dir().join(USB_STATE_FILE_NAME)
}

pub fn serialize_state(state: &UsbLockState) -> String {
    let mut out = String::from("# QLPM-AI USB lock state v1\n");
    out.push_str(&format!("locked={}\n", if state.locked { 1 } else { 0 }));
    out.push_str(&serialize_registry_backup(&state.backup));
    out
}

pub fn parse_state(raw: &str) -> Result<UsbLockState, String> {
    let mut locked: Option<bool> = None;
    let mut backup_lines: Vec<&str> = Vec::new();
    for line in raw.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(value) = line.strip_prefix("locked=") {
            locked = Some(match value.trim() {
                "1" | "true" => true,
                "0" | "false" => false,
                other => {
                    return Err(format!(
                        "Dòng locked trong file trạng thái USB không hợp lệ: '{other}'"
                    ))
                }
            });
        } else {
            backup_lines.push(line);
        }
    }
    let locked = locked.ok_or_else(|| {
        "File trạng thái USB thiếu dòng locked= (file hỏng hoặc của phiên bản khác)".to_string()
    })?;
    let backup = parse_registry_backup_with(
        &backup_lines.join("\n"),
        is_valid_usb_backup_entry,
        usb_lock_entries().len(),
    )?;
    Ok(UsbLockState { locked, backup })
}

pub fn load_state(path: &Path) -> Result<Option<UsbLockState>, String> {
    match std::fs::read_to_string(path) {
        Ok(raw) => parse_state(&raw).map(Some).map_err(|e| {
            format!(
                "File trạng thái khóa USB '{}' không hợp lệ ({e}) — không tự ý sửa registry để tránh mất giá trị gốc.",
                path.display()
            )
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!(
            "Không đọc được file trạng thái khóa USB '{}': {e}",
            path.display()
        )),
    }
}

fn save_state(path: &Path, state: &UsbLockState) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "Không tạo được thư mục trạng thái USB '{}': {e}",
                    parent.display()
                )
            })?;
        }
    }
    write_file_atomic(path, &serialize_state(state)).map_err(|e| {
        format!(
            "Không lưu được file trạng thái khóa USB '{}': {e}",
            path.display()
        )
    })
}

/// Gộp bản sao lưu: mục đã có trong bản sao lưu cũ giữ nguyên giá trị gốc
/// đầu tiên (khóa lại/áp lại không ghi đè gốc bằng giá trị đã khóa); mục
/// chưa có thì chụp giá trị hiện tại (`None` = chưa có giá trị).
pub fn merge_backup(
    existing: &[RegistryBackupEntry],
    current: &[(String, String, Option<(String, String)>)],
) -> Vec<RegistryBackupEntry> {
    let mut out: Vec<RegistryBackupEntry> = existing
        .iter()
        .filter(|e| is_valid_usb_backup(e))
        .cloned()
        .collect();
    for (key, name, value) in current {
        let covered = out
            .iter()
            .any(|e| &e.hive_key == key && &e.value_name == name);
        if !covered && is_allowed_usb_backup_entry(key, name) {
            // Giá trị hiện tại sai kiểu/khoảng theo mục (đặt lạ từ
            // trước) ghi nhận như chưa có: mở khóa xóa giá trị QLPM
            // thay vì sao lưu thứ parse sẽ từ chối làm kẹt trạng thái.
            let (value_type, value_data) = match value {
                Some((ty, data)) if is_valid_usb_backup_entry(key, name, Some(ty), Some(data)) => {
                    (Some(ty.clone()), Some(data.clone()))
                }
                _ => (None, None),
            };
            out.push(RegistryBackupEntry {
                hive_key: key.clone(),
                value_name: name.clone(),
                value_type,
                value_data,
            });
        }
    }
    out
}

/// Một bước hoàn nguyên khi mở khóa/rollback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreAction {
    Set {
        hive_key: String,
        value_name: String,
        value_type: String,
        value_data: String,
    },
    Delete {
        hive_key: String,
        value_name: String,
    },
}

/// Kế hoạch hoàn nguyên từ bản sao lưu. Không có bản sao lưu (file trạng
/// thái mất) thì chỉ gỡ hai giá trị Deny của QLPM ở HKCU và **không đụng**
/// `USBSTOR Start` vì không biết giá trị gốc của trường.
pub fn restore_plan(backup: &[RegistryBackupEntry]) -> Vec<RestoreAction> {
    if backup.is_empty() {
        return usb_lock_entries()
            .into_iter()
            .filter(|e| e.required)
            .map(|e| RestoreAction::Delete {
                hive_key: e.hive_key.to_string(),
                value_name: e.value_name.to_string(),
            })
            .collect();
    }
    backup
        .iter()
        .filter(|e| is_valid_usb_backup(e))
        .map(|e| match (&e.value_type, &e.value_data) {
            (Some(ty), Some(data)) => RestoreAction::Set {
                hive_key: e.hive_key.clone(),
                value_name: e.value_name.clone(),
                value_type: ty.clone(),
                value_data: data.clone(),
            },
            _ => RestoreAction::Delete {
                hive_key: e.hive_key.clone(),
                value_name: e.value_name.clone(),
            },
        })
        .collect()
}

fn dword_value(data: &str) -> Option<u32> {
    let data = data.trim();
    if let Some(hex) = data.strip_prefix("0x").or_else(|| data.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        data.parse::<u32>().ok()
    }
}

/// Kiểm chứng đọc lại sau khi khóa. Trả `(lỗi_bắt_buộc, cảnh_báo)`:
/// mục bắt buộc lệch/thiếu là lỗi; USBSTOR chưa đổi được chỉ là cảnh báo.
pub fn verify_locked(
    readback: &[(String, String, Option<(String, String)>)],
) -> (Vec<String>, Vec<String>) {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    for entry in usb_lock_entries() {
        let current = readback
            .iter()
            .find(|(k, n, _)| k == entry.hive_key && n == entry.value_name)
            .and_then(|(_, _, v)| v.as_ref());
        let want: u32 = entry.lock_data.parse().unwrap_or(0);
        let ok = current
            .map(|(ty, data)| ty == "REG_DWORD" && dword_value(data) == Some(want))
            .unwrap_or(false);
        if !ok {
            let got = current
                .map(|(ty, data)| format!("{ty} {data}"))
                .unwrap_or_else(|| "chưa có giá trị".to_string());
            let msg = format!(
                "{}\\{} đọc lại là {got}, cần REG_DWORD {}",
                entry.hive_key, entry.value_name, entry.lock_data
            );
            if entry.required {
                errors.push(msg);
            } else {
                warnings.push(msg);
            }
        }
    }
    (errors, warnings)
}

/// Đang khóa thật theo đọc lại registry (cả Deny_Read và Deny_Write = 1).
pub fn readback_is_locked(readback: &[(String, String, Option<(String, String)>)]) -> bool {
    let (errors, _) = verify_locked(readback);
    errors.is_empty()
}

const REPLUG_NOTE: &str = "USB đã cắm từ trước có thể cần rút ra cắm lại mới áp dụng thay đổi.";

// ---------------------------------------------------------------------------
// Thực thi registry Windows (reg.exe, mảng argument, kiểm tra mã thoát)
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod exec {
    use super::*;
    use crate::win_os::run_hidden_command;

    pub fn reg_query(hive_key: &str, value_name: &str) -> Option<(String, String)> {
        let out = run_hidden_command(
            "reg.exe",
            &[
                "query".into(),
                hive_key.into(),
                "/v".into(),
                value_name.into(),
            ],
        )
        .ok()?;
        parse_reg_query_value(&out, value_name)
    }

    pub fn readback() -> Vec<(String, String, Option<(String, String)>)> {
        usb_lock_entries()
            .iter()
            .map(|e| {
                (
                    e.hive_key.to_string(),
                    e.value_name.to_string(),
                    reg_query(e.hive_key, e.value_name),
                )
            })
            .collect()
    }

    fn reg_add(
        hive_key: &str,
        value_name: &str,
        value_type: &str,
        value_data: &str,
    ) -> Result<(), String> {
        run_hidden_command(
            "reg.exe",
            &[
                "add".into(),
                hive_key.into(),
                "/v".into(),
                value_name.into(),
                "/t".into(),
                value_type.into(),
                "/d".into(),
                value_data.into(),
                "/f".into(),
            ],
        )
        .map(|_| ())
        .map_err(|e| format!("reg add {hive_key}\\{value_name} thất bại: {e}"))
    }

    fn reg_delete_value(hive_key: &str, value_name: &str) -> Result<(), String> {
        if reg_query(hive_key, value_name).is_none() {
            return Ok(());
        }
        run_hidden_command(
            "reg.exe",
            &[
                "delete".into(),
                hive_key.into(),
                "/v".into(),
                value_name.into(),
                "/f".into(),
            ],
        )
        .map(|_| ())
        .map_err(|e| format!("reg delete {hive_key}\\{value_name} thất bại: {e}"))
    }

    pub fn run_restore(backup: &[RegistryBackupEntry]) -> Vec<String> {
        let mut errors = Vec::new();
        for action in restore_plan(backup) {
            let res = match &action {
                RestoreAction::Set {
                    hive_key,
                    value_name,
                    value_type,
                    value_data,
                } => reg_add(hive_key, value_name, value_type, value_data),
                RestoreAction::Delete {
                    hive_key,
                    value_name,
                } => reg_delete_value(hive_key, value_name),
            };
            if let Err(e) = res {
                errors.push(e);
            }
        }
        errors
    }

    pub fn lock(path: &Path, existing: Option<UsbLockState>) -> UsbLockOutcome {
        let current = readback();
        let backup = merge_backup(
            existing
                .as_ref()
                .map(|s| s.backup.as_slice())
                .unwrap_or(&[]),
            &current,
        );
        // Ghi trạng thái + sao lưu TRƯỚC khi sửa registry: tắt máy giữa
        // chừng vẫn hoàn nguyên được; ghi không được thì không sửa gì.
        if let Err(e) = save_state(
            path,
            &UsbLockState {
                locked: true,
                backup: backup.clone(),
            },
        ) {
            return UsbLockOutcome {
                ok: false,
                locked: readback_is_locked(&current),
                summary: format!("Khóa USB thất bại, chưa sửa registry: {e}"),
                error: e,
            };
        }

        let mut warnings: Vec<String> = Vec::new();
        for entry in usb_lock_entries() {
            if let Err(e) = reg_add(
                entry.hive_key,
                entry.value_name,
                "REG_DWORD",
                entry.lock_data,
            ) {
                if entry.required {
                    let rb_errors = run_restore(&backup);
                    let locked_now = readback_is_locked(&readback());
                    let error = format!(
                        "{e}{}",
                        if rb_errors.is_empty() {
                            "; đã rollback về giá trị gốc".to_string()
                        } else {
                            format!("; rollback cũng lỗi: {}", rb_errors.join("; "))
                        }
                    );
                    if rb_errors.is_empty() && !locked_now {
                        let _ = std::fs::remove_file(path);
                    }
                    return UsbLockOutcome {
                        ok: false,
                        locked: locked_now,
                        summary: format!("Khóa USB thất bại: {error}"),
                        error,
                    };
                }
                warnings.push(format!(
                    "chưa ghi được USBSTOR Start=4 (thường do thiếu quyền quản trị): {e}"
                ));
            }
        }

        let after = readback();
        let (errors, verify_warnings) = verify_locked(&after);
        if !errors.is_empty() {
            let rb_errors = run_restore(&backup);
            let locked_now = readback_is_locked(&readback());
            let error = format!(
                "đọc lại registry không khớp sau khi khóa: {}{}",
                errors.join("; "),
                if rb_errors.is_empty() {
                    "; đã rollback về giá trị gốc".to_string()
                } else {
                    format!("; rollback cũng lỗi: {}", rb_errors.join("; "))
                }
            );
            if rb_errors.is_empty() && !locked_now {
                let _ = std::fs::remove_file(path);
            }
            return UsbLockOutcome {
                ok: false,
                locked: locked_now,
                summary: format!("Khóa USB thất bại: {error}"),
                error,
            };
        }
        for w in verify_warnings {
            if !warnings.iter().any(|x| x.contains("USBSTOR")) {
                warnings.push(format!("lớp USBSTOR chưa đạt: {w}"));
            }
        }
        let usbstor_locked = after.iter().any(|(k, n, v)| {
            k == HKLM_USBSTOR_KEY
                && n == "Start"
                && v.as_ref()
                    .map(|(ty, data)| ty == "REG_DWORD" && dword_value(data) == Some(4))
                    .unwrap_or(false)
        });
        let mut summary = format!(
            "Đã khóa USB lưu trữ: policy RemovableStorageDevices Deny_Read=1, Deny_Write=1 đã ghi và đọc lại kiểm chứng{}",
            if usbstor_locked {
                "; USBSTOR Start=4 (khóa cho mọi tài khoản)"
            } else {
                " cho tài khoản học sinh hiện tại"
            }
        );
        if !warnings.is_empty() {
            summary.push_str(&format!("; cảnh báo: {}", warnings.join("; ")));
        }
        summary.push_str(&format!(". {REPLUG_NOTE}"));
        UsbLockOutcome {
            ok: true,
            locked: true,
            summary,
            error: warnings.join("; "),
        }
    }

    pub fn unlock(path: &Path, existing: Option<UsbLockState>) -> UsbLockOutcome {
        let backup = existing
            .as_ref()
            .map(|s| s.backup.clone())
            .unwrap_or_default();
        let had_backup = !backup.is_empty();
        let errors = run_restore(&backup);
        let after = readback();
        let locked_now = readback_is_locked(&after);
        if !errors.is_empty() {
            let error = errors.join("; ");
            // Giữ file trạng thái để lần mở khóa sau thử lại đúng bản sao lưu.
            return UsbLockOutcome {
                ok: false,
                locked: locked_now,
                summary: format!(
                    "Mở khóa USB chưa hoàn tất (đã thử hoàn nguyên giá trị gốc): {error}"
                ),
                error,
            };
        }
        // Hoàn nguyên sạch: QLPM không còn giữ khóa, bỏ file trạng thái để
        // lần khóa sau chụp lại giá trị gốc mới nhất.
        let _ = std::fs::remove_file(path);
        if locked_now {
            // Giá trị gốc của trường vốn đã Deny=1: hoàn nguyên đúng gốc
            // nên USB vẫn khóa theo chính sách sẵn có, không phải QLPM.
            let error =
                "giá trị gốc trước khi QLPM khóa đã là Deny_Read/Deny_Write=1 (chính sách sẵn có của trường) nên USB vẫn khóa theo chính sách gốc"
                    .to_string();
            return UsbLockOutcome {
                ok: false,
                locked: true,
                summary: format!("Đã hoàn nguyên giá trị gốc của khóa USB nhưng {error}."),
                error,
            };
        }
        UsbLockOutcome {
            ok: true,
            locked: false,
            summary: format!(
                "Đã mở khóa USB lưu trữ: {}đã đọc lại kiểm chứng Deny_Read/Deny_Write không còn khóa. {REPLUG_NOTE}",
                if had_backup {
                    "đã khôi phục đúng giá trị registry gốc (kể cả USBSTOR nếu QLPM đã đổi), "
                } else {
                    "không có bản sao lưu nên chỉ gỡ hai giá trị Deny của QLPM ở HKCU, không đụng USBSTOR, "
                }
            ),
            error: String::new(),
        }
    }
}

/// Áp dụng khóa/mở USB. `execute_os=false` là chế độ dry-run của test:
/// chỉ lưu trạng thái vào file, ack ghi rõ chưa ghi registry Windows.
/// `execute_os=true` ngoài Windows là lỗi thật, không báo thành công giả.
pub fn apply_usb_lock(path: &Path, locked: bool, execute_os: bool) -> UsbLockOutcome {
    let existing = match load_state(path) {
        Ok(state) => state,
        Err(e) => {
            return UsbLockOutcome {
                ok: false,
                locked: existing_locked_hint(path),
                summary: format!(
                    "{} USB thất bại: {e}",
                    if locked { "Khóa" } else { "Mở khóa" }
                ),
                error: e,
            }
        }
    };

    if !execute_os {
        // Dry-run: mô phỏng đúng vòng trạng thái bền vững để test phiên,
        // nhưng summary nói rõ chưa chạm registry.
        let backup = existing
            .as_ref()
            .map(|s| s.backup.clone())
            .unwrap_or_default();
        let res = if locked {
            save_state(
                path,
                &UsbLockState {
                    locked: true,
                    backup,
                },
            )
        } else {
            match std::fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("Không xóa được file trạng thái USB: {e}")),
            }
        };
        return match res {
            Ok(()) => UsbLockOutcome {
                ok: true,
                locked,
                summary: format!(
                    "[Dry-run] {} USB lưu trữ: đã lưu trạng thái bền vững, chưa ghi registry Windows (chế độ kiểm thử). {REPLUG_NOTE}",
                    if locked { "Đã khóa" } else { "Đã mở khóa" }
                ),
                error: String::new(),
            },
            Err(e) => UsbLockOutcome {
                ok: false,
                locked: existing.map(|s| s.locked).unwrap_or(false),
                summary: format!("{} USB thất bại: {e}", if locked { "Khóa" } else { "Mở khóa" }),
                error: e,
            },
        };
    }

    #[cfg(windows)]
    {
        if locked {
            exec::lock(path, existing)
        } else {
            exec::unlock(path, existing)
        }
    }
    #[cfg(not(windows))]
    {
        let _ = existing;
        let error =
            "Khóa USB chỉ thực thi được trên Windows (policy RemovableStorageDevices/USBSTOR); máy này không phải Windows nên chưa khóa/mở được gì."
                .to_string();
        UsbLockOutcome {
            ok: false,
            locked: existing_locked_hint(path),
            summary: error.clone(),
            error,
        }
    }
}

fn existing_locked_hint(path: &Path) -> bool {
    load_state(path)
        .ok()
        .flatten()
        .map(|s| s.locked)
        .unwrap_or(false)
}

/// Trạng thái hiện tại để báo về máy giáo viên khi kết nối: `(locked, error)`.
/// Trên Windows đọc lại registry thật; trạng thái đã lưu là khóa mà registry
/// chưa khóa (học sinh gỡ policy/lỗi áp dụng) thì báo kèm lỗi rõ ràng.
pub fn current_status(path: &Path, execute_os: bool) -> (bool, String) {
    let state = match load_state(path) {
        Ok(state) => state,
        Err(e) => return (false, e),
    };
    let saved_locked = state.as_ref().map(|s| s.locked).unwrap_or(false);
    if !execute_os {
        return (saved_locked, String::new());
    }
    #[cfg(windows)]
    {
        let locked_now = readback_is_locked(&exec::readback());
        if saved_locked && !locked_now {
            (
                false,
                "trạng thái đã lưu là đang khóa USB nhưng đọc lại registry chưa thấy Deny_Read/Deny_Write=1 (chưa áp dụng được hoặc policy đã bị gỡ); agent sẽ thử áp lại"
                    .to_string(),
            )
        } else {
            (locked_now, String::new())
        }
    }
    #[cfg(not(windows))]
    {
        (
            saved_locked,
            "khóa USB chỉ kiểm chứng được trên Windows".to_string(),
        )
    }
}

/// Áp lại khóa đã lưu khi agent khởi động/kết nối lại (học sinh khác đăng
/// nhập có HKCU khác nên policy phải ghi lại). `None` khi không đang khóa.
pub fn reapply_saved_usb_lock(path: &Path, execute_os: bool) -> Option<UsbLockOutcome> {
    match load_state(path) {
        Ok(Some(state)) if state.locked => Some(apply_usb_lock(path, true, execute_os)),
        Ok(_) => None,
        Err(e) => Some(UsbLockOutcome {
            ok: false,
            locked: false,
            summary: format!("Không áp lại được khóa USB đã lưu: {e}"),
            error: e,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_state_path(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir()
            .join(format!("qlpm_usb_{tag}_{nanos}"))
            .join("logs")
            .join(USB_STATE_FILE_NAME)
    }

    fn current(
        deny_read: Option<(&str, &str)>,
        deny_write: Option<(&str, &str)>,
        usbstor: Option<(&str, &str)>,
    ) -> Vec<(String, String, Option<(String, String)>)> {
        let conv = |v: Option<(&str, &str)>| v.map(|(t, d)| (t.to_string(), d.to_string()));
        vec![
            (
                HKCU_REMOVABLE_KEY.to_string(),
                "Deny_Read".to_string(),
                conv(deny_read),
            ),
            (
                HKCU_REMOVABLE_KEY.to_string(),
                "Deny_Write".to_string(),
                conv(deny_write),
            ),
            (
                HKLM_USBSTOR_KEY.to_string(),
                "Start".to_string(),
                conv(usbstor),
            ),
        ]
    }

    #[test]
    fn lock_plan_entries_and_verify_distinguish_required_from_usbstor() {
        let entries = usb_lock_entries();
        assert_eq!(entries.len(), 3);
        assert!(entries[0].hive_key.contains(REMOVABLE_DISK_GUID));
        assert_eq!(
            entries.iter().filter(|e| e.required).count(),
            2,
            "HKCU Deny_Read/Deny_Write bắt buộc, USBSTOR chỉ tăng cường"
        );

        // Đạt cả ba lớp.
        let (errors, warnings) = verify_locked(&current(
            Some(("REG_DWORD", "0x1")),
            Some(("REG_DWORD", "1")),
            Some(("REG_DWORD", "0x4")),
        ));
        assert!(errors.is_empty() && warnings.is_empty());

        // Thiếu quyền USBSTOR (vẫn Start=3): khóa HKCU vẫn đạt, chỉ cảnh báo.
        let (errors, warnings) = verify_locked(&current(
            Some(("REG_DWORD", "0x1")),
            Some(("REG_DWORD", "0x1")),
            Some(("REG_DWORD", "0x3")),
        ));
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("USBSTOR"));

        // Deny_Write chưa khóa: lỗi bắt buộc, không được báo thành công.
        let (errors, _) = verify_locked(&current(
            Some(("REG_DWORD", "0x1")),
            None,
            Some(("REG_DWORD", "0x4")),
        ));
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("Deny_Write"));
        assert!(!readback_is_locked(&current(
            Some(("REG_DWORD", "0x1")),
            Some(("REG_DWORD", "0x0")),
            Some(("REG_DWORD", "0x4")),
        )));
    }

    #[test]
    fn backup_merge_keeps_originals_and_restore_plan_rolls_back_exactly() {
        // Lần khóa đầu: Deny_Write vốn đã 1 (chính sách trường), Deny_Read
        // chưa có, USBSTOR Start=3.
        let first = merge_backup(
            &[],
            &current(None, Some(("REG_DWORD", "0x1")), Some(("REG_DWORD", "0x3"))),
        );
        assert_eq!(first.len(), 3);
        // Áp lại khi đã khóa: không ghi đè gốc bằng giá trị đã khóa.
        let merged = merge_backup(
            &first,
            &current(
                Some(("REG_DWORD", "0x1")),
                Some(("REG_DWORD", "0x1")),
                Some(("REG_DWORD", "0x4")),
            ),
        );
        assert_eq!(merged, first, "giá trị gốc đầu tiên phải được giữ nguyên");

        let plan = restore_plan(&merged);
        assert!(plan.contains(&RestoreAction::Delete {
            hive_key: HKCU_REMOVABLE_KEY.to_string(),
            value_name: "Deny_Read".to_string(),
        }));
        assert!(plan.contains(&RestoreAction::Set {
            hive_key: HKCU_REMOVABLE_KEY.to_string(),
            value_name: "Deny_Write".to_string(),
            value_type: "REG_DWORD".to_string(),
            value_data: "0x1".to_string(),
        }));
        assert!(plan.contains(&RestoreAction::Set {
            hive_key: HKLM_USBSTOR_KEY.to_string(),
            value_name: "Start".to_string(),
            value_type: "REG_DWORD".to_string(),
            value_data: "0x3".to_string(),
        }));

        // Mất bản sao lưu: chỉ gỡ Deny ở HKCU, không đụng USBSTOR.
        let fallback = restore_plan(&[]);
        assert_eq!(fallback.len(), 2);
        assert!(fallback
            .iter()
            .all(|a| matches!(a, RestoreAction::Delete { hive_key, .. } if hive_key == HKCU_REMOVABLE_KEY)));
    }

    #[test]
    fn state_roundtrip_persists_locked_and_backup() {
        let path = temp_state_path("roundtrip");
        let state = UsbLockState {
            locked: true,
            backup: merge_backup(&[], &current(None, None, Some(("REG_DWORD", "0x3")))),
        };
        save_state(&path, &state).unwrap();
        assert_eq!(load_state(&path).unwrap(), Some(state));
        assert_eq!(
            parse_state(&serialize_state(&load_state(&path).unwrap().unwrap()))
                .unwrap()
                .locked,
            true
        );
        // File hỏng: lỗi rõ, không đoán trạng thái.
        std::fs::write(&path, "khong-phai-state\n").unwrap();
        assert!(load_state(&path).is_err());
        let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn state_parse_rejects_backup_keys_outside_usb_allowlist() {
        let evil = "# QLPM-AI USB lock state v1\nlocked=1\nHKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run\tEvil\tREG_SZ\tC:\\evil.exe\n";
        assert!(parse_state(evil).is_err());
        // Khóa policy trình duyệt cũng không thuộc allowlist USB.
        let browser =
            "locked=1\nHKLM\\SOFTWARE\\Policies\\Google\\Chrome\tQuicAllowed\tREG_DWORD\t0x1\n";
        assert!(parse_state(browser).is_err());
        // restore_plan lọc bỏ mục lạ kể cả khi dựng trực tiếp trong bộ nhớ.
        let plan = restore_plan(&[RegistryBackupEntry {
            hive_key: r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run".into(),
            value_name: "Evil".into(),
            value_type: Some("REG_SZ".into()),
            value_data: Some("C:\\evil.exe".into()),
        }]);
        assert!(plan.is_empty(), "{plan:?}");
    }

    #[test]
    fn dry_run_lock_unlock_and_reapply_use_persistent_state() {
        let path = temp_state_path("dryrun");
        assert!(reapply_saved_usb_lock(&path, false).is_none());
        let locked = apply_usb_lock(&path, true, false);
        assert!(locked.ok && locked.locked);
        assert!(locked.summary.contains("Dry-run"));
        assert_eq!(current_status(&path, false), (true, String::new()));
        // Khởi động lại agent: trạng thái khóa được áp lại.
        let reapplied = reapply_saved_usb_lock(&path, false).unwrap();
        assert!(reapplied.ok && reapplied.locked);
        let unlocked = apply_usb_lock(&path, false, false);
        assert!(unlocked.ok && !unlocked.locked);
        assert!(!path.exists(), "mở khóa xong bỏ file trạng thái");
        assert!(reapply_saved_usb_lock(&path, false).is_none());
        let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[cfg(not(windows))]
    #[test]
    fn real_apply_off_windows_fails_honestly() {
        let path = temp_state_path("nonwindows");
        let outcome = apply_usb_lock(&path, true, true);
        assert!(!outcome.ok);
        assert!(outcome.error.contains("Windows"));
        assert!(
            !path.exists(),
            "không ghi trạng thái khóa giả ngoài Windows"
        );
    }

    #[test]
    fn state_parse_binds_usb_value_type_and_range() {
        // Deny_Read sai kiểu.
        let wrong_type = format!("locked=1\n{HKCU_REMOVABLE_KEY}\tDeny_Read\tREG_SZ\t1\n");
        assert!(parse_state(&wrong_type).is_err());
        // Deny_Write ngoài 0/1.
        let out_of_range = format!("locked=1\n{HKCU_REMOVABLE_KEY}\tDeny_Write\tREG_DWORD\t0x2\n");
        assert!(parse_state(&out_of_range).is_err());
        // USBSTOR Start ngoài 0..=4.
        let bad_start = format!("locked=1\n{HKLM_USBSTOR_KEY}\tStart\tREG_DWORD\t0x9\n");
        assert!(parse_state(&bad_start).is_err());
        // restore_plan lọc mục sai ràng buộc kể cả dựng trong bộ nhớ.
        let plan = restore_plan(&[RegistryBackupEntry {
            hive_key: HKLM_USBSTOR_KEY.into(),
            value_name: "Start".into(),
            value_type: Some("REG_SZ".into()),
            value_data: Some("C:\\evil.exe".into()),
        }]);
        assert!(plan.is_empty(), "{plan:?}");
    }
}
