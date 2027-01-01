//! Hard Internet / Cốc Cốc locks for Chromium browsers (C8/C9 rewrite).
//!
//! `SetRules` has two distinct browser scopes:
//! - `internet_lock`: every known browser is blocked outside the teacher LAN
//!   and Chromium policies are written for Cốc Cốc, Chrome and Edge.
//! - `coccoc_lock`: only Cốc Cốc (`browser.exe`) gets the outside-LAN
//!   firewall block and Cốc Cốc policies (background mode off, DoH/QUIC off,
//!   URL blocklist, ...); other browsers and learning apps are untouched.
//! Internet scope is a superset of Cốc Cốc scope. The session layer tracks
//! the two desired/applied states separately and reconciles the effective
//! scope, so turning one off never silently removes the other.
//!
//! Model: the Cốc Cốc lock is ON by default — the agent applies it at
//! startup and again on connect (real teacher subnet) without waiting for
//! a teacher packet and without asking the student; only a teacher
//! `SetRules` turning it off rolls it back. When a lock is applied, the agent
//!   1. backs up the current registry policy values to a file beside the agent
//!      config, then writes Chromium policies (background mode off, DoH off,
//!      QUIC off, URLBlocklist, ...);
//!   2. adds Windows Firewall outbound BLOCK rules per browser program whose
//!      `remoteip` is the complement of the teacher LAN subnet — so LAN traffic
//!      (including the teacher PC) is untouched while everything outside the LAN
//!      is blocked. (The old "Allow LAN + Block program" model never worked:
//!      a program block rule wins over an allow rule in Windows Firewall.)
//!   3. terminates running browser processes (single process, no tree kill)
//!      ONLY on an explicit teacher transition to on. The automatic
//!      default application clears the kill list so unsaved student work
//!      in an already-open browser is not destroyed blindly; honest limit:
//!      connections that browser already established may continue until it
//!      is closed, while new outside-LAN connections are firewall-blocked
//!      and the policies (background mode off, URL blocklist incl. TikTok)
//!      govern every new launch. There is no verified dedicated
//!      Sidebar/Picture-in-Picture policy for Cốc Cốc here — Sidebar/PiP
//!      internet content is stopped by the same firewall/URL blocklist,
//!      not by a claimed PiP switch.
//!
//! Every `netsh`/`reg` invocation is an argv array (never `cmd /C`, never string
//! interpolation of the subnet) and its exit code is checked: failures are
//! returned as `Err` and trigger rollback of whatever was already applied —
//! the teacher never receives a fake success ACK.
//!
//! Disabling hard lock really rolls back: firewall rules are deleted and the
//! registry values are restored from the backup (values that were absent are
//! deleted again). If the backup file is missing, only values that exactly
//! match QLPM's own policy values are removed, so a school's pre-existing
//! policies are never wiped.
//!
//! Internet scope additionally adds program-independent outbound BLOCK
//! rules for the IPv4 complement of the teacher LAN and for global IPv6
//! (2000::/3), so portable/renamed browsers and non-browser apps cannot
//! bypass it by path; LAN/ULA/link-local traffic stays reachable. Rules
//! are verified to exist after adding; a missing rule fails the lock
//! instead of reporting fake success. Admin rights are still required
//! for netsh/HKLM; without them apply fails and is reported.

use std::path::{Path, PathBuf};

pub const FIREWALL_RULE_PREFIX: &str = "QLPM_Block_Browser_";
/// Rule prefix for the Cốc Cốc-only scope. Distinct from the Internet scope
/// so plans/acks/tests can tell the two locks apart; rollback deletes both.
pub const COCCOC_FIREWALL_RULE_PREFIX: &str = "QLPM_Block_CocCocOnly_";
/// Program-independent Internet-lock rules (all apps, outside LAN only).
pub const INTERNET_FIREWALL_RULE_PREFIX: &str = "QLPM_Block_Internet_";
/// Legacy allow rule from v1.1; always cleaned up on apply/rollback.
pub const LEGACY_ALLOW_RULE: &str = "QLPM_Allow_Teacher_LAN";

pub const BROWSER_EXECUTABLES: &[(&str, &str)] = &[
    (
        "CocCoc",
        r"%LOCALAPPDATA%\CocCoc\Browser\Application\browser.exe",
    ),
    (
        "CocCoc_PF",
        r"%ProgramFiles%\CocCoc\Browser\Application\browser.exe",
    ),
    (
        "CocCoc_PF86",
        r"%ProgramFiles(x86)%\CocCoc\Browser\Application\browser.exe",
    ),
    (
        "Chrome",
        r"%ProgramFiles%\Google\Chrome\Application\chrome.exe",
    ),
    (
        "Chrome_PF86",
        r"%ProgramFiles(x86)%\Google\Chrome\Application\chrome.exe",
    ),
    (
        "Chrome_User",
        r"%LOCALAPPDATA%\Google\Chrome\Application\chrome.exe",
    ),
    (
        "Edge",
        r"%ProgramFiles(x86)%\Microsoft\Edge\Application\msedge.exe",
    ),
    (
        "Edge_PF",
        r"%ProgramFiles%\Microsoft\Edge\Application\msedge.exe",
    ),
    ("Firefox", r"%ProgramFiles%\Mozilla Firefox\firefox.exe"),
    (
        "Firefox_PF86",
        r"%ProgramFiles(x86)%\Mozilla Firefox\firefox.exe",
    ),
    (
        "Brave",
        r"%ProgramFiles%\BraveSoftware\Brave-Browser\Application\brave.exe",
    ),
    (
        "Brave_User",
        r"%LOCALAPPDATA%\BraveSoftware\Brave-Browser\Application\brave.exe",
    ),
    ("Opera", r"%LOCALAPPDATA%\Programs\Opera\opera.exe"),
    ("OperaGX", r"%LOCALAPPDATA%\Programs\Opera GX\opera.exe"),
    ("Vivaldi", r"%LOCALAPPDATA%\Vivaldi\Application\vivaldi.exe"),
    (
        "Vivaldi_PF",
        r"%ProgramFiles%\Vivaldi\Application\vivaldi.exe",
    ),
    (
        "Yandex",
        r"%LOCALAPPDATA%\Yandex\YandexBrowser\Application\browser.exe",
    ),
    (
        "Firefox_User",
        r"%LOCALAPPDATA%\Mozilla Firefox\firefox.exe",
    ),
    (
        "Edge_User",
        r"%LOCALAPPDATA%\Microsoft\Edge\Application\msedge.exe",
    ),
];

/// Browser image names terminated when hard lock is enabled (no tree kill).
pub const BROWSER_IMAGE_NAMES: &[&str] = &[
    "browser.exe",
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "vivaldi.exe",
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

/// Effective browser-lock scope. `Internet` is a superset of `CocCoc`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserLockScope {
    Internet,
    CocCoc,
}

impl BrowserLockScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Internet => "khóa Internet cứng",
            Self::CocCoc => "khóa nền/trình duyệt Cốc Cốc",
        }
    }

    fn firewall_rule_prefix(self) -> &'static str {
        match self {
            Self::Internet => FIREWALL_RULE_PREFIX,
            Self::CocCoc => COCCOC_FIREWALL_RULE_PREFIX,
        }
    }

    fn includes_browser_label(self, label: &str) -> bool {
        match self {
            Self::Internet => true,
            Self::CocCoc => label.starts_with("CocCoc"),
        }
    }

    fn includes_policy_root(self, root: &str) -> bool {
        match self {
            Self::Internet => true,
            Self::CocCoc => root.contains(r"Policies\CocCoc\"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CocCocLockPlan {
    pub scope: BrowserLockScope,
    pub hard_lock: bool,
    /// Validated, normalized teacher LAN subnet (`a.b.c.d/prefix`).
    pub teacher_lan_subnet: String,
    /// Registry policies to write. Empty unless the lock scope is enabled;
    /// the default Cốc Cốc scope is applied at agent startup/connect.
    pub registry_policies: Vec<RegistryPolicyEntry>,
    /// netsh argv arrays adding the complement block rules.
    pub firewall_add_commands: Vec<Vec<String>>,
    /// netsh argv arrays deleting every QLPM rule (incl. the legacy allow rule).
    pub firewall_delete_commands: Vec<Vec<String>>,
    /// Browser image names to terminate when enabling hard lock.
    pub kill_image_names: Vec<String>,
}

// ---------------------------------------------------------------------------
// CIDR parsing / complement (pure, unit-tested)
// ---------------------------------------------------------------------------

/// Strictly parse an IPv4 CIDR `a.b.c.d/prefix` (prefix 0..=32, no leading
/// zeros, no extra characters). Returns the normalized network address and
/// prefix. Anything else — including shell metacharacters — is rejected (C8).
pub fn parse_ipv4_cidr(raw: &str) -> Result<(u32, u8), String> {
    let s = raw.trim();
    let (ip_part, prefix_part) = s
        .split_once('/')
        .ok_or_else(|| format!("Subnet không đúng dạng CIDR a.b.c.d/prefix: '{raw}'"))?;
    if prefix_part.is_empty()
        || prefix_part.len() > 2
        || !prefix_part.chars().all(|c| c.is_ascii_digit())
        || (prefix_part.len() > 1 && prefix_part.starts_with('0'))
    {
        return Err(format!("Prefix CIDR không hợp lệ: '{raw}'"));
    }
    let prefix: u8 = prefix_part
        .parse()
        .map_err(|_| format!("Prefix CIDR không hợp lệ: '{raw}'"))?;
    if prefix > 32 {
        return Err(format!("Prefix CIDR phải trong 0..=32: '{raw}'"));
    }
    let octets: Vec<&str> = ip_part.split('.').collect();
    if octets.len() != 4 {
        return Err(format!("Địa chỉ IPv4 không hợp lệ: '{raw}'"));
    }
    let mut ip: u32 = 0;
    for octet in octets {
        if octet.is_empty()
            || octet.len() > 3
            || !octet.chars().all(|c| c.is_ascii_digit())
            || (octet.len() > 1 && octet.starts_with('0'))
        {
            return Err(format!("Địa chỉ IPv4 không hợp lệ: '{raw}'"));
        }
        let value: u32 = octet
            .parse()
            .map_err(|_| format!("Địa chỉ IPv4 không hợp lệ: '{raw}'"))?;
        if value > 255 {
            return Err(format!("Địa chỉ IPv4 không hợp lệ: '{raw}'"));
        }
        ip = (ip << 8) | value;
    }
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    Ok((ip & mask, prefix))
}

pub fn format_ipv4(ip: u32) -> String {
    format!(
        "{}.{}.{}.{}",
        (ip >> 24) & 0xFF,
        (ip >> 16) & 0xFF,
        (ip >> 8) & 0xFF,
        ip & 0xFF
    )
}

pub fn format_cidr(network: u32, prefix: u8) -> String {
    format!("{}/{}", format_ipv4(network), prefix)
}

/// Decompose `[start, end_exclusive)` (u64 to cover the full IPv4 space) into
/// the minimal list of CIDR blocks.
fn range_to_cidrs(mut start: u64, end_exclusive: u64, out: &mut Vec<(u32, u8)>) {
    while start < end_exclusive {
        let max_align = if start == 0 {
            32
        } else {
            start.trailing_zeros().min(32)
        };
        let remaining = end_exclusive - start;
        let max_fit = 63 - remaining.leading_zeros();
        let host_bits = max_align.min(max_fit).min(32);
        out.push((start as u32, (32 - host_bits) as u8));
        start += 1u64 << host_bits;
    }
}

/// CIDR blocks covering everything OUTSIDE `network/prefix` (the complement
/// used as the firewall `remoteip` list). Empty for `/0`.
pub fn cidr_complement(network: u32, prefix: u8) -> Vec<(u32, u8)> {
    let size: u64 = 1u64 << (32 - prefix);
    let start = network as u64;
    let end = start + size;
    let mut out = Vec::new();
    range_to_cidrs(0, start, &mut out);
    range_to_cidrs(end, 1u64 << 32, &mut out);
    out
}

/// Derive a `/24` LAN subnet CIDR from a teacher IPv4 address.
/// Falls back to `192.168.1.0/24` for loopback/invalid input.
pub fn derive_lan_subnet_from_ip(ip_or_addr: &str) -> String {
    let host = ip_or_addr.trim().split(':').next().unwrap_or("").trim();
    if let Ok((network, _)) = parse_ipv4_cidr(&format!("{host}/24")) {
        if (network >> 24) != 127 && network != 0 {
            return format_cidr(network, 24);
        }
    }
    "192.168.1.0/24".to_string()
}

// ---------------------------------------------------------------------------
// Plan construction
// ---------------------------------------------------------------------------

fn registry_policies_for_scope(
    blocked_domains: &[String],
    scope: BrowserLockScope,
) -> Vec<RegistryPolicyEntry> {
    let mut policies = Vec::new();
    for root in CHROMIUM_POLICY_ROOTS
        .iter()
        .copied()
        .filter(|root| scope.includes_policy_root(root))
    {
        for (name, ty, data) in [
            ("BackgroundModeEnabled", "REG_DWORD", "0"),
            ("DnsOverHttpsMode", "REG_SZ", "off"),
            ("QuicAllowed", "REG_DWORD", "0"),
            ("NewTabPageLocation", "REG_SZ", "about:blank"),
            ("ForceGoogleSafeSearch", "REG_DWORD", "1"),
            ("ForceYouTubeRestrict", "REG_DWORD", "2"),
            ("IncognitoModeAvailability", "REG_DWORD", "1"),
        ] {
            policies.push(RegistryPolicyEntry {
                hive_key: (*root).to_string(),
                value_name: name.to_string(),
                value_type: ty,
                value_data: data.to_string(),
            });
        }
        let blocklist_key = format!(r"{root}\URLBlocklist");
        // Giới hạn số dòng URLBlocklist, bỏ trùng và đánh số lại liên
        // tục 1..N sau khi lọc (không để lỗ số, không ghi hàng nghìn
        // giá trị registry từ danh sách domain phình bất thường).
        let mut seen_domains: Vec<String> = Vec::new();
        for domain in blocked_domains {
            if seen_domains.len() >= MAX_URLBLOCKLIST_ENTRIES {
                break;
            }
            let domain = domain.trim();
            if !is_valid_urlblocklist_value(domain) {
                continue;
            }
            let low = domain.to_ascii_lowercase();
            if seen_domains.contains(&low) {
                continue;
            }
            seen_domains.push(low);
            policies.push(RegistryPolicyEntry {
                hive_key: blocklist_key.clone(),
                value_name: seen_domains.len().to_string(),
                value_type: "REG_SZ",
                value_data: domain.to_string(),
            });
        }
    }
    policies
}

fn registry_policies_for(blocked_domains: &[String]) -> Vec<RegistryPolicyEntry> {
    registry_policies_for_scope(blocked_domains, BrowserLockScope::Internet)
}

/// Expand a browser path template. `%LOCALAPPDATA%` resolves to the current
/// console session user's profile first (C9), not the agent account's.
fn expand_browser_path(template: &str) -> Option<String> {
    if let Some(rest) = template.strip_prefix(r"%LOCALAPPDATA%\") {
        if let Some(local) = crate::win_os::session_local_app_data() {
            return Some(local.join(rest).to_string_lossy().into_owned());
        }
    }
    match crate::actions::expand_env_vars(template) {
        Some(expanded) => Some(expanded),
        // Off Windows this is a dry-run plan; keep the template so the plan
        // still lists every known browser. On Windows the variables exist.
        #[cfg(not(windows))]
        None => Some(template.to_string()),
        #[cfg(windows)]
        None => None,
    }
}

fn firewall_delete_commands() -> Vec<Vec<String>> {
    let mut commands = vec![vec![
        "netsh.exe".into(),
        "advfirewall".into(),
        "firewall".into(),
        "delete".into(),
        "rule".into(),
        format!("name={LEGACY_ALLOW_RULE}"),
    ]];
    for suffix in ["All_TCP", "All_UDP", "All_TCP6", "All_UDP6"] {
        commands.push(vec![
            "netsh.exe".into(),
            "advfirewall".into(),
            "firewall".into(),
            "delete".into(),
            "rule".into(),
            format!("name={INTERNET_FIREWALL_RULE_PREFIX}{suffix}"),
        ]);
    }
    for (label, _) in BROWSER_EXECUTABLES {
        for prefix in [FIREWALL_RULE_PREFIX, COCCOC_FIREWALL_RULE_PREFIX] {
            for proto in ["TCP", "UDP", "TCP6", "UDP6"] {
                commands.push(vec![
                    "netsh.exe".into(),
                    "advfirewall".into(),
                    "firewall".into(),
                    "delete".into(),
                    "rule".into(),
                    format!("name={prefix}{label}_{proto}"),
                ]);
            }
        }
    }
    commands
}

/// Build an apply plan for one effective browser-lock scope. The subnet is
/// strictly validated (C8); an invalid subnet is an error, never
/// interpolated into a command.
pub fn build_browser_lock_plan(
    blocked_domains: &[String],
    teacher_lan_subnet: &str,
    scope: BrowserLockScope,
) -> Result<CocCocLockPlan, String> {
    // On Windows only browsers that are actually installed get a firewall
    // rule (netsh would reject/ignore a program path that does not exist,
    // and a school PC without Cốc Cốc must not fail the whole lock).
    // Off Windows this is a dry-run plan, so every known browser is listed.
    build_browser_lock_plan_with_existence(blocked_domains, teacher_lan_subnet, scope, &|path| {
        #[cfg(windows)]
        {
            path.is_file()
        }
        #[cfg(not(windows))]
        {
            let _ = path;
            true
        }
    })
}

/// Plan builder with the installed-browser check injected, so tests can
/// verify the full plan deterministically on any machine. Without this, a
/// Windows CI runner with no Cốc Cốc installed produces an empty
/// `firewall_add_commands` for the CocCoc scope even though the plan logic
/// is correct (this is exactly what failed the 89a7d3f Windows build),
/// while a Linux dev box lists every browser.
fn build_browser_lock_plan_with_existence(
    blocked_domains: &[String],
    teacher_lan_subnet: &str,
    scope: BrowserLockScope,
    exe_exists: &dyn Fn(&Path) -> bool,
) -> Result<CocCocLockPlan, String> {
    let (network, prefix) = parse_ipv4_cidr(teacher_lan_subnet)?;
    let subnet = format_cidr(network, prefix);

    let complement = cidr_complement(network, prefix);
    let remote_ip_list = complement
        .iter()
        .map(|(net, pfx)| format_cidr(*net, *pfx))
        .collect::<Vec<_>>()
        .join(",");

    let mut firewall_add_commands = Vec::new();
    if scope == BrowserLockScope::Internet && !complement.is_empty() {
        // Program-independent block: portable/renamed browsers and any
        // other app are covered, not only known install paths. LAN
        // (teacher PC, DNS/router inside subnet) is excluded by the
        // complement; global IPv6 is blocked while ULA/link-local stay.
        for (suffix, proto, remote) in [
            ("All_TCP", "TCP", remote_ip_list.as_str()),
            ("All_UDP", "UDP", remote_ip_list.as_str()),
            ("All_TCP6", "TCP", "2000::/3"),
            ("All_UDP6", "UDP", "2000::/3"),
        ] {
            firewall_add_commands.push(vec![
                "netsh.exe".into(),
                "advfirewall".into(),
                "firewall".into(),
                "add".into(),
                "rule".into(),
                format!("name={INTERNET_FIREWALL_RULE_PREFIX}{suffix}"),
                "dir=out".into(),
                "action=block".into(),
                format!("protocol={proto}"),
                format!("remoteip={remote}"),
                "profile=any".into(),
                "enable=yes".into(),
            ]);
        }
    }
    if !complement.is_empty() {
        for (label, template) in BROWSER_EXECUTABLES
            .iter()
            .copied()
            .filter(|(label, _)| scope.includes_browser_label(label))
        {
            let Some(exe_path) = expand_browser_path(template) else {
                continue;
            };
            if !exe_exists(Path::new(&exe_path)) {
                continue;
            }
            for proto in ["TCP", "UDP"] {
                firewall_add_commands.push(vec![
                    "netsh.exe".into(),
                    "advfirewall".into(),
                    "firewall".into(),
                    "add".into(),
                    "rule".into(),
                    format!("name={}{label}_{proto}", scope.firewall_rule_prefix()),
                    "dir=out".into(),
                    "action=block".into(),
                    format!("program={exe_path}"),
                    format!("protocol={proto}"),
                    format!("remoteip={remote_ip_list}"),
                    "profile=any".into(),
                    "enable=yes".into(),
                ]);
                if scope == BrowserLockScope::CocCoc {
                    firewall_add_commands.push(vec![
                        "netsh.exe".into(),
                        "advfirewall".into(),
                        "firewall".into(),
                        "add".into(),
                        "rule".into(),
                        format!("name={}{label}_{proto}6", scope.firewall_rule_prefix()),
                        "dir=out".into(),
                        "action=block".into(),
                        format!("program={exe_path}"),
                        format!("protocol={proto}"),
                        "remoteip=2000::/3".into(),
                        "profile=any".into(),
                        "enable=yes".into(),
                    ]);
                }
            }
        }
    }

    Ok(CocCocLockPlan {
        scope,
        hard_lock: true,
        teacher_lan_subnet: subnet,
        registry_policies: registry_policies_for_scope(blocked_domains, scope),
        firewall_add_commands,
        firewall_delete_commands: firewall_delete_commands(),
        kill_image_names: match scope {
            BrowserLockScope::Internet => {
                BROWSER_IMAGE_NAMES.iter().map(|s| s.to_string()).collect()
            }
            // Cốc Cốc-only scope must not close Chrome/Edge/Firefox or any
            // learning application.
            BrowserLockScope::CocCoc => vec!["browser.exe".to_string()],
        },
    })
}

/// Full rollback plan: delete both scopes' firewall rules and restore every
/// Chromium policy QLPM may have written (including URLBlocklist values, so
/// the no-backup fallback can recognise and remove QLPM's exact values).
pub fn build_browser_lock_rollback_plan(
    blocked_domains: &[String],
    teacher_lan_subnet: &str,
) -> Result<CocCocLockPlan, String> {
    let (network, prefix) = parse_ipv4_cidr(teacher_lan_subnet)?;
    Ok(CocCocLockPlan {
        scope: BrowserLockScope::Internet,
        hard_lock: false,
        teacher_lan_subnet: format_cidr(network, prefix),
        registry_policies: registry_policies_for(blocked_domains),
        firewall_add_commands: Vec::new(),
        firewall_delete_commands: firewall_delete_commands(),
        kill_image_names: Vec::new(),
    })
}

/// Backwards-compatible hard-Internet plan builder. `true` is Internet scope;
/// `false` is the legacy empty unlock plan (callers that need a real rollback
/// should use [`build_browser_lock_rollback_plan`] so URLBlocklist policy
/// values are included in the fallback cleanup).
pub fn build_coccoc_lock_plan(
    blocked_domains: &[String],
    teacher_lan_subnet: &str,
    hard_internet_lock: bool,
) -> Result<CocCocLockPlan, String> {
    if hard_internet_lock {
        return build_browser_lock_plan(
            blocked_domains,
            teacher_lan_subnet,
            BrowserLockScope::Internet,
        );
    }
    let (network, prefix) = parse_ipv4_cidr(teacher_lan_subnet)?;
    Ok(CocCocLockPlan {
        scope: BrowserLockScope::Internet,
        hard_lock: false,
        teacher_lan_subnet: format_cidr(network, prefix),
        registry_policies: Vec::new(),
        firewall_add_commands: Vec::new(),
        firewall_delete_commands: firewall_delete_commands(),
        kill_image_names: Vec::new(),
    })
}

// ---------------------------------------------------------------------------
// Registry backup / restore (pure serialization, unit-tested)
// ---------------------------------------------------------------------------

/// One backed-up registry value; `None` data means the value was absent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryBackupEntry {
    pub hive_key: String,
    pub value_name: String,
    pub value_type: Option<String>,
    pub value_data: Option<String>,
}

fn escape_field(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

fn unescape_field(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn serialize_registry_backup(entries: &[RegistryBackupEntry]) -> String {
    let mut out = String::from("# QLPM-AI registry policy backup v1\n");
    for e in entries {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            escape_field(&e.hive_key),
            escape_field(&e.value_name),
            escape_field(e.value_type.as_deref().unwrap_or("-")),
            escape_field(e.value_data.as_deref().unwrap_or("-")),
        ));
    }
    out
}

/// Allowlist chặt cho tệp sao lưu policy trình duyệt: chỉ đúng các
/// (hive_key, value_name) mà QLPM tự ghi mới được khôi phục. Tệp sao lưu
/// bị sửa/thay (học sinh ghi được thư mục logs) chứa khóa ngoài danh
/// sách — ví dụ `...\\CurrentVersion\\Run` — bị từ chối toàn bộ khi
/// parse, không khôi phục một phần.
pub fn is_allowed_browser_backup_entry(hive_key: &str, value_name: &str) -> bool {
    const POLICY_VALUE_NAMES: &[&str] = &[
        "BackgroundModeEnabled",
        "DnsOverHttpsMode",
        "QuicAllowed",
        "NewTabPageLocation",
        "ForceGoogleSafeSearch",
        "ForceYouTubeRestrict",
        "IncognitoModeAvailability",
    ];
    for root in CHROMIUM_POLICY_ROOTS {
        if hive_key == *root {
            return POLICY_VALUE_NAMES.contains(&value_name);
        }
        if hive_key == format!(r"{root}\URLBlocklist") {
            // URLBlocklist đánh số 1, 2, 3... theo thứ tự domain chặn,
            // tối đa MAX_URLBLOCKLIST_ENTRIES dòng mỗi root.
            return value_name
                .parse::<usize>()
                .map(|n| (1..=MAX_URLBLOCKLIST_ENTRIES).contains(&n))
                .unwrap_or(false)
                && !value_name.starts_with('0');
        }
    }
    false
}

/// Số dòng URLBlocklist tối đa mỗi root policy (kế hoạch ghi, tệp sao
/// lưu và khôi phục đều bị chặn ở giới hạn này).
pub const MAX_URLBLOCKLIST_ENTRIES: usize = 512;
/// Tổng số mục sao lưu policy trình duyệt tối đa: 3 root x (7 policy
/// cố định + URLBlocklist).
pub const MAX_BROWSER_BACKUP_ENTRIES: usize =
    CHROMIUM_POLICY_ROOTS.len() * (7 + MAX_URLBLOCKLIST_ENTRIES);

/// Giá trị một dòng URLBlocklist hợp lệ: mẫu host/URL của Chromium,
/// không khoảng trắng/ký tự điều khiển/ngoặc kép/gạch chéo ngược.
pub fn is_valid_urlblocklist_value(data: &str) -> bool {
    !data.is_empty()
        && data.len() <= 1024
        && data.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(
                    c,
                    '.' | '*'
                        | '_'
                        | '~'
                        | ':'
                        | '/'
                        | '?'
                        | '#'
                        | '['
                        | ']'
                        | '@'
                        | '!'
                        | '$'
                        | '&'
                        | '\''
                        | '('
                        | ')'
                        | '+'
                        | ','
                        | ';'
                        | '='
                        | '%'
                        | '-'
                )
        })
}

fn parse_dword_data(data: &str) -> Option<u32> {
    let data = data.trim();
    if let Some(hex) = data.strip_prefix("0x").or_else(|| data.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        data.parse::<u32>().ok()
    }
}

/// Ràng buộc kiểu + dữ liệu sao lưu theo đúng khóa/tên policy: tệp sao
/// lưu bị sửa không khôi phục được `QuicAllowed` dạng REG_EXPAND_SZ,
/// `NewTabPageLocation` trỏ trang lạ ngoài http/https/about, hay dòng
/// URLBlocklist chứa nội dung tùy ý. `(None, None)` = giá trị vốn
/// không có, luôn hợp lệ; cặp lệch (có kiểu không dữ liệu) bị từ chối.
pub fn is_valid_browser_backup_entry(
    hive_key: &str,
    value_name: &str,
    value_type: Option<&str>,
    value_data: Option<&str>,
) -> bool {
    if !is_allowed_browser_backup_entry(hive_key, value_name) {
        return false;
    }
    let (ty, data) = match (value_type, value_data) {
        (None, None) => return true,
        (Some(ty), Some(data)) => (ty, data),
        _ => return false,
    };
    if hive_key.ends_with(r"\URLBlocklist") {
        return ty == "REG_SZ" && is_valid_urlblocklist_value(data);
    }
    match value_name {
        "BackgroundModeEnabled" | "QuicAllowed" | "ForceGoogleSafeSearch" => {
            ty == "REG_DWORD" && parse_dword_data(data).map_or(false, |v| v <= 1)
        }
        "ForceYouTubeRestrict" | "IncognitoModeAvailability" => {
            ty == "REG_DWORD" && parse_dword_data(data).map_or(false, |v| v <= 2)
        }
        "DnsOverHttpsMode" => {
            ty == "REG_SZ"
                && ["off", "automatic", "secure"]
                    .iter()
                    .any(|v| data.eq_ignore_ascii_case(v))
        }
        "NewTabPageLocation" => {
            ty == "REG_SZ"
                && data.len() <= 2048
                && !data
                    .chars()
                    .any(|c| c.is_control() || c.is_whitespace() || c == '"')
                && (data.is_empty()
                    || data.starts_with("http://")
                    || data.starts_with("https://")
                    || data.starts_with("about:"))
        }
        _ => false,
    }
}

const ALLOWED_REGISTRY_VALUE_TYPES: &[&str] = &[
    "REG_SZ",
    "REG_EXPAND_SZ",
    "REG_DWORD",
    "REG_QWORD",
    "REG_BINARY",
    "REG_MULTI_SZ",
];

/// Parse tệp sao lưu với ràng buộc (hive_key, value_name, kiểu, dữ
/// liệu) cho trước và giới hạn tổng số mục. Mọi mục ngoài ràng buộc,
/// trùng lặp, kiểu giá trị lạ, dữ liệu quá dài hoặc vượt giới hạn số
/// mục đều làm parse thất bại toàn bộ (fail-closed).
pub fn parse_registry_backup_with(
    raw: &str,
    allow: impl Fn(&str, &str, Option<&str>, Option<&str>) -> bool,
    max_entries: usize,
) -> Result<Vec<RegistryBackupEntry>, String> {
    let mut entries: Vec<RegistryBackupEntry> = Vec::new();
    for line in raw.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() != 4 {
            return Err(format!("Dòng sao lưu registry không hợp lệ: '{line}'"));
        }
        if entries.len() >= max_entries {
            return Err(format!(
                "Tệp sao lưu registry vượt giới hạn {max_entries} mục — từ chối khôi phục"
            ));
        }
        let hive_key = unescape_field(fields[0]);
        let value_name = unescape_field(fields[1]);
        let ty_raw = unescape_field(fields[2]);
        let data_raw = unescape_field(fields[3]);
        let value_type = if ty_raw == "-" {
            None
        } else {
            Some(ty_raw.as_str())
        };
        let value_data = if data_raw == "-" {
            None
        } else {
            Some(data_raw.as_str())
        };
        if !allow(&hive_key, &value_name, value_type, value_data) {
            return Err(format!(
                "Mục sao lưu registry ngoài danh sách cho phép hoặc sai kiểu/dữ liệu theo khóa: '{hive_key}\\{value_name}' — từ chối khôi phục"
            ));
        }
        if entries
            .iter()
            .any(|e| e.hive_key == hive_key && e.value_name == value_name)
        {
            return Err(format!(
                "Mục sao lưu registry bị trùng: '{hive_key}\\{value_name}'"
            ));
        }
        if let Some(ty) = value_type {
            if !ALLOWED_REGISTRY_VALUE_TYPES.contains(&ty) {
                return Err(format!(
                    "Kiểu giá trị registry không cho phép trong bản sao lưu: '{ty}'"
                ));
            }
        }
        if data_raw.len() > 4096 {
            return Err("Dữ liệu sao lưu registry quá dài".to_string());
        }
        entries.push(RegistryBackupEntry {
            hive_key,
            value_name,
            value_type: value_type.map(|ty| ty.to_string()),
            value_data: value_data.map(|data| data.to_string()),
        });
    }
    Ok(entries)
}

/// Parse tệp sao lưu policy trình duyệt (allowlist Chromium của QLPM).
pub fn parse_registry_backup(raw: &str) -> Result<Vec<RegistryBackupEntry>, String> {
    parse_registry_backup_with(
        raw,
        is_valid_browser_backup_entry,
        MAX_BROWSER_BACKUP_ENTRIES,
    )
}

/// Ghi tệp nguyên tử: ghi tệp tạm cùng thư mục, fsync, rồi rename đè.
/// Mất điện/tắt máy giữa chừng không để lại tệp sao lưu nửa vời.
pub fn write_file_atomic(path: &Path, body: &str) -> Result<(), String> {
    use std::io::Write;
    let tmp = path.with_extension("tsv.tmp");
    {
        let mut file = std::fs::File::create(&tmp)
            .map_err(|e| format!("Không ghi được tệp tạm '{}': {e}", tmp.display()))?;
        file.write_all(body.as_bytes())
            .map_err(|e| format!("Không ghi được tệp tạm '{}': {e}", tmp.display()))?;
        let _ = file.sync_all();
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("Không lưu được tệp '{}': {e}", path.display()))
}

/// Parse `reg query <key> /v <name>` output into `(type, data)`.
pub fn parse_reg_query_value(output: &str, value_name: &str) -> Option<(String, String)> {
    for line in output.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix(value_name) {
            let rest = rest.trim_start();
            if !rest.starts_with("REG_") {
                continue;
            }
            let (ty, data) = rest.split_once(char::is_whitespace)?;
            return Some((ty.trim().to_string(), data.trim().to_string()));
        }
    }
    None
}

/// Backup file location: beside the agent config when known
/// (`QLPM_AGENT_CONFIG`), else beside the executable, else temp dir.
pub fn policy_backup_path() -> PathBuf {
    if let Some(cfg) = std::env::var_os("QLPM_AGENT_CONFIG") {
        let cfg = PathBuf::from(cfg);
        if let Some(dir) = cfg.parent() {
            if !dir.as_os_str().is_empty() {
                return dir.join("qlpm_policy_backup.tsv");
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("qlpm_policy_backup.tsv");
        }
    }
    std::env::temp_dir().join("qlpm_policy_backup.tsv")
}

// ---------------------------------------------------------------------------
// Execution (Windows; checked exit codes, rollback on failure)
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod exec {
    use super::*;
    use crate::win_os::run_hidden_command;

    fn run_argv(argv: &[String]) -> Result<String, String> {
        let (program, args) = argv.split_first().ok_or_else(|| "Lệnh rỗng.".to_string())?;
        run_hidden_command(program, args)
            .map_err(|e| format!("Lệnh '{}' thất bại: {e}", argv.join(" ")))
    }

    fn reg_query(hive_key: &str, value_name: &str) -> Option<(String, String)> {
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

    fn reg_add(
        hive_key: &str,
        value_name: &str,
        value_type: &str,
        value_data: &str,
    ) -> Result<(), String> {
        run_argv(&[
            "reg.exe".into(),
            "add".into(),
            hive_key.into(),
            "/v".into(),
            value_name.into(),
            "/t".into(),
            value_type.into(),
            "/d".into(),
            value_data.into(),
            "/f".into(),
        ])?;
        Ok(())
    }

    fn reg_delete_value(hive_key: &str, value_name: &str) -> Result<(), String> {
        if reg_query(hive_key, value_name).is_none() {
            return Ok(());
        }
        run_argv(&[
            "reg.exe".into(),
            "delete".into(),
            hive_key.into(),
            "/v".into(),
            value_name.into(),
            "/f".into(),
        ])?;
        Ok(())
    }

    fn firewall_rule_exists(rule_name: &str) -> bool {
        run_hidden_command(
            "netsh.exe",
            &[
                "advfirewall".into(),
                "firewall".into(),
                "show".into(),
                "rule".into(),
                format!("name={rule_name}"),
            ],
        )
        .is_ok()
    }

    fn rule_name_of(delete_argv: &[String]) -> Option<String> {
        delete_argv
            .iter()
            .find_map(|a| a.strip_prefix("name=").map(|s| s.to_string()))
    }

    pub fn delete_firewall_rules(plan: &CocCocLockPlan) -> Result<usize, String> {
        let mut deleted = 0usize;
        let mut errors = Vec::new();
        for argv in &plan.firewall_delete_commands {
            let Some(name) = rule_name_of(argv) else {
                continue;
            };
            if !firewall_rule_exists(&name) {
                continue;
            }
            match run_argv(argv) {
                Ok(_) => deleted += 1,
                Err(e) => errors.push(e),
            }
        }
        if errors.is_empty() {
            Ok(deleted)
        } else {
            Err(errors.join("; "))
        }
    }

    fn remove_policy_if_qlpm_value(pol: &RegistryPolicyEntry) -> Result<bool, String> {
        let Some((ty, data)) = reg_query(&pol.hive_key, &pol.value_name) else {
            return Ok(false);
        };
        let data_matches = if pol.value_type == "REG_DWORD" {
            let current =
                u32::from_str_radix(data.trim().trim_start_matches("0x"), 16).unwrap_or(u32::MAX);
            let ours = pol.value_data.parse::<u32>().unwrap_or(u32::MAX - 1);
            ty == pol.value_type && current == ours
        } else {
            ty == pol.value_type && data == pol.value_data
        };
        if data_matches {
            reg_delete_value(&pol.hive_key, &pol.value_name)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn restore_registry(plan: &CocCocLockPlan) -> Result<String, String> {
        let backup_path = policy_backup_path();
        let mut errors = Vec::new();
        if backup_path.is_file() {
            let raw = std::fs::read_to_string(&backup_path).map_err(|e| {
                format!(
                    "Không đọc được file sao lưu policy '{}': {e}",
                    backup_path.display()
                )
            })?;
            let entries = parse_registry_backup(&raw)?;
            for entry in entries.iter().filter(|e| {
                is_valid_browser_backup_entry(
                    &e.hive_key,
                    &e.value_name,
                    e.value_type.as_deref(),
                    e.value_data.as_deref(),
                )
            }) {
                let res = match (&entry.value_type, &entry.value_data) {
                    (Some(ty), Some(data)) => reg_add(&entry.hive_key, &entry.value_name, ty, data),
                    _ => reg_delete_value(&entry.hive_key, &entry.value_name),
                };
                if let Err(e) = res {
                    errors.push(e);
                }
            }
            // A Cốc Cốc-only backup can be narrower than a later Internet
            // plan (or vice versa after an interrupted transition). Restore
            // backed-up values exactly, then remove only QLPM's exact values
            // for plan policies the backup does not cover.
            let mut removed_uncovered = 0usize;
            for pol in &plan.registry_policies {
                let covered = entries.iter().any(|entry| {
                    entry.hive_key == pol.hive_key && entry.value_name == pol.value_name
                });
                if !covered {
                    match remove_policy_if_qlpm_value(pol) {
                        Ok(true) => removed_uncovered += 1,
                        Ok(false) => {}
                        Err(e) => errors.push(e),
                    }
                }
            }
            if errors.is_empty() {
                let _ = std::fs::remove_file(&backup_path);
                return Ok(format!(
                    "đã khôi phục {} giá trị policy từ bản sao lưu và gỡ {removed_uncovered} giá trị QLPM không có trong bản sao lưu",
                    entries.len()
                ));
            }
            return Err(errors.join("; "));
        }

        let mut removed = 0usize;
        for pol in &plan.registry_policies {
            match remove_policy_if_qlpm_value(pol) {
                Ok(true) => removed += 1,
                Ok(false) => {}
                Err(e) => errors.push(e),
            }
        }
        if errors.is_empty() {
            Ok(format!(
                "không có file sao lưu; đã gỡ {removed} giá trị policy đúng của QLPM (giữ nguyên policy sẵn có khác)"
            ))
        } else {
            Err(errors.join("; "))
        }
    }

    pub fn apply(plan: &CocCocLockPlan) -> Result<String, String> {
        // Rules do nothing when Windows Firewall is off (common on
        // ghosted classroom PCs): fail loudly instead of fake success.
        if let Ok(out) = run_hidden_command(
            "netsh.exe",
            &[
                "advfirewall".into(),
                "show".into(),
                "allprofiles".into(),
                "state".into(),
            ],
        ) {
            let upper = out.to_uppercase();
            if upper.contains("OFF") && !upper.contains("ON") {
                return Err(
                    "Tường lửa Windows đang TẮT trên máy học sinh nên khóa Internet không có tác dụng. Hãy bật Windows Firewall (cả 3 profile) rồi khóa lại."
                        .to_string(),
                );
            }
        }
        let backup_path = policy_backup_path();
        // Merge, never blindly reuse, an existing backup: upgrading from
        // Cốc Cốc-only to Internet must add Chrome/Edge originals before
        // overwriting them, while preserving the older Cốc Cốc originals
        // already in the file. A corrupt backup aborts before any change.
        let mut entries = if backup_path.is_file() {
            let raw = std::fs::read_to_string(&backup_path).map_err(|e| {
                format!(
                    "Không đọc được file sao lưu policy '{}': {e} — hủy áp dụng khóa.",
                    backup_path.display()
                )
            })?;
            parse_registry_backup(&raw).map_err(|e| {
                format!(
                    "File sao lưu policy '{}' không hợp lệ ({e}) — hủy áp dụng khóa để tránh ghi policy không khôi phục được.",
                    backup_path.display()
                )
            })?
        } else {
            Vec::new()
        };
        let mut backup_changed = !backup_path.is_file();
        for pol in &plan.registry_policies {
            let covered = entries
                .iter()
                .any(|entry| entry.hive_key == pol.hive_key && entry.value_name == pol.value_name);
            if !covered {
                let current = reg_query(&pol.hive_key, &pol.value_name);
                // Giá trị gốc sai kiểu/dữ liệu theo policy (trường tự
                // đặt lạ) không ghi vào sao lưu được vì parse sẽ từ
                // chối: ghi nhận như chưa có giá trị để mở khóa gỡ
                // giá trị QLPM, thay vì kẹt khóa không khôi phục được.
                let (value_type, value_data) = match current {
                    Some((ty, data))
                        if is_valid_browser_backup_entry(
                            &pol.hive_key,
                            &pol.value_name,
                            Some(&ty),
                            Some(&data),
                        ) =>
                    {
                        (Some(ty), Some(data))
                    }
                    _ => (None, None),
                };
                entries.push(RegistryBackupEntry {
                    hive_key: pol.hive_key.clone(),
                    value_name: pol.value_name.clone(),
                    value_type,
                    value_data,
                });
                backup_changed = true;
            }
        }
        if backup_changed {
            write_file_atomic(&backup_path, &serialize_registry_backup(&entries)).map_err(|e| {
                format!(
                    "Không ghi được file sao lưu policy '{}': {e} — hủy áp dụng khóa để tránh ghi policy không khôi phục được.",
                    backup_path.display()
                )
            })?;
        }

        for pol in &plan.registry_policies {
            if let Err(e) = reg_add(
                &pol.hive_key,
                &pol.value_name,
                pol.value_type,
                &pol.value_data,
            ) {
                let rb =
                    restore_registry(plan).unwrap_or_else(|re| format!("rollback cũng lỗi: {re}"));
                return Err(format!("Áp dụng policy thất bại ({e}); đã rollback: {rb}"));
            }
        }

        if let Err(e) = delete_firewall_rules(plan) {
            let rb = restore_registry(plan)
                .unwrap_or_else(|re| format!("rollback policy cũng lỗi: {re}"));
            return Err(format!(
                "Xóa rule firewall cũ thất bại ({e}); đã rollback policy: {rb}"
            ));
        }
        for argv in &plan.firewall_add_commands {
            if let Err(e) = run_argv(argv) {
                let fw_rb = delete_firewall_rules(plan)
                    .map(|n| format!("đã gỡ {n} rule"))
                    .unwrap_or_else(|re| format!("gỡ rule cũng lỗi: {re}"));
                let reg_rb = restore_registry(plan)
                    .unwrap_or_else(|re| format!("rollback policy cũng lỗi: {re}"));
                return Err(format!(
                    "Thêm rule firewall thất bại ({e}); đã rollback: {fw_rb}; {reg_rb}"
                ));
            }
        }

        // Verify every rule we just added really exists; netsh can
        // report success for a rule that does not apply (profile/path),
        // and the teacher must never see a fake locked state.
        for argv in &plan.firewall_add_commands {
            if let Some(name) = rule_name_of(argv) {
                if !firewall_rule_exists(&name) {
                    let fw_rb = delete_firewall_rules(plan)
                        .map(|n| format!("đã gỡ {n} rule"))
                        .unwrap_or_else(|re| format!("gỡ rule cũng lỗi: {re}"));
                    let reg_rb = restore_registry(plan)
                        .unwrap_or_else(|re| format!("rollback policy cũng lỗi: {re}"));
                    return Err(format!(
                        "Rule firewall '{name}' không tồn tại sau khi thêm (thiếu quyền quản trị?); đã rollback: {fw_rb}; {reg_rb}"
                    ));
                }
            }
        }
        if plan.scope == BrowserLockScope::Internet
            && !plan
                .firewall_add_commands
                .iter()
                .any(|a| a.iter().any(|x| x.contains(INTERNET_FIREWALL_RULE_PREFIX)))
        {
            let reg_rb = restore_registry(plan)
                .unwrap_or_else(|re| format!("rollback policy cũng lỗi: {re}"));
            return Err(format!(
                "Khóa Internet không có rule chặn toàn bộ ngoài LAN; đã rollback policy: {reg_rb}"
            ));
        }

        let mut warnings = Vec::new();
        for image in &plan.kill_image_names {
            if let Err(e) = crate::win_os::kill_image(image) {
                if !e.contains("128") {
                    warnings.push(format!("{image}: {e}"));
                }
            }
        }

        let mut msg = format!(
            "Đã áp dụng {}: {} policy registry (đã sao lưu giá trị cũ), {} rule firewall chặn ngoài subnet {}.",
            plan.scope.label(),
            plan.registry_policies.len(),
            plan.firewall_add_commands.len(),
            plan.teacher_lan_subnet
        );
        if !warnings.is_empty() {
            msg.push_str(&format!(
                " Cảnh báo đóng trình duyệt: {}",
                warnings.join("; ")
            ));
        }
        Ok(msg)
    }

    pub fn rollback(plan: &CocCocLockPlan) -> Result<String, String> {
        let effective;
        let plan = if plan.registry_policies.is_empty() {
            effective = CocCocLockPlan {
                registry_policies: registry_policies_for(&[]),
                ..plan.clone()
            };
            &effective
        } else {
            plan
        };
        let deleted = delete_firewall_rules(plan)?;
        let restored = restore_registry(plan)?;
        Ok(format!(
            "Đã gỡ khóa trình duyệt (Internet/Cốc Cốc): xóa {deleted} rule firewall; {restored}."
        ))
    }
}

/// Apply the lock plan (Windows). A plan with the lock disabled is a
/// no-op: policy is only written for an enabled scope (the default
/// Cốc Cốc scope, Internet scope, or a teacher-enabled transition).
pub fn apply_lock_plan(plan: &CocCocLockPlan) -> Result<String, String> {
    if !plan.hard_lock {
        return Ok("Khóa trình duyệt đang tắt: không ghi policy/firewall nào.".to_string());
    }
    #[cfg(windows)]
    {
        exec::apply(plan)
    }
    #[cfg(not(windows))]
    {
        Ok(format!(
            "[Dry-run non-Windows] Sẵn sàng áp dụng {}: {} policy (kèm sao lưu), {} rule firewall chặn ngoài subnet {}.",
            plan.scope.label(),
            plan.registry_policies.len(),
            plan.firewall_add_commands.len(),
            plan.teacher_lan_subnet
        ))
    }
}

/// Full rollback when hard lock is disabled: delete QLPM firewall rules and
/// restore registry policies from backup (C9). Name kept for caller compat.
pub fn rollback_firewall_lock(plan: &CocCocLockPlan) -> Result<String, String> {
    #[cfg(windows)]
    {
        exec::rollback(plan)
    }
    #[cfg(not(windows))]
    {
        let _ = plan;
        Ok(
            "[Dry-run non-Windows] Sẵn sàng gỡ rule firewall và khôi phục policy registry từ bản sao lưu."
                .to_string(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cidr_parse_is_strict() {
        assert_eq!(parse_ipv4_cidr("192.168.1.0/24").unwrap(), (0xC0A80100, 24));
        assert_eq!(
            parse_ipv4_cidr("192.168.1.55/24").unwrap(),
            (0xC0A80100, 24)
        );
        assert_eq!(parse_ipv4_cidr("0.0.0.0/0").unwrap(), (0, 0));
        assert_eq!(parse_ipv4_cidr("10.0.0.1/32").unwrap(), (0x0A000001, 32));
        for bad in [
            "192.168.1.0/33",
            "192.168.1.0/-1",
            "192.168.1.0",
            "192.168.1.256/24",
            "192.168.01.0/24",
            "192.168.1.0/24 & calc.exe",
            "192.168.1.0/24|calc",
            "abc/24",
            "192.168.1/24",
            "192.168.1.0/024",
            "",
            "/24",
            "192.168.1.0/",
        ] {
            assert!(parse_ipv4_cidr(bad).is_err(), "must reject subnet: {bad}");
        }
    }

    #[test]
    fn cidr_complement_covers_exactly_outside_lan() {
        assert!(cidr_complement(0, 0).is_empty());

        for (subnet, prefix) in [
            ("192.168.1.0/24", 24u8),
            ("10.0.0.0/8", 8),
            ("172.16.5.128/25", 25),
            ("192.168.1.10/32", 32),
            ("128.0.0.0/1", 1),
        ] {
            let (network, pfx) = parse_ipv4_cidr(subnet).unwrap();
            assert_eq!(pfx, prefix);
            let complement = cidr_complement(network, pfx);
            let lan_size: u64 = 1u64 << (32 - pfx);
            let covered: u64 = complement.iter().map(|(_, p)| 1u64 << (32 - p)).sum();
            assert_eq!(
                covered,
                (1u64 << 32) - lan_size,
                "complement size for {subnet}"
            );
            for (net, p) in &complement {
                let block_end = *net as u64 + (1u64 << (32 - p));
                let lan_end = network as u64 + lan_size;
                assert!(
                    block_end <= network as u64 || *net as u64 >= lan_end,
                    "complement block {}/{} overlaps LAN {subnet}",
                    format_ipv4(*net),
                    p
                );
            }
        }

        let (network, pfx) = parse_ipv4_cidr("192.168.1.0/24").unwrap();
        let complement = cidr_complement(network, pfx);
        assert_eq!(complement.first().copied(), Some((0, 1)));
        assert!(complement.contains(&(0xC0A80000, 24)));
        assert!(complement.contains(&(0xC0A80200, 23)));
    }

    #[test]
    fn hard_lock_plan_blocks_outside_lan_only_and_unlock_plan_is_empty() {
        let domains = vec!["tiktok.com".to_string(), "*.tiktokcdn.com".to_string()];
        // Inject "every browser installed": on a Windows machine/CI runner
        // without some browsers the production builder legitimately emits
        // fewer (or, for CocCoc-only, zero) firewall rules.
        let plan = build_browser_lock_plan_with_existence(
            &domains,
            "192.168.1.0/24",
            BrowserLockScope::Internet,
            &|_| true,
        )
        .unwrap();
        assert!(plan.hard_lock);
        assert_eq!(plan.scope, BrowserLockScope::Internet);

        assert!(plan.registry_policies.iter().any(|p| {
            p.hive_key.contains("CocCoc")
                && p.value_name == "BackgroundModeEnabled"
                && p.value_data == "0"
        }));
        assert!(!plan.firewall_add_commands.is_empty());
        for argv in &plan.firewall_add_commands {
            assert_eq!(argv[0], "netsh.exe");
            assert!(argv.iter().any(|a| a == "action=block"));
            let remote = argv.iter().find(|a| a.starts_with("remoteip=")).unwrap();
            assert!(
                !remote.contains("192.168.1.0/24"),
                "LAN itself must not be blocked: {remote}"
            );
            assert!(
                remote.contains("0.0.0.0/1") || remote.contains("2000::/3"),
                "{remote}"
            );
            assert!(argv.iter().any(|a| a == "profile=any"));
            assert!(!argv.iter().any(|a| a.contains(LEGACY_ALLOW_RULE)));
        }
        assert!(plan
            .firewall_delete_commands
            .iter()
            .any(|argv| argv.iter().any(|a| a.contains(LEGACY_ALLOW_RULE))));

        let unlock = build_coccoc_lock_plan(&domains, "10.0.5.0/24", false).unwrap();
        assert!(unlock.registry_policies.is_empty());
        assert!(unlock.firewall_add_commands.is_empty());
        assert!(!unlock.firewall_delete_commands.is_empty());
        assert!(apply_lock_plan(&unlock)
            .unwrap()
            .contains("không ghi policy"));

        assert!(build_coccoc_lock_plan(&domains, "192.168.1.0/24 & calc", true).is_err());
    }

    #[test]
    fn coccoc_scope_is_distinct_from_internet_scope_and_rollback_covers_both() {
        let domains = vec!["tiktok.com".to_string(), "roblox.com".to_string()];
        let coccoc = build_browser_lock_plan_with_existence(
            &domains,
            "192.168.1.0/24",
            BrowserLockScope::CocCoc,
            &|_| true,
        )
        .unwrap();
        assert_eq!(coccoc.scope, BrowserLockScope::CocCoc);
        assert_eq!(coccoc.kill_image_names, vec!["browser.exe"]);
        assert!(!coccoc.registry_policies.is_empty());
        assert!(coccoc
            .registry_policies
            .iter()
            .all(|p| p.hive_key.contains(r"Policies\CocCoc\")));
        assert!(coccoc
            .registry_policies
            .iter()
            .any(|p| { p.value_name == "BackgroundModeEnabled" && p.value_data == "0" }));
        assert!(!coccoc.firewall_add_commands.is_empty());
        for argv in &coccoc.firewall_add_commands {
            let joined = argv.join(" ");
            assert!(joined.contains(COCCOC_FIREWALL_RULE_PREFIX), "{joined}");
            assert!(
                joined.to_ascii_lowercase().contains("browser.exe"),
                "{joined}"
            );
            for untouched in [
                "chrome.exe",
                "msedge.exe",
                "firefox.exe",
                "winword.exe",
                "scratch",
            ] {
                assert!(
                    !joined.to_ascii_lowercase().contains(untouched),
                    "CocCoc-only plan must not touch {untouched}: {joined}"
                );
            }
        }

        let internet = build_browser_lock_plan_with_existence(
            &domains,
            "192.168.1.0/24",
            BrowserLockScope::Internet,
            &|_| true,
        )
        .unwrap();
        assert_eq!(internet.scope, BrowserLockScope::Internet);
        assert!(internet.kill_image_names.iter().any(|n| n == "chrome.exe"));
        assert!(internet
            .registry_policies
            .iter()
            .any(|p| p.hive_key.contains(r"Policies\Google\Chrome")));
        assert!(internet
            .registry_policies
            .iter()
            .any(|p| p.hive_key.contains(r"Policies\Microsoft\Edge")));
        assert!(internet.firewall_add_commands.iter().all(|argv| {
            (argv.join(" ").contains(FIREWALL_RULE_PREFIX)
                || argv.join(" ").contains(INTERNET_FIREWALL_RULE_PREFIX))
                && !argv.join(" ").contains(COCCOC_FIREWALL_RULE_PREFIX)
        }));
        // Program-independent Internet rules: 4 All_* incl IPv6 global.
        for suffix in ["All_TCP", "All_UDP", "All_TCP6", "All_UDP6"] {
            assert!(
                internet.firewall_add_commands.iter().any(|argv| {
                    argv.join(" ")
                        .contains(&format!("{INTERNET_FIREWALL_RULE_PREFIX}{suffix}"))
                        && !argv.iter().any(|a| a.starts_with("program="))
                }),
                "missing {suffix}"
            );
        }
        assert!(internet.registry_policies.len() > coccoc.registry_policies.len());
        assert!(internet.firewall_add_commands.len() > coccoc.firewall_add_commands.len());

        let rollback = build_browser_lock_rollback_plan(&domains, "192.168.1.0/24").unwrap();
        assert!(!rollback.hard_lock);
        assert!(rollback.firewall_add_commands.is_empty());
        assert!(rollback.kill_image_names.is_empty());
        // Rollback fallback must know URLBlocklist values for every root.
        for root in CHROMIUM_POLICY_ROOTS {
            assert!(rollback.registry_policies.iter().any(|p| {
                p.hive_key == format!(r"{root}\URLBlocklist") && p.value_data == "tiktok.com"
            }));
        }
        for prefix in [FIREWALL_RULE_PREFIX, COCCOC_FIREWALL_RULE_PREFIX] {
            assert!(rollback
                .firewall_delete_commands
                .iter()
                .any(|argv| argv.join(" ").contains(prefix)));
        }
    }

    #[test]
    fn browser_lock_plan_only_rules_installed_browsers() {
        // A Windows PC/CI runner without Cốc Cốc (only Edge installed):
        // the CocCoc scope must still produce its registry policies and
        // kill list, with zero firewall rules instead of an error, and the
        // Internet scope must rule only the installed browser.
        let domains = vec!["tiktok.com".to_string()];
        let only_edge = |path: &Path| {
            path.to_string_lossy()
                .to_ascii_lowercase()
                .ends_with("msedge.exe")
        };
        let coccoc = build_browser_lock_plan_with_existence(
            &domains,
            "192.168.1.0/24",
            BrowserLockScope::CocCoc,
            &only_edge,
        )
        .unwrap();
        assert!(coccoc.firewall_add_commands.is_empty());
        assert!(!coccoc.registry_policies.is_empty());
        assert_eq!(coccoc.kill_image_names, vec!["browser.exe"]);

        let internet = build_browser_lock_plan_with_existence(
            &domains,
            "192.168.1.0/24",
            BrowserLockScope::Internet,
            &only_edge,
        )
        .unwrap();
        assert!(!internet.firewall_add_commands.is_empty());
        for argv in &internet.firewall_add_commands {
            let joined = argv.join(" ").to_ascii_lowercase();
            if joined.contains("qlpm_block_internet_") {
                assert!(!joined.contains("program="), "{joined}");
                continue;
            }
            assert!(joined.contains("msedge.exe"), "{joined}");
            assert!(!joined.contains("browser.exe"), "{joined}");
            assert!(!joined.contains("chrome.exe"), "{joined}");
        }
    }

    #[test]
    fn registry_backup_roundtrip_and_reg_query_parse() {
        let entries = vec![
            RegistryBackupEntry {
                hive_key: r"HKLM\SOFTWARE\Policies\Google\Chrome".into(),
                value_name: "DnsOverHttpsMode".into(),
                value_type: Some("REG_SZ".into()),
                value_data: Some("automatic".into()),
            },
            RegistryBackupEntry {
                hive_key: r"HKLM\SOFTWARE\Policies\CocCoc\Browser\URLBlocklist".into(),
                value_name: "1".into(),
                value_type: None,
                value_data: None,
            },
            RegistryBackupEntry {
                hive_key: r"HKLM\SOFTWARE\Policies\Microsoft\Edge".into(),
                value_name: "NewTabPageLocation".into(),
                value_type: Some("REG_SZ".into()),
                value_data: Some("https://school.example/a%09b".into()),
            },
        ];
        let raw = serialize_registry_backup(&entries);
        assert_eq!(parse_registry_backup(&raw).unwrap(), entries);

        let out = "\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\Policies\\Google\\Chrome\r\n    DnsOverHttpsMode    REG_SZ    off\r\n    QuicAllowed    REG_DWORD    0x0\r\n";
        assert_eq!(
            parse_reg_query_value(out, "DnsOverHttpsMode"),
            Some(("REG_SZ".to_string(), "off".to_string()))
        );
        assert_eq!(
            parse_reg_query_value(out, "QuicAllowed"),
            Some(("REG_DWORD".to_string(), "0x0".to_string()))
        );
        assert_eq!(parse_reg_query_value(out, "KhongCo"), None);
    }

    #[test]
    fn registry_backup_parse_rejects_keys_outside_allowlist() {
        // Khóa Run (tự khởi động) bị chèn vào tệp sao lưu: từ chối toàn bộ.
        let evil = "# QLPM-AI registry policy backup v1\nHKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Run\tEvil\tREG_SZ\tC:\\evil.exe\n";
        assert!(parse_registry_backup(evil).is_err());
        // Khóa USB không thuộc allowlist trình duyệt.
        let usb = "HKCU\\Software\\Policies\\Microsoft\\Windows\\RemovableStorageDevices\\{53f5630d-b6bf-11d0-94f2-00a0c91efb8b}\tDeny_Read\tREG_DWORD\t0x0\n";
        assert!(parse_registry_backup(usb).is_err());
        // Tên giá trị lạ dưới đúng root policy cũng bị từ chối.
        let strange = "HKLM\\SOFTWARE\\Policies\\Google\\Chrome\tHomepageLocation\tREG_SZ\thttps://evil.example\n";
        assert!(parse_registry_backup(strange).is_err());
        // URLBlocklist chỉ nhận tên số.
        let bad_blocklist =
            "HKLM\\SOFTWARE\\Policies\\Google\\Chrome\\URLBlocklist\tEvil\tREG_SZ\tx\n";
        assert!(parse_registry_backup(bad_blocklist).is_err());
        let ok_blocklist =
            "HKLM\\SOFTWARE\\Policies\\Google\\Chrome\\URLBlocklist\t12\tREG_SZ\ttiktok.com\n";
        assert_eq!(parse_registry_backup(ok_blocklist).unwrap().len(), 1);
        // Trùng mục và kiểu giá trị lạ bị từ chối.
        let dup = format!("{ok_blocklist}{ok_blocklist}");
        assert!(parse_registry_backup(&dup).is_err());
        let bad_type = "HKLM\\SOFTWARE\\Policies\\Google\\Chrome\tQuicAllowed\tREG_NONE\t0\n";
        assert!(parse_registry_backup(bad_type).is_err());
    }

    #[test]
    fn derives_lan_subnet_from_teacher_ip() {
        assert_eq!(
            derive_lan_subnet_from_ip("10.20.30.4:45450"),
            "10.20.30.0/24"
        );
        assert_eq!(derive_lan_subnet_from_ip("172.16.8.100"), "172.16.8.0/24");
        assert_eq!(
            derive_lan_subnet_from_ip("127.0.0.1:45450"),
            "192.168.1.0/24"
        );
        assert_eq!(derive_lan_subnet_from_ip("invalid"), "192.168.1.0/24");
        assert_eq!(derive_lan_subnet_from_ip("999.1.1.1"), "192.168.1.0/24");
    }

    #[test]
    fn registry_backup_binds_type_and_data_per_key() {
        // Sai kiểu theo khóa.
        let wrong_type = "HKLM\\SOFTWARE\\Policies\\Google\\Chrome\tQuicAllowed\tREG_SZ\t0\n";
        assert!(parse_registry_backup(wrong_type).is_err());
        let expand =
            "HKLM\\SOFTWARE\\Policies\\Google\\Chrome\tQuicAllowed\tREG_EXPAND_SZ\t%PATH%\n";
        assert!(parse_registry_backup(expand).is_err());
        // Dữ liệu ngoài khoảng policy.
        let out_of_range =
            "HKLM\\SOFTWARE\\Policies\\Google\\Chrome\tQuicAllowed\tREG_DWORD\t0x9\n";
        assert!(parse_registry_backup(out_of_range).is_err());
        // NewTabPageLocation chỉ http/https/about.
        let bad_tab = "HKLM\\SOFTWARE\\Policies\\Google\\Chrome\tNewTabPageLocation\tREG_SZ\tjavascript:alert(1)\n";
        assert!(parse_registry_backup(bad_tab).is_err());
        // DnsOverHttpsMode chỉ off/automatic/secure.
        let bad_doh = "HKLM\\SOFTWARE\\Policies\\Google\\Chrome\tDnsOverHttpsMode\tREG_SZ\thttps://evil.example\n";
        assert!(parse_registry_backup(bad_doh).is_err());
        // Cặp kiểu/dữ liệu lệch.
        let mismatched = "HKLM\\SOFTWARE\\Policies\\Google\\Chrome\tQuicAllowed\tREG_DWORD\t-\n";
        assert!(parse_registry_backup(mismatched).is_err());
        // URLBlocklist: tên vượt giới hạn dòng và dữ liệu có khoảng trắng.
        let too_many = format!(
            "HKLM\\SOFTWARE\\Policies\\Google\\Chrome\\URLBlocklist\t{}\tREG_SZ\ttiktok.com\n",
            MAX_URLBLOCKLIST_ENTRIES + 1
        );
        assert!(parse_registry_backup(&too_many).is_err());
        let spaced =
            "HKLM\\SOFTWARE\\Policies\\Google\\Chrome\\URLBlocklist\t1\tREG_SZ\ttik tok.com\n";
        assert!(parse_registry_backup(spaced).is_err());
    }

    #[test]
    fn urlblocklist_plan_caps_dedupes_and_renumbers() {
        let mut domains: Vec<String> = (0..MAX_URLBLOCKLIST_ENTRIES + 50)
            .map(|i| format!("site{i}.example"))
            .collect();
        domains.push("SITE0.example".to_string());
        domains.push("bad domain".to_string());
        let policies = registry_policies_for_scope(&domains, BrowserLockScope::CocCoc);
        let blocklist: Vec<&RegistryPolicyEntry> = policies
            .iter()
            .filter(|p| p.hive_key.ends_with(r"\URLBlocklist"))
            .collect();
        assert_eq!(blocklist.len(), MAX_URLBLOCKLIST_ENTRIES);
        assert_eq!(blocklist.first().unwrap().value_name, "1");
        assert_eq!(
            blocklist.last().unwrap().value_name,
            MAX_URLBLOCKLIST_ENTRIES.to_string()
        );
    }
}
