//! Persistent Student Agent configuration and password-protected tamper guard.

use qlpm_common::password::verify_password;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentConfig {
    pub room_key: String,
    pub server_ip: String, // "AUTO" for LAN broadcast discovery, or fixed IP
    pub tcp_port: u16,
    pub udp_port: u16,
    pub uninstall_password_hash: String,
    pub watchdog_enabled: bool,
    pub always_on_safeguard: bool,
    pub auto_lock_on_violation: bool,
    pub mac_address: String,
}

impl AgentConfig {
    /// Verify the teacher's uninstall/exit password before allowing agent termination or removal.
    pub fn authorize_uninstall(&self, candidate_password: &str) -> Result<(), String> {
        if verify_password(candidate_password, &self.uninstall_password_hash) {
            Ok(())
        } else {
            Err("Sai mật khẩu giáo viên! Từ chối gỡ cài đặt hoặc tắt MayTram.".to_string())
        }
    }

    /// Serialize to a simple key=value UTF-8 config file (zero external parser deps).
    pub fn save_to_file(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Không tạo được thư mục cấu hình: {e}"))?;
        }
        let body = format!(
            "room_key={}\nserver_ip={}\ntcp_port={}\nudp_port={}\nuninstall_password_hash={}\nwatchdog_enabled={}\nalways_on_safeguard={}\nauto_lock_on_violation={}\nmac_address={}\n",
            self.room_key,
            self.server_ip,
            self.tcp_port,
            self.udp_port,
            self.uninstall_password_hash,
            self.watchdog_enabled,
            self.always_on_safeguard,
            self.auto_lock_on_violation,
            self.mac_address,
        );
        fs::write(path, body).map_err(|e| format!("Không ghi được file cấu hình '{}': {e}", path.display()))
    }

    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("Không đọc được file cấu hình '{}': {e}", path.display()))?;
        let mut cfg = Self {
            room_key: "phongmay".to_string(),
            server_ip: "AUTO".to_string(),
            tcp_port: 45450,
            udp_port: 45451,
            uninstall_password_hash: String::new(),
            watchdog_enabled: true,
            always_on_safeguard: true,
            auto_lock_on_violation: true,
            mac_address: String::new(),
        };
        for line in raw.lines() {
            if let Some((k, v)) = line.split_once('=') {
                let v = v.trim();
                match k.trim() {
                    "room_key" => cfg.room_key = v.to_string(),
                    "server_ip" => cfg.server_ip = v.to_string(),
                    "tcp_port" => {
                        if let Ok(p) = v.parse() {
                            cfg.tcp_port = p;
                        }
                    }
                    "udp_port" => {
                        if let Ok(p) = v.parse() {
                            cfg.udp_port = p;
                        }
                    }
                    "uninstall_password_hash" => cfg.uninstall_password_hash = v.to_string(),
                    "watchdog_enabled" => cfg.watchdog_enabled = v == "true",
                    "always_on_safeguard" => cfg.always_on_safeguard = v == "true",
                    "auto_lock_on_violation" => cfg.auto_lock_on_violation = v == "true",
                    "mac_address" => cfg.mac_address = v.to_string(),
                    _ => {}
                }
            }
        }
        Ok(cfg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qlpm_common::password::hash_password;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn config_roundtrip_and_password_gate() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let file = std::env::temp_dir().join(format!("qlpm_cfg_{nanos}.conf"));
        let cfg = AgentConfig {
            room_key: "phongmay".to_string(),
            server_ip: "AUTO".to_string(),
            tcp_port: 45450,
            udp_port: 45451,
            uninstall_password_hash: hash_password("MatKhauGV99").unwrap(),
            watchdog_enabled: true,
            always_on_safeguard: true,
            auto_lock_on_violation: true,
            mac_address: "AA:BB:CC:DD:EE:FF".to_string(),
        };
        cfg.save_to_file(&file).unwrap();
        let loaded = AgentConfig::load_from_file(&file).unwrap();
        assert_eq!(loaded, cfg);
        assert!(loaded.authorize_uninstall("MatKhauGV99").is_ok());
        assert!(loaded.authorize_uninstall("sai_mat_khau").is_err());
        let _ = fs::remove_file(&file);
    }
}
