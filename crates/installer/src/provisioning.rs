//! Automatic Student PC Provisioning on Install:
//! 1. Password-protected tamper-resistant config (uninstall_password_hash)
//! 2. Auto-start on Windows boot & user logon (Scheduled Task + Run key + Watchdog)
//! 3. Automatic Wake-on-LAN & Remote Shutdown setup (NIC Power Management, disable Fast Startup, LAN Firewall allow)
//! 4. Clean password-verified uninstall removing all tasks, firewall rules, and policies.

use qlpm_common::discovery::{DEFAULT_TCP_PORT, DEFAULT_UDP_DISCOVERY_PORT};
use qlpm_common::password::{hash_password, verify_password};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudentInstallSpec {
    pub install_dir: PathBuf,
    pub room_key: String,
    pub server_ip: String, // "AUTO" or fixed IP
    pub teacher_password: String,
    pub enable_remote_power_wol: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvisioningPlan {
    pub config_path: PathBuf,
    pub password_hash: String,
    pub windows_setup_commands: Vec<String>,
    pub windows_uninstall_commands: Vec<String>,
}

/// Build the full Windows provisioning plan for a Student PC.
pub fn build_student_provisioning_plan(spec: &StudentInstallSpec) -> Result<ProvisioningPlan, String> {
    if spec.room_key.trim().is_empty() {
        return Err("Mã phòng không được để trống.".to_string());
    }
    let password_hash = hash_password(&spec.teacher_password)?;
    let exe_path = spec.install_dir.join("MayTram.exe");
    let config_path = spec.install_dir.join("agent_config.conf");
    let exe_str = exe_path.to_string_lossy();

    let mut setup_cmds = vec![
        // 1. Register Windows Scheduled Task so MayTram starts automatically on boot & logon (always background)
        format!(
            r#"schtasks /Create /TN "QLPM_MayTram_AutoStart" /TR "\"{exe_str}\" --watchdog" /SC ONLOGON /RL HIGHEST /F"#
        ),
        // 2. Fallback HKLM Run key for all student accounts on the machine
        format!(
            r#"reg add "HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run" /v "QLPM_MayTram" /t REG_SZ /d "\"{exe_str}\" --watchdog" /f"#
        ),
        // 3. Open Windows Firewall for Teacher LAN discovery (UDP) and control channel (TCP)
        format!(
            r#"netsh advfirewall firewall add rule name="QLPM_Allow_LAN_TCP" dir=in action=allow protocol=TCP localport={DEFAULT_TCP_PORT} profile=private,domain enable=yes"#
        ),
        format!(
            r#"netsh advfirewall firewall add rule name="QLPM_Allow_LAN_UDP" dir=in action=allow protocol=UDP localport={DEFAULT_UDP_DISCOVERY_PORT} profile=private,domain enable=yes"#
        ),
        // 4. Protect install folder ACL against standard Student accounts modifying/deleting MayTram
        format!(
            r#"icacls "{}" /inheritance:r /grant:r "SYSTEM:(OI)(CI)F" "Administrators:(OI)(CI)F" "Users:(OI)(CI)RX""#,
            spec.install_dir.to_string_lossy()
        ),
    ];

    if spec.enable_remote_power_wol {
        // 5. Automatically configure Wake-on-LAN (Magic Packet + Shutdown Wake-On-Lan) on active Ethernet NIC
        setup_cmds.push(
            r#"powershell -NoProfile -ExecutionPolicy Bypass -Command "Get-NetAdapter | Where-Object {$_.Status -eq 'Up'} | ForEach-Object { Enable-NetAdapterPowerManagement -Name $_.Name -WakeOnMagicPacket -ErrorAction SilentlyContinue; Set-NetAdapterAdvancedProperty -Name $_.Name -RegistryKeyword '*WakeOnMagicPacket' -RegistryValue 1 -ErrorAction SilentlyContinue; Set-NetAdapterAdvancedProperty -Name $_.Name -RegistryKeyword 'WakeOnMagicPacket' -RegistryValue 1 -ErrorAction SilentlyContinue; Set-NetAdapterAdvancedProperty -Name $_.Name -RegistryKeyword 'ShutdownWakeOnLan' -RegistryValue 1 -ErrorAction SilentlyContinue }""#.to_string(),
        );
        // 6. Disable Windows Fast Startup (Hiberboot) so NIC reliably wakes on Magic Packet from S5 power-off
        setup_cmds.push(
            r#"reg add "HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Power" /v "HiberbootEnabled" /t REG_DWORD /d 0 /f"#.to_string(),
        );
        setup_cmds.push("powercfg /h off".to_string());
    }

    let uninstall_cmds = vec![
        "taskkill /F /T /IM MayTram.exe".to_string(),
        r#"schtasks /Delete /TN "QLPM_MayTram_AutoStart" /F"#.to_string(),
        r#"reg delete "HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Run" /v "QLPM_MayTram" /f"#.to_string(),
        r#"netsh advfirewall firewall delete rule name="QLPM_Allow_LAN_TCP""#.to_string(),
        r#"netsh advfirewall firewall delete rule name="QLPM_Allow_LAN_UDP""#.to_string(),
        r#"netsh advfirewall firewall delete rule name="QLPM_Allow_Teacher_LAN""#.to_string(),
        r#"reg delete "HKLM\SOFTWARE\Policies\CocCoc\Browser\URLBlocklist" /f"#.to_string(),
    ];

    Ok(ProvisioningPlan {
        config_path,
        password_hash,
        windows_setup_commands: setup_cmds,
        windows_uninstall_commands: uninstall_cmds,
    })
}

/// Write protected student agent configuration file on disk.
pub fn write_student_config(spec: &StudentInstallSpec, plan: &ProvisioningPlan) -> Result<(), String> {
    fs::create_dir_all(&spec.install_dir)
        .map_err(|e| format!("Không tạo được thư mục cài đặt: {e}"))?;
    let content = format!(
        "room_key={}\nserver_ip={}\ntcp_port={}\nudp_port={}\nuninstall_password_hash={}\nwatchdog_enabled=true\nalways_on_safeguard=true\nauto_lock_on_violation=true\nmac_address=AUTO_DETECT\n",
        spec.room_key.trim(),
        spec.server_ip.trim(),
        DEFAULT_TCP_PORT,
        DEFAULT_UDP_DISCOVERY_PORT,
        plan.password_hash
    );
    fs::write(&plan.config_path, content)
        .map_err(|e| format!("Không ghi được file cấu hình '{}': {e}", plan.config_path.display()))
}

/// Verify teacher password from stored config before allowing uninstall!
pub fn verify_uninstall_request(config_path: &Path, candidate_password: &str) -> Result<(), String> {
    let raw = fs::read_to_string(config_path)
        .map_err(|e| format!("Không tìm thấy tệp cấu hình để xác thực gỡ cài đặt: {e}"))?;
    let stored_hash = raw
        .lines()
        .find_map(|line| line.strip_prefix("uninstall_password_hash="))
        .map(str::trim)
        .ok_or_else(|| "Tệp cấu hình thiếu mã băm mật khẩu bảo vệ.".to_string())?;

    if verify_password(candidate_password, stored_hash) {
        Ok(())
    } else {
        Err("Mật khẩu giáo viên không đúng! Học sinh không được phép gỡ ứng dụng.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn student_install_provisions_wol_autostart_and_blocks_unauthorized_uninstall() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("qlpm_inst_{nanos}"));
        let spec = StudentInstallSpec {
            install_dir: dir.clone(),
            room_key: "phongmay".to_string(),
            server_ip: "AUTO".to_string(),
            teacher_password: "GiaoVien#2026".to_string(),
            enable_remote_power_wol: true,
        };

        let plan = build_student_provisioning_plan(&spec).unwrap();
        assert!(plan.windows_setup_commands.iter().any(|c| c.contains("WakeOnMagicPacket")));
        assert!(plan.windows_setup_commands.iter().any(|c| c.contains("HiberbootEnabled")));
        assert!(plan.windows_setup_commands.iter().any(|c| c.contains("QLPM_MayTram_AutoStart")));
        assert!(plan.windows_setup_commands.iter().any(|c| c.contains("icacls")));

        write_student_config(&spec, &plan).unwrap();
        assert!(verify_uninstall_request(&plan.config_path, "123456").is_err());
        assert!(verify_uninstall_request(&plan.config_path, "").is_err());
        assert!(verify_uninstall_request(&plan.config_path, "GiaoVien#2026").is_ok());

        let _ = fs::remove_dir_all(&dir);
    }
}
