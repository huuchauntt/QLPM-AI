//! Nhận gói cập nhật MayTram từ máy giáo viên, kiểm chứng và đặt vào
//! hàng chờ cho bộ cập nhật quyền hệ thống (CaiDat_QLPM_AI --apply-student-update).
//! Agent chạy bằng tài khoản học sinh không ghi được thư mục cài, nên chỉ
//! ghi vào `logs/update` (Users được Modify theo ACL bộ cài).
//!
//! Kiểm chứng bằng chữ ký Ed25519 với khóa công khai đã ghim lúc cài
//! đặt (`update_public_key.conf`, Users chỉ đọc), kiểm tra cả khi bắt
//! đầu tải (`UpdateBegin`) lẫn khi chốt gói (`UpdateCommit`: PE hợp lệ
//! + SHA-256 + chữ ký). Không dùng khóa phòng: học sinh đọc được khóa
//! phòng nên HMAC khóa phòng tự ký được gói giả. Chưa ghim khóa thì từ
//! chối ngay kèm hướng dẫn cài thủ công lần cuối. Bộ cập nhật SYSTEM
//! kiểm tra lại độc lập trước khi thay file, nên học sinh sửa gói trong
//! `logs/update` sau khi agent chốt cũng không qua được.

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
    /// Khóa công khai đã ghim lúc bắt đầu tải, dùng kiểm tra lại khi
    /// chốt gói (không nhận khóa mới từ gói tin mạng).
    pinned_public_key: String,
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
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl PendingUpdate {
    pub fn begin(
        dir: PathBuf,
        pinned_public_key: Option<&str>,
        request_id: u64,
        version: String,
        total_size: u64,
        sha256_hex: String,
        signature: String,
        mode: u8,
        apply_after_unix: u64,
    ) -> Result<Self, String> {
        if !version_newer(&version, env!("CARGO_PKG_VERSION")) {
            return Err(format!(
                "Từ chối cập nhật: phiên bản {version} không mới hơn bản đang chạy {}",
                env!("CARGO_PKG_VERSION")
            ));
        }
        // Chưa ghim khóa / chữ ký không khớp khóa đã ghim (gồm chữ ký
        // HMAC khóa phòng kiểu cũ) đều từ chối trước khi tải bất cứ byte
        // nào, với thông điệp rõ ràng gửi về bảng cập nhật máy giáo viên.
        verify_manifest(
            pinned_public_key,
            &version,
            total_size,
            &sha256_hex,
            &signature,
        )
        .map_err(|e| format!("Từ chối cập nhật: {e}"))?;
        fs::create_dir_all(&dir).map_err(|e| format!("Không tạo được thư mục cập nhật: {e}"))?;
        // Xóa gói dở cũ, giữ health.txt.
        for name in [
            "MayTram.new.exe.part",
            "MayTram.new.exe",
            "manifest.conf",
            "ready.conf",
            "pending-restart.conf",
        ] {
            let _ = fs::remove_file(dir.join(name));
        }
        fs::write(dir.join("MayTram.new.exe.part"), []).map_err(|e| e.to_string())?;
        Ok(Self {
            request_id,
            version,
            total_size,
            sha256_hex,
            signature,
            mode,
            apply_after_unix,
            received: 0,
            dir,
            pinned_public_key: pinned_public_key
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase(),
        })
    }

    pub fn chunk(&mut self, offset: u64, data: &[u8]) -> Result<u8, String> {
        if offset != self.received {
            return Err(format!(
                "Đoạn cập nhật sai vị trí: chờ {}, nhận {}",
                self.received, offset
            ));
        }
        if self.received + data.len() as u64 > self.total_size {
            return Err("Gói cập nhật vượt dung lượng đã khai".into());
        }
        let mut f = fs::OpenOptions::new()
            .append(true)
            .open(self.dir.join("MayTram.new.exe.part"))
            .map_err(|e| e.to_string())?;
        f.write_all(data).map_err(|e| e.to_string())?;
        self.received += data.len() as u64;
        Ok(((self.received * 100) / self.total_size.max(1)) as u8)
    }

    pub fn commit(&self) -> Result<String, String> {
        if self.received != self.total_size {
            return Err(format!(
                "Gói cập nhật chưa đủ: {}/{} byte",
                self.received, self.total_size
            ));
        }
        let part = self.dir.join("MayTram.new.exe.part");
        let data = fs::read(&part).map_err(|e| e.to_string())?;
        verify_package(
            Some(&self.pinned_public_key),
            &self.version,
            &data,
            &self.sha256_hex,
            &self.signature,
        )?;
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
            fs::write(self.dir.join("pending-restart.conf"), &manifest)
                .map_err(|e| e.to_string())?;
            Ok(format!(
                "Đã tải và kiểm chứng bản {}; sẽ áp dụng khi máy khởi động lại",
                self.version
            ))
        } else if self.mode == UPDATE_MODE_AFTER_LESSON {
            fs::write(self.dir.join("ready.conf"), &manifest).map_err(|e| e.to_string())?;
            Ok(format!(
                "Đã tải và kiểm chứng bản {}; sẽ áp dụng sau giờ học theo hẹn",
                self.version
            ))
        } else {
            fs::write(self.dir.join("ready.conf"), &manifest).map_err(|e| e.to_string())?;
            Ok(format!("Đã tải và kiểm chứng bản {}; bộ cập nhật sẽ áp dụng trong ít phút, máy tự kết nối lại", self.version))
        }
    }

    pub fn cancel(&self) {
        for name in [
            "MayTram.new.exe.part",
            "MayTram.new.exe",
            "manifest.conf",
            "ready.conf",
            "pending-restart.conf",
        ] {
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

/// Dấu phiên bản liền mạch nhúng trong MayTram.exe để máy giáo viên
/// nhận diện đúng file cập nhật kể cả khi file đã đổi tên.
#[used]
static MAYTRAM_VERSION_MARKER_BYTES: &[u8] =
    concat!("QLPM-AI-MAYTRAM-VERSION=", env!("CARGO_PKG_VERSION")).as_bytes();

/// Sau khi xác thực được máy giáo viên: báo bản đang chạy khỏe để bộ
/// cập nhật chốt bản mới, không quay lui.
pub fn write_health(workdir_override: Option<&Path>) {
    let dir = update_dir(workdir_override);
    let _ = fs::create_dir_all(&dir);
    let _ = fs::write(
        dir.join("health.txt"),
        format!(
            "version={}\n{}\nat_unix={}\n",
            env!("CARGO_PKG_VERSION"),
            maytram_version_marker(env!("CARGO_PKG_VERSION")),
            now_unix()
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use qlpm_common::crypto::{hex_encode, hmac_sha256};

    #[test]
    fn staging_verify_and_antidowngrade() {
        let dir = std::env::temp_dir().join(format!("qlpm-update-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let teacher = UpdateSigningKey::generate();
        let pinned = teacher.public_key_hex();
        let data = minimal_pe_fixture(b"fake new agent");
        let sha = sha256_hex(&data);
        let sig = teacher.sign_manifest("99.0.0", data.len() as u64, &sha);
        let mut p = PendingUpdate::begin(
            dir.clone(),
            Some(&pinned),
            7,
            "99.0.0".into(),
            data.len() as u64,
            sha.clone(),
            sig.clone(),
            UPDATE_MODE_NOW,
            0,
        )
        .unwrap();
        let first = 5usize;
        assert_eq!(
            p.chunk(0, &data[..first]).unwrap(),
            ((first * 100) / data.len()) as u8
        );
        assert!(p.chunk(0, &data[first..]).is_err());
        p.chunk(first as u64, &data[first..]).unwrap();
        assert!(p.commit().unwrap().contains("99.0.0"));
        assert!(dir.join("ready.conf").exists());
        // Hạ cấp bị từ chối dù chữ ký đúng khóa đã ghim.
        let sig_old = teacher.sign_manifest("0.0.1", data.len() as u64, &sha);
        assert!(PendingUpdate::begin(
            dir.clone(),
            Some(&pinned),
            8,
            "0.0.1".into(),
            data.len() as u64,
            sha.clone(),
            sig_old,
            1,
            0
        )
        .is_err());
        // Khóa khác ký: từ chối ngay ở UpdateBegin.
        let attacker = UpdateSigningKey::generate();
        let forged = attacker.sign_manifest("99.0.0", data.len() as u64, &sha);
        let err = PendingUpdate::begin(
            dir.clone(),
            Some(&pinned),
            9,
            "99.0.0".into(),
            data.len() as u64,
            sha.clone(),
            forged,
            1,
            0,
        )
        .err()
        .unwrap();
        assert!(err.contains("không khớp khóa công khai đã ghim"), "{err}");
        // HMAC khóa phòng kiểu cũ (học sinh đọc được khóa phòng): từ chối.
        let room_key = "room-key-12345678901234567890";
        let legacy_msg = format!(
            "QLPM-AI-UPDATE-v1\n99.0.0\n{}\n{sha}\nMayTram.exe",
            data.len()
        );
        let legacy_sig = hex_encode(&hmac_sha256(room_key.as_bytes(), legacy_msg.as_bytes()));
        assert!(PendingUpdate::begin(
            dir.clone(),
            Some(&pinned),
            10,
            "99.0.0".into(),
            data.len() as u64,
            sha.clone(),
            legacy_sig,
            1,
            0
        )
        .is_err());
        // Chưa ghim khóa: từ chối kèm hướng dẫn cài thủ công lần cuối.
        for no_pin in [None, Some("")] {
            let err = PendingUpdate::begin(
                dir.clone(),
                no_pin,
                11,
                "99.0.0".into(),
                data.len() as u64,
                sha.clone(),
                sig.clone(),
                1,
                0,
            )
            .err()
            .unwrap();
            assert!(err.contains("cài thủ công một lần cuối"), "{err}");
        }
        // Sửa 1 byte sau khi bắt đầu: chốt gói bị từ chối (SHA-256).
        let mut tampered = data.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        let mut p2 = PendingUpdate::begin(
            dir.clone(),
            Some(&pinned),
            12,
            "99.0.0".into(),
            data.len() as u64,
            sha,
            sig,
            UPDATE_MODE_NOW,
            0,
        )
        .unwrap();
        p2.chunk(0, &tampered).unwrap();
        assert!(p2.commit().is_err());
        assert!(
            !dir.join("ready.conf").exists()
                || fs::read_to_string(dir.join("ready.conf"))
                    .unwrap()
                    .contains("99.0.0")
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
