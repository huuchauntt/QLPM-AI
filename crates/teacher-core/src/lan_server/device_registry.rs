//! Per-device keys + join rate limiting (30/12/2026).
//!
//! Room code is now 4 characters for fast install, so joining is guarded
//! by: PBKDF2-derived room key (never sent), per-source-IP lockout after
//! repeated failed proofs, and a per-device token generated at install.
//! The teacher stores only SHA-256(token). Deleting a student revokes
//! that token persistently; the old token can never rejoin, reinstalling
//! generates a fresh token that may join again with the room code.

use qlpm_common::crypto::{hex_encode, sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(super) const DEVICE_REGISTRY_FILE: &str = "device_registry.tsv";
pub(super) const JOIN_MAX_FAILURES: u32 = 5;
pub(super) const JOIN_LOCKOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DeviceRecord {
    pub(super) room_name: String,
    pub(super) token_hash: String,
    pub(super) machine_id: String,
    pub(super) revoked: bool,
}

#[derive(Debug, Default)]
pub(super) struct DeviceRegistry {
    pub(super) records: Vec<DeviceRecord>,
}

pub(super) fn device_token_hash(token: &str) -> String {
    hex_encode(&sha256(token.trim().to_ascii_lowercase().as_bytes()))
}

fn clean_field(s: &str) -> String {
    s.chars()
        .filter(|c| *c != '\t' && *c != '\n' && *c != '\r')
        .collect()
}

impl DeviceRegistry {
    pub(super) fn load(data_dir: &Path) -> Self {
        let path = data_dir.join(DEVICE_REGISTRY_FILE);
        let mut records = Vec::new();
        if let Ok(text) = fs::read_to_string(&path) {
            for line in text.lines() {
                let parts: Vec<&str> = line.split('\t').collect();
                if parts.len() == 4 && parts[1].len() == 64 {
                    records.push(DeviceRecord {
                        room_name: parts[0].to_string(),
                        token_hash: parts[1].to_string(),
                        machine_id: parts[2].to_string(),
                        revoked: parts[3] == "revoked",
                    });
                }
            }
        }
        Self { records }
    }

    fn save(&self, data_dir: &Path) -> Result<(), String> {
        let _ = fs::create_dir_all(data_dir);
        let path: PathBuf = data_dir.join(DEVICE_REGISTRY_FILE);
        let tmp = path.with_extension("tsv.tmp");
        let mut body = String::new();
        for r in &self.records {
            body.push_str(&format!(
                "{}\t{}\t{}\t{}\n",
                clean_field(&r.room_name),
                r.token_hash,
                clean_field(&r.machine_id),
                if r.revoked { "revoked" } else { "allowed" }
            ));
        }
        fs::write(&tmp, body).map_err(|e| format!("Không ghi được sổ thiết bị: {e}"))?;
        // Windows rename không đè file đích đã có.
        let _ = fs::remove_file(&path);
        fs::rename(&tmp, &path).map_err(|e| format!("Không lưu được sổ thiết bị: {e}"))
    }

    /// Returns Err(reason) when this token was revoked for the room.
    /// Unknown tokens are registered as allowed (room proof already
    /// verified by caller); empty token = legacy agent, allowed but not
    /// individually revocable.
    pub(super) fn check_and_register(
        &mut self,
        data_dir: &Path,
        room_name: &str,
        machine_id: &str,
        token: &str,
    ) -> Result<String, String> {
        if token.trim().is_empty() {
            return Ok(String::new());
        }
        let hash = device_token_hash(token);
        if let Some(rec) = self
            .records
            .iter_mut()
            .find(|r| r.room_name == room_name && r.token_hash == hash)
        {
            if rec.revoked {
                return Err(
                    "Máy này đã bị giáo viên xóa khỏi phòng (khóa thiết bị đã thu hồi). Thầy cài lại máy học sinh để vào lại bằng mã phòng."
                        .to_string(),
                );
            }
            rec.machine_id = machine_id.to_string();
            let _ = self.save(data_dir);
            return Ok(hash);
        }
        self.records.push(DeviceRecord {
            room_name: room_name.to_string(),
            token_hash: hash.clone(),
            machine_id: machine_id.to_string(),
            revoked: false,
        });
        let _ = self.save(data_dir);
        Ok(hash)
    }

    pub(super) fn revoke(
        &mut self,
        data_dir: &Path,
        room_name: &str,
        token_hash: &str,
        machine_id: &str,
    ) -> bool {
        let mut changed = false;
        if !token_hash.is_empty() {
            if let Some(rec) = self
                .records
                .iter_mut()
                .find(|r| r.room_name == room_name && r.token_hash == token_hash)
            {
                if !rec.revoked {
                    rec.revoked = true;
                    changed = true;
                }
            } else {
                self.records.push(DeviceRecord {
                    room_name: room_name.to_string(),
                    token_hash: token_hash.to_string(),
                    machine_id: machine_id.to_string(),
                    revoked: true,
                });
                changed = true;
            }
        }
        if changed {
            let _ = self.save(data_dir);
        }
        changed
    }
}

#[derive(Debug, Default)]
pub(super) struct JoinRateLimiter {
    failures: BTreeMap<String, (u32, Option<Instant>)>,
}

impl JoinRateLimiter {
    /// Seconds remaining locked out for this source IP, 0 when allowed.
    pub(super) fn locked_for(&mut self, ip: &str) -> u64 {
        if let Some((_, Some(until))) = self.failures.get(ip) {
            if *until > Instant::now() {
                return until.duration_since(Instant::now()).as_secs().max(1);
            }
        }
        0
    }

    pub(super) fn record_failure(&mut self, ip: &str) {
        let entry = self.failures.entry(ip.to_string()).or_insert((0, None));
        entry.0 += 1;
        if entry.0 >= JOIN_MAX_FAILURES {
            entry.1 = Some(Instant::now() + JOIN_LOCKOUT);
            entry.0 = 0;
        }
        if self.failures.len() > 512 {
            self.failures
                .retain(|_, (_, until)| until.map(|u| u > Instant::now()).unwrap_or(false));
        }
    }

    pub(super) fn record_success(&mut self, ip: &str) {
        self.failures.remove(ip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revoked_token_cannot_rejoin_but_new_token_can() {
        let dir = std::env::temp_dir().join(format!("qlpm-devreg-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let mut reg = DeviceRegistry::default();
        let token = "a".repeat(64);
        let hash = reg
            .check_and_register(&dir, "Phòng 1", "MAY01", &token)
            .unwrap();
        assert!(reg.revoke(&dir, "Phòng 1", &hash, "MAY01"));
        assert!(reg
            .check_and_register(&dir, "Phòng 1", "MAY01", &token)
            .is_err());
        // Reinstall generates a fresh token: allowed again.
        assert!(reg
            .check_and_register(&dir, "Phòng 1", "MAY01", &"b".repeat(64))
            .is_ok());
        // Persisted across reload.
        let mut reg2 = DeviceRegistry::load(&dir);
        assert!(reg2
            .check_and_register(&dir, "Phòng 1", "MAY01", &token)
            .is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rate_limiter_locks_after_repeated_failures() {
        let mut limiter = JoinRateLimiter::default();
        for _ in 0..JOIN_MAX_FAILURES {
            limiter.record_failure("192.168.1.50");
        }
        assert!(limiter.locked_for("192.168.1.50") > 0);
        assert_eq!(limiter.locked_for("192.168.1.51"), 0);
    }
}
