//! 4-Layer Cốc Cốc Anti-Bypass & Hard Internet Lock Engine.
//! Prevents Cốc Cốc (`browser.exe`) from running in the background or loading TikTok/Sidebar/PiP
//! when Internet Lock is active, while keeping LAN communication with the Teacher PC intact.

pub const FIREWALL_RULE_PREFIX: &str = "QLPM_Block_Browser_";

pub const BROWSER_EXECUTABLES: &[(&str, &str)] = &[
    ("CocCoc", r"%LOCALAPPDATA%\CocCoc\Browser\Application\browser.exe"),
    ("CocCoc_PF", r"%ProgramFiles%\CocCoc\Browser\Application\browser.exe"),
    ("CocCoc_PF86", r"%ProgramFiles(x86)%\CocCoc\Browser\Application\browser.exe"),
    ("Chrome", r"%ProgramFiles%\Google\Chrome\Application\chrome.exe"),
    ("Chrome_User", r"%LOCALAPPDATA%\Google\Chrome\Application\chrome.exe"),
    ("Edge", r"%ProgramFiles(x86)%\Microsoft\Edge\Application\msedge.exe"),
    ("Firefox", r"%ProgramFiles%\Mozilla Firefox\firefox.exe"),
    ("Brave", r"%ProgramFiles%\BraveSoftware\Brave-Browser\Application\brave.exe"),
];

pub const CHROMIUM_POLICY_ROOTS: &[&str] = &[
    r"HKLM\SOFTWARE\Policies\CocCoc\Browser",
    r"HKLM\SOFTWARE\Policies\Google\Chrome",
    r"HKLM\SOFTWARE\Policies\Microsoft\Edge",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryPolicyEntry {
    pub hive_key: String,
    pub value_name: String,
    pub value_type: &'static str, // REG_DWORD | REG_SZ
    pub value_data: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CocCocLockPlan {
    /// Layer 1: Group Policy Registry keys disabling BackgroundMode, DoH, QUIC, Newsfeed, and enforcing URLBlocklist.
    pub registry_policies: Vec<RegistryPolicyEntry>,
    /// Layer 2: Windows Firewall rules blocking TCP & UDP (including UDP 443 QUIC) outside Teacher LAN subnet.
    pub firewall_commands: Vec<String>,
    /// Layer 2 rollback: Commands removing only Firewall rules created by hard Internet lock.
    pub firewall_rollback_commands: Vec<String>,
    /// Layer 3: Full process-tree termination commands killing background tray, Sidebar, and PiP windows.
    pub kill_tree_commands: Vec<String>,
    /// Layer 4: Clean rollback commands removing only QLPM-created rules & policies.
    pub rollback_commands: Vec<String>,
}

/// Derive a `/24` LAN subnet CIDR from a teacher IPv4 address (e.g. `10.20.30.4` -> `10.20.30.0/24`).
/// Falls back to `192.168.1.0/24` if the input is not a valid non-loopback IPv4 address.
pub fn derive_lan_subnet_from_ip(ip_or_addr: &str) -> String {
    let host = ip_or_addr
        .trim()
        .split(':')
        .next()
        .unwrap_or("")
        .trim();
    let octets: Vec<u8> = host
        .split('.')
        .filter_map(|p| p.parse::<u8>().ok())
        .collect();
    if octets.len() == 4 && octets[0] != 127 {
        format!("{}.{}.{}.0/24", octets[0], octets[1], octets[2])
    } else {
        "192.168.1.0/24".to_string()
    }
}

/// Build the complete 4-layer Cốc Cốc & Chromium hard lock plan.
pub fn build_coccoc_lock_plan(
    blocked_domains: &[String],
    teacher_lan_subnet: &str,
    hard_internet_lock: bool,
) -> CocCocLockPlan {
    let mut registry_policies = Vec::new();
    let mut rollback_commands = Vec::new();

    for root in CHROMIUM_POLICY_ROOTS {
        // Layer 1a: Permanently disable background mode (stops Cốc Cốc tray/sidebar background running!)
        registry_policies.push(RegistryPolicyEntry {
            hive_key: (*root).to_string(),
            value_name: "BackgroundModeEnabled".to_string(),
            value_type: "REG_DWORD",
            value_data: "0".to_string(),
        });
        // Layer 1b: Disable DNS-over-HTTPS so Cốc Cốc cannot bypass local DNS/hosts/filter
        registry_policies.push(RegistryPolicyEntry {
            hive_key: (*root).to_string(),
            value_name: "DnsOverHttpsMode".to_string(),
            value_type: "REG_SZ",
            value_data: "off".to_string(),
        });
        // Layer 1c: Disable QUIC (UDP 443) anti-bypass
        registry_policies.push(RegistryPolicyEntry {
            hive_key: (*root).to_string(),
            value_name: "QuicAllowed".to_string(),
            value_type: "REG_DWORD",
            value_data: "0".to_string(),
        });
        // Layer 1d: Clean New Tab & enforce SafeSearch / YouTube Restricted mode
        registry_policies.push(RegistryPolicyEntry {
            hive_key: (*root).to_string(),
            value_name: "NewTabPageLocation".to_string(),
            value_type: "REG_SZ",
            value_data: "about:blank".to_string(),
        });
        registry_policies.push(RegistryPolicyEntry {
            hive_key: (*root).to_string(),
            value_name: "ForceGoogleSafeSearch".to_string(),
            value_type: "REG_DWORD",
            value_data: "1".to_string(),
        });
        registry_policies.push(RegistryPolicyEntry {
            hive_key: (*root).to_string(),
            value_name: "ForceYouTubeRestrict".to_string(),
            value_type: "REG_DWORD",
            value_data: "2".to_string(),
        });
        registry_policies.push(RegistryPolicyEntry {
            hive_key: (*root).to_string(),
            value_name: "IncognitoModeAvailability".to_string(),
            value_type: "REG_DWORD",
            value_data: "1".to_string(),
        });

        // Layer 1e: Core Chromium URLBlocklist (applies to normal tabs, Sidebar, iframes, and PiP)
        let blocklist_key = format!(r"{root}\URLBlocklist");
        for (idx, domain) in blocked_domains.iter().enumerate() {
            registry_policies.push(RegistryPolicyEntry {
                hive_key: blocklist_key.clone(),
                value_name: (idx + 1).to_string(),
                value_type: "REG_SZ",
                value_data: domain.clone(),
            });
        }

        rollback_commands.push(format!(r#"reg delete "{root}\URLBlocklist" /f"#));
        for val in [
            "BackgroundModeEnabled",
            "DnsOverHttpsMode",
            "QuicAllowed",
            "NewTabPageLocation",
            "ForceGoogleSafeSearch",
            "ForceYouTubeRestrict",
            "IncognitoModeAvailability",
        ] {
            rollback_commands.push(format!(r#"reg delete "{root}" /v "{val}" /f"#));
        }
    }

    // Build firewall rollback commands unconditionally so disabling hard lock always cleans up.
    let mut firewall_rollback_commands = vec![
        r#"netsh advfirewall firewall delete rule name="QLPM_Allow_Teacher_LAN""#.to_string(),
    ];
    for (label, _) in BROWSER_EXECUTABLES {
        for proto in ["TCP", "UDP"] {
            let rule_name = format!("{FIREWALL_RULE_PREFIX}{label}_{proto}");
            firewall_rollback_commands.push(format!(
                r#"netsh advfirewall firewall delete rule name="{rule_name}""#
            ));
        }
    }
    rollback_commands.extend(firewall_rollback_commands.iter().cloned());

    // Layer 2: Windows Firewall outbound block (TCP + UDP, preserving LAN Teacher subnet)
    let mut firewall_commands = Vec::new();
    if hard_internet_lock {
        firewall_commands.push(format!(
            r#"netsh advfirewall firewall add rule name="QLPM_Allow_Teacher_LAN" dir=out action=allow remoteip={teacher_lan_subnet} enable=yes"#
        ));

        for (label, exe_path) in BROWSER_EXECUTABLES {
            for proto in ["TCP", "UDP"] {
                let rule_name = format!("{FIREWALL_RULE_PREFIX}{label}_{proto}");
                firewall_commands.push(format!(
                    r#"netsh advfirewall firewall add rule name="{rule_name}" dir=out action=block program="{exe_path}" protocol={proto} enable=yes"#
                ));
            }
        }
    }

    // Layer 3: Full process-tree termination (kills Cốc Cốc system tray background, Sidebar & active video PiP)
    let kill_tree_commands = if hard_internet_lock {
        vec![
            "taskkill /F /T /IM browser.exe".to_string(),
            "taskkill /F /T /IM CocCocUpdate.exe".to_string(),
            "taskkill /F /T /IM chrome.exe".to_string(),
            "taskkill /F /T /IM msedge.exe".to_string(),
            "taskkill /F /T /IM firefox.exe".to_string(),
        ]
    } else {
        Vec::new()
    };

    CocCocLockPlan {
        registry_policies,
        firewall_commands,
        firewall_rollback_commands,
        kill_tree_commands,
        rollback_commands,
    }
}

/// Apply the 4-layer lock plan on Windows (no-op dry-run on non-Windows dev/test hosts).
pub fn apply_lock_plan(plan: &CocCocLockPlan) -> Result<String, String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        for pol in &plan.registry_policies {
            let _ = Command::new("reg")
                .args([
                    "add",
                    &pol.hive_key,
                    "/v",
                    &pol.value_name,
                    "/t",
                    pol.value_type,
                    "/d",
                    &pol.value_data,
                    "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }
        for cmd in &plan.firewall_commands {
            let _ = Command::new("cmd")
                .args(["/C", cmd])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }
        for cmd in &plan.kill_tree_commands {
            let _ = Command::new("cmd")
                .args(["/C", cmd])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }
        Ok(format!(
            "Đã áp dụng khóa Cốc Cốc 4 lớp ({} policy, {} rule firewall, {} lệnh diệt cây tiến trình).",
            plan.registry_policies.len(),
            plan.firewall_commands.len(),
            plan.kill_tree_commands.len()
        ))
    }
    #[cfg(not(windows))]
    {
        Ok(format!(
            "[Dry-run non-Windows] Sẵn sàng áp dụng khóa Cốc Cốc 4 lớp ({} policy, {} rule firewall, {} lệnh diệt cây tiến trình).",
            plan.registry_policies.len(),
            plan.firewall_commands.len(),
            plan.kill_tree_commands.len()
        ))
    }
}

/// Roll back only the hard Internet lock Firewall rules (keeps baseline SafeGuard registry policies active).
pub fn rollback_firewall_lock(plan: &CocCocLockPlan) -> Result<String, String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        for cmd in &plan.firewall_rollback_commands {
            let _ = Command::new("cmd")
                .args(["/C", cmd])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }
        Ok(format!(
            "Đã gỡ {} rule Firewall khóa cứng (giữ nguyên SafeGuard chạy nền).",
            plan.firewall_rollback_commands.len()
        ))
    }
    #[cfg(not(windows))]
    {
        Ok(format!(
            "[Dry-run non-Windows] Sẵn sàng gỡ {} rule Firewall khóa cứng (giữ nguyên SafeGuard chạy nền).",
            plan.firewall_rollback_commands.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coccoc_hard_lock_disables_background_doh_quic_and_kills_tree() {
        let domains = vec!["tiktok.com".to_string(), "*.tiktokcdn.com".to_string()];
        let plan = build_coccoc_lock_plan(&domains, "192.168.1.0/24", true);

        assert!(plan.registry_policies.iter().any(|p| {
            p.hive_key.contains("CocCoc")
                && p.value_name == "BackgroundModeEnabled"
                && p.value_data == "0"
        }));
        assert!(plan.registry_policies.iter().any(|p| {
            p.hive_key.contains("CocCoc")
                && p.value_name == "DnsOverHttpsMode"
                && p.value_data == "off"
        }));
        assert!(plan.registry_policies.iter().any(|p| {
            p.hive_key.contains("CocCoc")
                && p.value_name == "QuicAllowed"
                && p.value_data == "0"
        }));
        assert!(plan.firewall_commands.iter().any(|c| c.contains("protocol=UDP") && c.contains("browser.exe")));
        assert!(plan.firewall_commands.iter().any(|c| c.contains("QLPM_Allow_Teacher_LAN")));
        assert!(plan.firewall_rollback_commands.iter().any(|c| c.contains("QLPM_Block_Browser_CocCoc_UDP")));
        assert!(plan.kill_tree_commands.iter().any(|c| c == "taskkill /F /T /IM browser.exe"));
        assert!(!plan.rollback_commands.is_empty());

        // Disabling hard lock still produces full firewall rollback commands
        let unlock_plan = build_coccoc_lock_plan(&domains, "10.0.5.0/24", false);
        assert!(unlock_plan.firewall_commands.is_empty());
        assert_eq!(unlock_plan.firewall_rollback_commands.len(), plan.firewall_rollback_commands.len());
    }

    #[test]
    fn derives_lan_subnet_from_teacher_ip() {
        assert_eq!(derive_lan_subnet_from_ip("10.20.30.4:45450"), "10.20.30.0/24");
        assert_eq!(derive_lan_subnet_from_ip("172.16.8.100"), "172.16.8.0/24");
        assert_eq!(derive_lan_subnet_from_ip("127.0.0.1:45450"), "192.168.1.0/24");
        assert_eq!(derive_lan_subnet_from_ip("invalid"), "192.168.1.0/24");
    }
}
