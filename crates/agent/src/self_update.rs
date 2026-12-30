//! Nhận gói cập nhật MayTram từ máy giáo viên, kiểm chứng và đặt vào
//! hàng chờ cho bộ cập nhật quyền hệ thống (CaiDat_QLPM_AI --apply-student-update).
//! Agent chạy bằng tài khoản học sinh không ghi được thư mục cài, nên chỉ
//! ghi vào `logs/update` (Users được Modify theo ACL bộ cài).

use qlpm_common::update::*;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub struct PendingUpdate {
    pub request_id: u64,
    pub version: String,
    pub total_size: u64,
    pub sha256_hex: String,
    pub signature: String,
    pub mode: u8,
    pub apply_after_unix: u64,
    pub received: u64,
    pub dir: PathBuf,
}

pub fn update_dir(workdir_override: Option<&Path>) -> PathBuf {
    if let Some(dir) = workdir_override {
        return dir.join("logs").join("update");
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            return parent.join("logs").join("update");
        }
    }
    PathBuf::from(r"C:\ProgramData\QLPM-AI\logs\update")
}

fn now_unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl PendingUpdate {
    pub fn begin(dir: PathBuf, room_key: &str, request_id: u64, version: String, total_size: u64, sha256_hex: String, signature: String, mode: u8, apply_after_unix: u64) -> Result<Self, String> {
        if !version_newer(&version, env!("CARGO_PKG_VERSION")) {
            return Err(format!("Từ chối cập nhật: phiên bản {version} không mới hơn bản đang chạy {}", env!("CARGO_PKG_VERSION")));
        }
        if !verify_manifest(room_key, &version, total_size, &sha256_hex, &signature) {
            return Err("Từ chối cập nhật: chữ ký gói không khớp khóa phòng".into());
        }
        fs::create_dir_all(&dir).map_err(|e| format!("Không tạo được thư mục cập nhật: {e}"))?;
        // Xóa gói dở cũ, giữ health.txt.
        for name in ["MayTram.new.exe.part", "MayTram.new.exe", "manifest.conf", "ready.conf", "pending-restart.conf"] {
            let _ = fs::remove_file(dir.join(name));
        }
        fs::write(dir.join("MayTram.new.exe.part"), []).map_err(|e| e.to_string())?;
        Ok(Self { request_id, version, total_size, sha256_hex, signature, mode, apply_after_unix, received: 0, dir })
    }

    pub fn chunk(&mut self, offset: u64, data: &[u8]) -> Result<u8, String> {
        if offset != self.received {
            return Err(format!("Đoạn cập nhật sai vị trí: chờ {}, nhận {}", self.received, offset));
        }
        if self.received + data.len() as u64 > self.total_size {
            return Err("Gói cập nhật vượt dung lượng đã khai".into());
        }
        let mut f = fs::OpenOptions::new().append(true).open(self.dir.join("MayTram.new.exe.part")).map_err(|e| e.to_string())?;
        f.write_all(data).map_err(|e| e.to_string())?;
        self.received += data.len() as u64;
        Ok(((self.received * 100) / self.total_size.max(1)) as u8)
    }

    pub fn commit(&self, room_key: &str) -> Result<String, String> {
        if self.received != self.total_size {
            return Err(format!("Gói cập nhật chưa đủ: {}/{} byte", self.received, self.total_size));
        }
        let part = self.dir.join("MayTram.new.exe.part");
        let data = fs::read(&part).map_err(|e| e.to_string())?;
        verify_package(room_key, &self.version, &data, &self.sha256_hex, &self.signature)?;
        let dest = self.dir.join("MayTram.new.exe");
        let _ = fs::remove_file(&dest);
        fs::rename(&part, &dest).map_err(|e| e.to_string())?;
        let apply_after = match self.mode {
            UPDATE_MODE_AFTER_LESSON => self.apply_after_unix.max(now_unix()),
            _ => 0,
        };
        let manifest = format!(
            "version={}\nsize={}\nsha256={}\nsignature={}\nmode={}\napply_after_unix={}\n",
            self.version, self.total_size, self.sha256_hex, self.signature, self.mode, apply_after
        );
        fs::write(self.dir.join("manifest.conf"), &manifest).map_err(|e| e.to_string())?;
        if self.mode == UPDATE_MODE_ON_RESTART {
            // Chỉ kích hoạt ở lần agent khởi động kế tiếp (promote_pending_on_start).
            fs::write(self.dir.join("pending-restart.conf"), &manifest).map_err(|e| e.to_string())?;
            Ok(format!("Đã tải và kiểm chứng bản {}; sẽ áp dụng khi máy khởi động lại", self.version))
        } else if self.mode == UPDATE_MODE_AFTER_LESSON {
            fs::write(self.dir.join("ready.conf"), &manifest).map_err(|e| e.to_string())?;
            Ok(format!("Đã tải và kiểm chứng bản {}; sẽ áp dụng sau giờ học theo hẹn", self.version))
        } else {
            fs::write(self.dir.join("ready.conf"), &manifest).map_err(|e| e.to_string())?;
            Ok(format!("Đã tải và kiểm chứng bản {}; bộ cập nhật sẽ áp dụng trong ít phút, máy tự kết nối lại", self.version))
        }
    }

    pub fn cancel(&self) {
        for name in ["MayTram.new.exe.part", "MayTram.new.exe", "manifest.conf", "ready.conf", "pending-restart.conf"] {
            let _ = fs::remove_file(self.dir.join(name));
        }
    }
}

/// Gọi khi agent khởi động: gói hẹn "khi khởi động lại" chuyển thành sẵn sàng.
pub fn promote_pending_on_start(workdir_override: Option<&Path>) {
    let dir = update_dir(workdir_override);
    let pending = dir.join("pending-restart.conf");
    if pending.exists() && dir.join("MayTram.new.exe").exists() {
        if let Ok(manifest) = fs::read_to_string(&pending) {
            let _ = fs::write(dir.join("ready.conf"), manifest);
            let _ = fs::remove_file(&pending);
        }
    }
}

/// Sau khi xác thực được máy giáo viên: báo bản đang chạy khỏe để bộ
/// cập nhật chốt bản mới, không quay lui.
pub fn write_health(workdir_override: Option<&Path>) {
    let dir = update_dir(workdir_override);
    let _ = fs::create_dir_all(&dir);
    let _ = fs::write(dir.join("health.txt"), format!("version={}\nat_unix={}\n", env!("CARGO_PKG_VERSION"), now_unix()));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn staging_verify_and_antidowngrade() {
        let dir = std::env::temp_dir().join(format!("qlpm-update-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let room = "room-key-12345678901234567890";
        let data = b"MZ fake new agent";
        let sha = sha256_hex(data);
        let sig = sign_manifest(room, "99.0.0", data.len() as u64, &sha);
        let mut p = PendingUpdate::begin(dir.clone(), room, 7, "99.0.0".into(), data.len() as u64, sha, sig, UPDATE_MODE_NOW, 0).unwrap();
        assert_eq!(p.chunk(0, &data[..5]).unwrap(), 29);
        assert!(p.chunk(0, &data[5..]).is_err());
        p.chunk(5, &data[5..]).unwrap();
        assert!(p.commit(room).unwrap().contains("99.0.0"));
        assert!(dir.join("ready.conf").exists());
        // Hạ cấp bị từ chối.
        let sha2 = sha256_hex(data);
        let sig2 = sign_manifest(room, "0.0.1", data.len() as u64, &sha2);
        assert!(PendingUpdate::begin(dir.clone(), room, 8, "0.0.1".into(), data.len() as u64, sha2, sig2, 1, 0).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
