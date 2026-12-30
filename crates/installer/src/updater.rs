//! Bộ cập nhật quyền hệ thống: Scheduled Task SYSTEM chạy mỗi phút,
//! chỉ áp dụng gói MayTram đã kiểm chứng chữ ký khóa phòng + SHA-256,
//! phiên bản mới hơn bản đã cài. Giữ nguyên cấu hình/khóa thiết bị/
//! bản băm mật khẩu (chỉ thay MayTram.exe). Bản mới không báo khỏe
//! trong 4 phút thì tự quay về MayTram.prev.exe.

use qlpm_common::update::*;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

pub const UPDATE_TASK_NAME: &str = "QLPM_MayTram_Update";
const HEALTH_TIMEOUT_SECS: u64 = 240;

fn now_unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn read_kv(path: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Ok(text) = fs::read_to_string(path) {
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                map.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
    }
    map
}

fn write_state(dir: &Path, installed: &str, pending: &str, pending_since: u64) {
    let _ = fs::write(dir.join("update_state.conf"),
        format!("installed_version={installed}\npending_version={pending}\npending_since_unix={pending_since}\n"));
}

fn write_result(dir: &Path, state: &str, version: &str, message: &str) {
    let update_dir = dir.join("logs").join("update");
    let _ = fs::create_dir_all(&update_dir);
    let _ = fs::write(update_dir.join("last-result.txt"),
        format!("state={state}\nversion={version}\nat_unix={}\nmessage={message}\n", now_unix()));
}

fn restart_agent() {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new(r"C:\Windows\System32\schtasks.exe")
            .args(["/Run", "/TN", crate::provisioning::TASK_NAME]).output();
    }
}

fn kill_agent() {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new(r"C:\Windows\System32\taskkill.exe")
            .args(["/F", "/T", "/IM", "MayTram.exe"]).output();
        std::thread::sleep(std::time::Duration::from_millis(800));
    }
}

pub fn apply_student_update(dir: &Path) -> Result<String, String> {
    let update_dir = dir.join("logs").join("update");
    let state = read_kv(&dir.join("update_state.conf"));
    let installed = state.get("installed_version").cloned().unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
    let pending = state.get("pending_version").cloned().unwrap_or_default();
    let pending_since: u64 = state.get("pending_since_unix").and_then(|v| v.parse().ok()).unwrap_or(0);

    if !pending.is_empty() {
        let health = read_kv(&update_dir.join("health.txt"));
        if health.get("version").map(|v| v == &pending).unwrap_or(false) {
            write_state(dir, &pending, "", 0);
            write_result(dir, "done", &pending, "Bản mới đã kết nối khỏe, chốt cập nhật");
            return Ok(format!("Đã chốt cập nhật {pending}"));
        }
        if pending_since > 0 && now_unix().saturating_sub(pending_since) > HEALTH_TIMEOUT_SECS {
            let prev = dir.join("MayTram.prev.exe");
            if prev.exists() {
                kill_agent();
                fs::copy(&prev, dir.join("MayTram.exe")).map_err(|e| e.to_string())?;
                write_state(dir, &installed, "", 0);
                write_result(dir, "rolled_back", &pending, "Bản mới không báo khỏe, đã quay về bản cũ");
                restart_agent();
                return Ok(format!("Đã quay lui khỏi {pending} về {installed}"));
            }
            write_state(dir, &installed, "", 0);
            write_result(dir, "failed", &pending, "Bản mới không báo khỏe và thiếu bản dự phòng");
            return Err("Thiếu MayTram.prev.exe để quay lui".into());
        }
        return Ok(format!("Đang chờ bản {pending} báo khỏe"));
    }

    let ready = update_dir.join("ready.conf");
    if !ready.exists() {
        return Ok("Không có gói cập nhật chờ".into());
    }
    let manifest = read_kv(&ready);
    let version = manifest.get("version").cloned().unwrap_or_default();
    let apply_after: u64 = manifest.get("apply_after_unix").and_then(|v| v.parse().ok()).unwrap_or(0);
    if apply_after > now_unix() {
        return Ok(format!("Gói {version} hẹn áp dụng sau"));
    }
    if !version_newer(&version, &installed) {
        let _ = fs::remove_file(&ready);
        write_result(dir, "failed", &version, "Từ chối hạ cấp hoặc cài lại cùng phiên bản");
        return Err(format!("Từ chối cập nhật {version}: không mới hơn {installed}"));
    }
    let secret = read_kv(&dir.join("agent_secret.conf"));
    let room_key = secret.get("room_key").cloned().unwrap_or_default();
    if room_key.len() < 24 {
        return Err("Thiếu khóa phòng để kiểm chứng gói cập nhật".into());
    }
    let package = update_dir.join("MayTram.new.exe");
    let data = fs::read(&package).map_err(|e| format!("Không đọc được gói cập nhật: {e}"))?;
    let sha = manifest.get("sha256").cloned().unwrap_or_default();
    let sig = manifest.get("signature").cloned().unwrap_or_default();
    if let Err(e) = verify_package(&room_key, &version, &data, &sha, &sig) {
        let _ = fs::remove_file(&ready);
        write_result(dir, "failed", &version, &e);
        return Err(e);
    }
    let current = dir.join("MayTram.exe");
    if current.exists() {
        fs::copy(&current, dir.join("MayTram.prev.exe")).map_err(|e| e.to_string())?;
    }
    kill_agent();
    // Ghi qua file tạm rồi đổi tên để tránh file dở nếu mất điện.
    let tmp = dir.join("MayTram.exe.new");
    fs::write(&tmp, &data).map_err(|e| e.to_string())?;
    if fs::rename(&tmp, &current).is_err() {
        fs::copy(&tmp, &current).map_err(|e| e.to_string())?;
        let _ = fs::remove_file(&tmp);
    }
    let _ = fs::remove_file(&ready);
    let _ = fs::remove_file(&package);
    let _ = fs::remove_file(update_dir.join("manifest.conf"));
    // Xóa health cũ để không chốt nhầm bản mới.
    let _ = fs::remove_file(update_dir.join("health.txt"));
    write_state(dir, &installed, &version, now_unix());
    write_result(dir, "applying", &version, "Đã thay chương trình, đang chờ bản mới kết nối");
    restart_agent();
    Ok(format!("Đã áp dụng bản {version}, chờ báo khỏe"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn apply_verify_health_and_rollback() {
        let dir = std::env::temp_dir().join(format!("qlpm-updater-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let upd = dir.join("logs").join("update");
        fs::create_dir_all(&upd).unwrap();
        let room = "room-key-12345678901234567890";
        fs::write(dir.join("agent_secret.conf"), format!("room_key={room}\n")).unwrap();
        fs::write(dir.join("MayTram.exe"), b"MZ old").unwrap();
        write_state(&dir, "1.3.0", "", 0);
        let data = b"MZ new agent bytes";
        let sha = sha256_hex(data);
        let sig = sign_manifest(room, "99.0.0", data.len() as u64, &sha);
        fs::write(upd.join("MayTram.new.exe"), data).unwrap();
        fs::write(upd.join("ready.conf"), format!("version=99.0.0\nsize={}\nsha256={sha}\nsignature={sig}\nmode=1\napply_after_unix=0\n", data.len())).unwrap();
        assert!(apply_student_update(&dir).unwrap().contains("99.0.0"));
        assert_eq!(fs::read(dir.join("MayTram.exe")).unwrap(), data);
        assert_eq!(fs::read(dir.join("MayTram.prev.exe")).unwrap(), b"MZ old");
        // Chưa khỏe, chưa quá hạn.
        assert!(apply_student_update(&dir).unwrap().contains("chờ"));
        fs::write(upd.join("health.txt"), "version=99.0.0\n").unwrap();
        assert!(apply_student_update(&dir).unwrap().contains("chốt"));
        // Gói giả chữ ký bị từ chối.
        fs::write(upd.join("MayTram.new.exe"), b"MZ evil").unwrap();
        fs::write(upd.join("ready.conf"), "version=99.1.0\nsize=7\nsha256=00\nsignature=00\nmode=1\napply_after_unix=0\n").unwrap();
        assert!(apply_student_update(&dir).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
