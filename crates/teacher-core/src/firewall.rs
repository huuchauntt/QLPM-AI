//! Teacher firewall rules + repair.
//!
//! Root causes from real tests 26/12/2026: (1) no inbound rule at all on a
//! Public-profile home Wi-Fi; (2) a same-named allow rule left pointing at
//! an older extracted folder; (3) Windows creates *block* rules for the
//! program when the Defender Firewall prompt is dismissed, and block rules
//! win over allow rules, so the allow rule can look perfect while TCP
//! 45450 still times out and no UAC prompt ever appears. Status therefore
//! checks the allow rules against the running exe AND scans for conflicting
//! enabled inbound block rules; anything uncertain is treated as not OK so
//! repair runs instead of silently trusting the check.

// ---------------------------------------------------------------------------
// Teacher firewall: without inbound rules for TCP 45450 / UDP 45451 the
// student agent can hear the beacon yet never connect, especially on a
// Public-profile home Wi-Fi (root cause of the 26/12/2026 real test: the
// installer only created a student-side UDP rule, private/domain only).
// On first serve the server checks for its rules and, if missing, asks
// once through UAC (click-only) to create program-scoped rules limited to
// the local subnet on any profile.
//
// The rules stay program-scoped (least privilege: only this exe, only from
// LocalSubnet, only the two QLPM ports) instead of port-scoped rules that
// any process binding 45450/45451 could inherit. The price of program
// scope is that the rule names a concrete exe path: extracting a new build
// into a new folder leaves the old rule pointing at the old folder, where
// it no longer applies to the running exe (evening of 26/12/2026: room
// PHONG1 Live, student scan saw the room announcement, install reported
// success, grid stayed Online 0/0 — outbound UDP announcement reached the
// student while inbound TCP 45450 was silently blocked). Checking only
// that a rule with the right *name* exists therefore reports "firewall
// OK" forever. The check below parses `netsh ... show rule ... verbose`
// and requires the rule to match the *current* exe path, protocol, local
// port, inbound/allow/enabled, any-profile (incl. Public) and
// LocalSubnet; any mismatch re-creates the rules through one UAC prompt.
// ---------------------------------------------------------------------------

/// Normalize a Windows path for comparison: strip quotes and the `\\?\`
/// verbatim prefix, unify separators, collapse repeats (keeping a UNC
/// leading `\\`), drop a trailing separator and lowercase.
pub(crate) fn normalize_windows_path(raw: &str) -> String {
    let mut s = raw.trim().trim_matches('"').trim().replace('/', "\\");
    if let Some(rest) = s.strip_prefix("\\\\?\\UNC\\") {
        s = format!("\\\\{rest}");
    } else if let Some(rest) = s.strip_prefix("\\\\?\\") {
        s = rest.to_string();
    }
    let unc = s.starts_with("\\\\");
    let mut out = String::with_capacity(s.len());
    let mut prev_sep = false;
    for ch in s.chars() {
        if ch == '\\' {
            if prev_sep {
                continue;
            }
            prev_sep = true;
        } else {
            prev_sep = false;
        }
        out.push(ch);
    }
    if unc {
        out = format!("\\{out}");
    }
    while out.len() > 3 && out.ends_with('\\') {
        out.pop();
    }
    out.to_lowercase()
}

/// ASCII skeleton of a normalized path: every run of non-ASCII characters
/// collapses to one `#`. netsh output captured through a legacy console
/// code page can mangle a Vietnamese user-folder name; the skeleton lets
/// the path still match when every ASCII character (drive, folders, exe
/// name) is identical, while a genuinely different folder still differs.
pub(crate) fn path_ascii_skeleton(normalized: &str) -> String {
    let mut out = String::with_capacity(normalized.len());
    let mut prev_hash = false;
    for ch in normalized.chars() {
        if ch.is_ascii() {
            out.push(ch);
            prev_hash = false;
        } else if !prev_hash {
            out.push('#');
            prev_hash = true;
        }
    }
    out
}

pub(crate) fn windows_paths_match(a: &str, b: &str) -> bool {
    let (na, nb) = (normalize_windows_path(a), normalize_windows_path(b));
    na == nb || path_ascii_skeleton(&na) == path_ascii_skeleton(&nb)
}

/// Extract a Windows path (`C:\...` or `\\server\...`) from a netsh field
/// value, if one is present. Port-scoped rules report `Program: Any`,
/// which yields `None` and therefore never matches the current exe.
#[cfg(any(windows, test))]
pub(crate) fn extract_windows_path(value: &str) -> Option<String> {
    let value = value.trim().trim_matches('"').trim();
    if let Some(idx) = value.find("\\\\") {
        return Some(value[idx..].trim().trim_matches('"').to_string());
    }
    let bytes = value.as_bytes();
    for i in 0..bytes.len().saturating_sub(2) {
        if bytes[i].is_ascii_alphabetic() && bytes[i + 1] == b':' && bytes[i + 2] == b'\\' {
            return Some(value[i..].trim().trim_matches('"').to_string());
        }
    }
    None
}

/// Split `netsh advfirewall firewall show rule name=X verbose` output into
/// one list of field values per rule block (duplicate names print several
/// blocks). Labels are localized on Vietnamese Windows and may arrive
/// mojibake through the console code page, so matching below is done on
/// *values* (paths, ports, protocol names, Yes/In/Allow and their
/// Vietnamese equivalents), never on label text alone.
#[cfg(any(windows, test))]
pub(crate) fn netsh_rule_value_blocks(output: &str, rule_name: &str) -> Vec<Vec<String>> {
    let mut blocks: Vec<Vec<String>> = Vec::new();
    let mut current: Vec<String> = Vec::new();
    for line in output.lines() {
        let Some((label, value)) = line.split_once(':') else {
            continue; // separator dashes, blank lines, trailing "Ok."
        };
        let label = label.trim().to_lowercase();
        let value = value.trim().to_string();
        let starts_block = value == rule_name
            && (label == "rule name" || label == "tên quy tắc" || !current.is_empty());
        if starts_block && !current.is_empty() {
            blocks.push(std::mem::take(&mut current));
        }
        current.push(value);
    }
    if !current.is_empty() {
        blocks.push(current);
    }
    blocks
}

/// True only when some rule block in the netsh output is exactly the rule
/// this exe needs: same name, enabled, inbound, allow, right protocol and
/// local port, applies on the Public profile too (`profile=any`), remote
/// addresses limited to LocalSubnet, and program path equal to the
/// currently running exe. A stale rule left by an older extracted copy
/// (same name, old folder) returns false so it gets re-created via UAC.
#[cfg(any(windows, test))]
pub(crate) fn firewall_rule_matches(
    output: &str,
    rule_name: &str,
    protocol: &str,
    port: u16,
    exe_path: &str,
) -> bool {
    let port = port.to_string();
    netsh_rule_value_blocks(output, rule_name)
        .iter()
        .any(|values| {
            let lower: Vec<String> = values.iter().map(|v| v.to_lowercase()).collect();
            let has = |wanted: &[&str]| lower.iter().any(|v| wanted.contains(&v.as_str()));
            values.iter().any(|v| v == rule_name)
            && has(&["yes", "có", "true"]) // Enabled
            && has(&["in", "vào"]) // Direction
            && has(&["allow", "cho phép"]) // Action
            && lower.iter().any(|v| v.eq_ignore_ascii_case(protocol))
            && values.iter().any(|v| v == &port) // LocalPort
            && lower
                .iter()
                .any(|v| v.contains("public") || v.contains("công khai")) // Profiles
            && lower.iter().any(|v| {
                v == "localsubnet" || v == "local subnet" || v.contains("mạng con cục bộ")
            }) // RemoteIP
            && values
                .iter()
                .filter_map(|v| extract_windows_path(v))
                .any(|p| windows_paths_match(&p, exe_path)) // Program
        })
}

#[cfg(windows)]
pub(crate) fn is_elevated() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut core::ffi::c_void;
        fn CloseHandle(h: *mut core::ffi::c_void) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(
            p: *mut core::ffi::c_void,
            access: u32,
            token: *mut *mut core::ffi::c_void,
        ) -> i32;
        fn GetTokenInformation(
            t: *mut core::ffi::c_void,
            class: u32,
            info: *mut core::ffi::c_void,
            len: u32,
            ret: *mut u32,
        ) -> i32;
    }
    unsafe {
        let mut token: *mut core::ffi::c_void = core::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), 0x0008, &mut token) == 0 {
            return false;
        }
        let mut elevation: u32 = 0;
        let mut returned: u32 = 0;
        let ok = GetTokenInformation(
            token,
            20,
            &mut elevation as *mut u32 as *mut core::ffi::c_void,
            4,
            &mut returned,
        ) != 0;
        CloseHandle(token);
        ok && elevation != 0
    }
}

#[cfg(windows)]
pub(crate) fn netsh(args: &[&str]) -> bool {
    let Ok(mut command) = qlpm_common::system_tools::system_tool_command("netsh.exe") else {
        return false;
    };
    command
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|st| st.success())
        .unwrap_or(false)
}

/// `netsh ... show rule name=X verbose` output (verbose is required to see
/// the Program path). Runs under code page 65001 so a Vietnamese exe path
/// survives capture; falls back to plain netsh if cmd.exe is unavailable.
/// The rule name is a fixed constant, never user input.
#[cfg(windows)]
pub(crate) fn netsh_show_rule_verbose(name: &str) -> Option<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // Tên quy tắc đi vào dòng lệnh cmd /C: chỉ chấp nhận tên cố định
    // dạng chữ/số/gạch dưới, không bao giờ nội suy chuỗi lạ vào shell.
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let Ok(netsh_path) = qlpm_common::system_tools::resolve_system_tool("netsh.exe") else {
        return None;
    };
    let cmdline = format!(
        "chcp 65001 >nul && \"{}\" advfirewall firewall show rule name={name} verbose",
        netsh_path.display()
    );
    if let Ok(out) = qlpm_common::system_tools::system_tool_command("cmd.exe")
        .map(|mut c| {
            c.args(["/C", &cmdline]).creation_flags(CREATE_NO_WINDOW);
            c
        })
        .and_then(|mut c| c.output().map_err(|e| e.to_string()))
    {
        if out.status.success() {
            return Some(String::from_utf8_lossy(&out.stdout).into_owned());
        }
    }
    let mut command = qlpm_common::system_tools::system_tool_command("netsh.exe").ok()?;
    let out = command
        .args([
            "advfirewall",
            "firewall",
            "show",
            "rule",
            &format!("name={name}"),
            "verbose",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        None
    }
}

/// True only when both teacher rules exist *and* match the currently
/// running exe path, ports, profile and LocalSubnet scope. A same-named
/// rule left pointing at an older extracted copy returns false here, so
/// `ensure_teacher_firewall` re-creates it instead of trusting the name.
#[cfg(windows)]
pub(crate) fn teacher_firewall_rules_present(tcp_port: u16, udp_port: u16) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let exe = exe.to_string_lossy().into_owned();
    [
        ("QLPM_Teacher_TCP", "TCP", tcp_port),
        ("QLPM_Teacher_UDP", "UDP", udp_port),
    ]
    .iter()
    .all(|(name, proto, port)| {
        netsh_show_rule_verbose(name)
            .map(|out| firewall_rule_matches(&out, name, proto, *port, &exe))
            .unwrap_or(false)
    })
}

/// Create the teacher rules. Requires elevation; called from the hidden
/// `--setup-firewall` relaunch. Program-scoped + LocalSubnet + any profile
/// so a Public-profile classroom/home network still works while the ports
/// stay unreachable from outside the LAN subnet.
#[cfg(windows)]
pub(crate) fn setup_teacher_firewall(tcp_port: u16, udp_port: u16) -> Result<(), String> {
    remove_conflicting_block_rules(tcp_port, udp_port);
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.to_string_lossy().into_owned();
    for (name, proto, port) in [
        ("QLPM_Teacher_TCP", "TCP", tcp_port),
        ("QLPM_Teacher_UDP", "UDP", udp_port),
    ] {
        let _ = netsh(&[
            "advfirewall",
            "firewall",
            "delete",
            "rule",
            &format!("name={name}"),
        ]);
        let port_s = port.to_string();
        let program = format!("program={exe}");
        let localport = format!("localport={port_s}");
        if !netsh(&[
            "advfirewall",
            "firewall",
            "add",
            "rule",
            &format!("name={name}"),
            "dir=in",
            "action=allow",
            &format!("protocol={proto}"),
            &localport,
            &program,
            "remoteip=LocalSubnet",
            "profile=any",
            "enable=yes",
        ]) {
            return Err(format!("Không tạo được rule tường lửa {name}."));
        }
    }
    Ok(())
}

/// Firewall health for the teacher UI / tray. `state` is one of
/// "ok" | "missing" | "blocked" | "unknown"; message is teacher-facing
/// Vietnamese. Anything we cannot verify is "unknown", never "ok".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirewallStatus {
    pub state: &'static str,
    pub message: String,
}

impl FirewallStatus {
    pub fn is_ok(&self) -> bool {
        self.state == "ok"
    }
}

/// True when `netsh ... show rule name=all verbose` output contains an
/// enabled inbound *block* rule that would stop student traffic: either it
/// targets this exe, or it targets TCP/UDP on the QLPM ports for any
/// program. Windows creates such block rules when the Defender Firewall
/// prompt is dismissed; block wins over allow, which is exactly the
/// "rule looks right, no prompt, connection timed out" failure.
#[cfg(any(windows, test))]
pub(crate) fn block_rule_conflicts(
    output: &str,
    exe_path: &str,
    tcp_port: u16,
    udp_port: u16,
) -> bool {
    for chunk in
        output.split("----------------------------------------------------------------------")
    {
        let values: Vec<String> = chunk
            .lines()
            .filter_map(|l| l.split_once(':').map(|(_, v)| v.trim().to_string()))
            .collect();
        if values.is_empty() {
            continue;
        }
        let lower: Vec<String> = values.iter().map(|v| v.to_lowercase()).collect();
        let has = |wanted: &[&str]| lower.iter().any(|v| wanted.contains(&v.as_str()));
        let is_block = has(&["block", "chặn", "chan"]);
        let inbound = has(&["in", "vào"]);
        let enabled = has(&["yes", "có", "true"]);
        if !(is_block && inbound && enabled) {
            continue;
        }
        let program_match = values
            .iter()
            .filter_map(|v| extract_windows_path(v))
            .any(|p| windows_paths_match(&p, exe_path));
        let port_match = (tcp_port > 0
            && lower.iter().any(|v| v == "tcp")
            && values.iter().any(|v| v == &tcp_port.to_string()))
            || (udp_port > 0
                && lower.iter().any(|v| v == "udp")
                && values.iter().any(|v| v == &udp_port.to_string()));
        if program_match || port_match {
            return true;
        }
    }
    false
}

#[cfg(windows)]
fn netsh_show_all_rules_verbose() -> Option<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Ok(netsh_path) = qlpm_common::system_tools::resolve_system_tool("netsh.exe") else {
        return None;
    };
    let cmdline = format!(
        "chcp 65001 >nul && \"{}\" advfirewall firewall show rule name=all verbose",
        netsh_path.display()
    );
    if let Ok(out) = qlpm_common::system_tools::system_tool_command("cmd.exe")
        .map(|mut c| {
            c.args(["/C", &cmdline]).creation_flags(CREATE_NO_WINDOW);
            c
        })
        .and_then(|mut c| c.output().map_err(|e| e.to_string()))
    {
        if out.status.success() {
            return Some(String::from_utf8_lossy(&out.stdout).into_owned());
        }
    }
    None
}

/// TTL của cache trạng thái tường lửa: `/api/info` được giao diện gọi
/// lặp lại, mỗi lần kiểm chứng thật phải chạy netsh vài lần (chậm,
/// tốn CPU). 45 giây đủ tươi cho giáo viên, và sửa tường lửa xong thì
/// cache bị xóa ngay (xem `invalidate_firewall_status_cache`).
const FIREWALL_STATUS_TTL: std::time::Duration = std::time::Duration::from_secs(45);

struct CachedFirewallStatus {
    at: std::time::Instant,
    tcp_port: u16,
    udp_port: u16,
    /// Generation tại thời điểm bắt đầu kiểm chứng; invalidate tăng
    /// generation nên kết quả tính dở trước lúc sửa tường lửa không
    /// ghi ngược vào cache sau khi đã bị xóa.
    generation: u64,
    status: FirewallStatus,
}

/// Tăng mỗi lần invalidate. `/api/info` đang kiểm chứng dở (netsh chậm)
/// trong khi giáo viên bấm Sửa tường lửa: lần kiểm chứng cũ xong sau
/// lúc invalidate sẽ thấy generation đã đổi và không lưu kết quả cũ.
static FIREWALL_STATUS_GENERATION: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

fn firewall_status_generation() -> u64 {
    FIREWALL_STATUS_GENERATION.load(std::sync::atomic::Ordering::SeqCst)
}

static FIREWALL_STATUS_CACHE: std::sync::Mutex<Option<CachedFirewallStatus>> =
    std::sync::Mutex::new(None);
/// Tuần tự hóa lần kiểm chứng thật để nhiều yêu cầu `/api/info` cùng
/// lúc chỉ chạy netsh một lần (single-flight), các yêu cầu sau dùng
/// cache. Khóa này chỉ giữ trong lúc kiểm chứng tường lửa, không liên
/// quan khóa máy trạm/giao diện khác.
static FIREWALL_STATUS_COMPUTE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn cached_firewall_status(
    tcp_port: u16,
    udp_port: u16,
    now: std::time::Instant,
) -> Option<FirewallStatus> {
    let guard = FIREWALL_STATUS_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard.as_ref().and_then(|cached| {
        (cached.tcp_port == tcp_port
            && cached.udp_port == udp_port
            && cached.generation == firewall_status_generation()
            && now.duration_since(cached.at) < FIREWALL_STATUS_TTL)
            .then(|| cached.status.clone())
    })
}

/// Chỉ lưu khi generation chưa đổi từ lúc bắt đầu kiểm chứng. Trả
/// `false` nếu đã có invalidate (sửa tường lửa) trong lúc tính: kết quả
/// này thuộc trạng thái trước khi sửa, lưu vào sẽ che kết quả thật.
fn store_firewall_status_if_current(
    generation: u64,
    tcp_port: u16,
    udp_port: u16,
    status: FirewallStatus,
) -> bool {
    if generation != firewall_status_generation() {
        return false;
    }
    let mut guard = FIREWALL_STATUS_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    // Kiểm lại trong khóa: invalidate có thể chen giữa hai bước trên.
    if generation != firewall_status_generation() {
        return false;
    }
    *guard = Some(CachedFirewallStatus {
        at: std::time::Instant::now(),
        tcp_port,
        udp_port,
        generation,
        status,
    });
    true
}

/// Xóa cache sau khi sửa/tạo lại quy tắc để lần kiểm chứng kế tiếp là
/// kết quả thật, không phải trạng thái cũ trước khi sửa.
fn invalidate_firewall_status_cache() {
    // Tăng generation trước khi xóa: lần kiểm chứng đang chạy dở ở
    // luồng /api/info khác sẽ không ghi ngược kết quả cũ vào cache.
    FIREWALL_STATUS_GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let mut guard = FIREWALL_STATUS_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *guard = None;
}

/// Trạng thái tường lửa (có cache TTL 45 giây, xem trên).
pub fn teacher_firewall_status(tcp_port: u16, udp_port: u16) -> FirewallStatus {
    // Tối đa vài vòng: nếu invalidate (sửa tường lửa) chen vào lúc đang
    // kiểm chứng, tính lại từ trạng thái mới thay vì trả/lưu kết quả cũ.
    let mut last_status = None;
    for _ in 0..3 {
        if let Some(status) = cached_firewall_status(tcp_port, udp_port, std::time::Instant::now())
        {
            return status;
        }
        let _compute = FIREWALL_STATUS_COMPUTE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        // Yêu cầu khác có thể đã kiểm chứng xong trong lúc chờ khóa.
        if let Some(status) = cached_firewall_status(tcp_port, udp_port, std::time::Instant::now())
        {
            return status;
        }
        let generation = firewall_status_generation();
        let status = teacher_firewall_status_uncached(tcp_port, udp_port);
        if store_firewall_status_if_current(generation, tcp_port, udp_port, status.clone()) {
            return status;
        }
        last_status = Some(status);
        // generation đã đổi trong lúc tính: vòng sau kiểm chứng lại.
    }
    last_status.unwrap_or_else(|| teacher_firewall_status_uncached(tcp_port, udp_port))
}

#[cfg(windows)]
fn teacher_firewall_status_uncached(tcp_port: u16, udp_port: u16) -> FirewallStatus {
    let Ok(exe) = std::env::current_exe() else {
        return FirewallStatus { state: "unknown", message: "Chưa kiểm chứng được tường lửa (không xác định được đường dẫn chương trình). Thầy bấm Sửa tường lửa giúp em.".into() };
    };
    let exe = exe.to_string_lossy().into_owned();
    let allow_ok = teacher_firewall_rules_present(tcp_port, udp_port);
    match netsh_show_all_rules_verbose() {
        Some(all) => {
            if block_rule_conflicts(&all, &exe, tcp_port, udp_port) {
                FirewallStatus { state: "blocked", message: format!("Tường lửa đang có quy tắc CHẶN cổng điều khiển {tcp_port}/{udp_port} (thường do Windows tự tạo khi hộp hỏi tường lửa bị bỏ qua). Thầy bấm Sửa tường lửa, rồi bấm Yes khi Windows hỏi quyền.") }
            } else if allow_ok {
                FirewallStatus { state: "ok", message: format!("Tường lửa đã mở cổng điều khiển {tcp_port} (TCP) và {udp_port} (UDP) cho chương trình đang chạy, chỉ trong mạng nội bộ.") }
            } else {
                FirewallStatus { state: "missing", message: format!("Tường lửa chưa mở đúng cổng điều khiển {tcp_port}/{udp_port} cho bản chương trình đang chạy (có thể do giải nén sang thư mục khác). Thầy bấm Sửa tường lửa, rồi bấm Yes khi Windows hỏi quyền.") }
            }
        }
        None => FirewallStatus { state: "unknown", message: "Chưa kiểm chứng được tường lửa trên máy này. Thầy bấm Sửa tường lửa để tạo lại quy tắc cho chắc chắn.".into() },
    }
}

#[cfg(not(windows))]
fn teacher_firewall_status_uncached(_tcp_port: u16, _udp_port: u16) -> FirewallStatus {
    FirewallStatus {
        state: "ok",
        message: "Không áp dụng tường lửa Windows trên hệ điều hành này.".into(),
    }
}

/// Remove enabled inbound block rules that conflict with QLPM (this exe or
/// the QLPM ports). Requires elevation; PowerShell NetSecurity cmdlets are
/// the only supported way to enumerate rules by program/port filter.
/// Best-effort: failure is reported by the status re-check afterwards.
/// PowerShell script (hằng số, không nội suy chuỗi): đường dẫn exe và
/// cổng truyền qua biến môi trường `$env:QLPM_*`. Nội suy thẳng vào
/// chuỗi đơn trong PowerShell không an toàn với dấu nháy Unicode
/// (‘ ’ ‚ ‛ — PowerShell nhận cả dấu nháy cong làm dấu phân cách
/// chuỗi) có thể xuất hiện trong tên thư mục của giáo viên; qua biến
/// môi trường thì giá trị không bao giờ bị phân tích như mã lệnh.
/// Chỉ xóa rule chặn thật sự cản QLPM: đúng chương trình này, hoặc đúng
/// cặp giao thức+cổng (TCP/cổng TCP, UDP/cổng UDP; giao thức Any cản cả
/// hai). Rule chặn UDP trên số cổng TCP (hay ngược lại) không cản lưu
/// lượng QLPM nên không được xóa oan rule của phần mềm khác.
const REMOVE_BLOCK_RULES_SCRIPT: &str = "$ErrorActionPreference='SilentlyContinue'; \
    $exe=$env:QLPM_FW_EXE; $tcp=$env:QLPM_FW_TCP_PORT; $udp=$env:QLPM_FW_UDP_PORT; \
    Get-NetFirewallRule -Direction Inbound -Action Block -Enabled True | ForEach-Object { \
      $r=$_; $app=$r|Get-NetFirewallApplicationFilter; $port=$r|Get-NetFirewallPortFilter; \
      $proto=[string]$port.Protocol; \
      $tcpBlock=(($proto -eq 'TCP') -or ($proto -eq '6') -or ($proto -eq 'Any')) -and ($port.LocalPort -contains $tcp); \
      $udpBlock=(($proto -eq 'UDP') -or ($proto -eq '17') -or ($proto -eq 'Any')) -and ($port.LocalPort -contains $udp); \
      if (($app.Program -eq $exe) -or $tcpBlock -or $udpBlock) { \
        $r|Remove-NetFirewallRule } }";

#[cfg(windows)]
fn remove_conflicting_block_rules(tcp_port: u16, udp_port: u16) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if let Ok(mut command) = qlpm_common::system_tools::system_tool_command("powershell.exe") {
        let _ = command
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                REMOVE_BLOCK_RULES_SCRIPT,
            ])
            .env("QLPM_FW_EXE", exe.as_os_str())
            .env("QLPM_FW_TCP_PORT", tcp_port.to_string())
            .env("QLPM_FW_UDP_PORT", udp_port.to_string())
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

/// One-click repair: verify, and if not OK create/repair rules through a
/// single UAC prompt, then verify again. Returns a teacher-facing message.
#[cfg(windows)]
pub fn repair_teacher_firewall(tcp_port: u16, udp_port: u16) -> Result<String, String> {
    // Giáo viên bấm sửa tường minh: luôn kiểm chứng thật, không trả
    // lời từ cache trạng thái của /api/info.
    invalidate_firewall_status_cache();
    let before = teacher_firewall_status(tcp_port, udp_port);
    if before.is_ok() {
        return Ok(format!(
            "{} Cổng điều khiển đang sẵn sàng, thầy không cần làm gì thêm.",
            before.message
        ));
    }
    if is_elevated() {
        // `setup_teacher_firewall` tự xóa rule chặn xung đột trước khi
        // tạo rule mới; không gọi `remove_conflicting_block_rules`
        // thêm ở đây để khỏi chạy PowerShell quét rule hai lần.
        setup_teacher_firewall(tcp_port, udp_port)?;
    } else {
        relaunch_elevated_setup(tcp_port, udp_port)?;
    }
    invalidate_firewall_status_cache();
    let after = teacher_firewall_status(tcp_port, udp_port);
    if after.is_ok() {
        Ok(format!("Đã sửa tường lửa xong. {}", after.message))
    } else {
        Err(format!("Đã thử sửa tường lửa nhưng chưa đạt: {} Thầy bấm Sửa tường lửa lần nữa và bấm Yes khi Windows hỏi quyền; nếu vẫn lỗi, chụp màn hình này gửi em.", after.message))
    }
}

#[cfg(not(windows))]
pub fn repair_teacher_firewall(_tcp_port: u16, _udp_port: u16) -> Result<String, String> {
    Ok("Không áp dụng tường lửa Windows trên hệ điều hành này.".into())
}

#[cfg(windows)]
fn relaunch_elevated_setup(tcp_port: u16, udp_port: u16) -> Result<(), String> {
    #[repr(C)]
    struct ShellExecuteInfoW {
        cb_size: u32,
        f_mask: u32,
        hwnd: *mut core::ffi::c_void,
        lp_verb: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show: i32,
        h_inst_app: *mut core::ffi::c_void,
        lp_id_list: *mut core::ffi::c_void,
        lp_class: *const u16,
        hkey_class: *mut core::ffi::c_void,
        dw_hot_key: u32,
        h_icon_or_monitor: *mut core::ffi::c_void,
        h_process: *mut core::ffi::c_void,
    }
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteExW(info: *mut ShellExecuteInfoW) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn WaitForSingleObject(h: *mut core::ffi::c_void, ms: u32) -> u32;
        fn CloseHandle(h: *mut core::ffi::c_void) -> i32;
    }
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let verb = wide("runas");
    let file = wide(&exe.to_string_lossy());
    let params = wide(&format!("--setup-firewall {tcp_port} {udp_port}"));
    let mut info = ShellExecuteInfoW {
        cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
        f_mask: 0x0000_0040,
        hwnd: core::ptr::null_mut(),
        lp_verb: verb.as_ptr(),
        lp_file: file.as_ptr(),
        lp_parameters: params.as_ptr(),
        lp_directory: core::ptr::null(),
        n_show: 0,
        h_inst_app: core::ptr::null_mut(),
        lp_id_list: core::ptr::null_mut(),
        lp_class: core::ptr::null(),
        hkey_class: core::ptr::null_mut(),
        dw_hot_key: 0,
        h_icon_or_monitor: core::ptr::null_mut(),
        h_process: core::ptr::null_mut(),
    };
    unsafe {
        if ShellExecuteExW(&mut info) == 0 || info.h_process.is_null() {
            return Err("Windows chưa cấp quyền quản trị (có thể thầy đã bấm No). Thầy bấm Sửa tường lửa lại và bấm Yes giúp em.".into());
        }
        WaitForSingleObject(info.h_process, 60_000);
        CloseHandle(info.h_process);
    }
    Ok(())
}

/// Startup check: repair automatically when status is not OK (one UAC).
#[cfg(windows)]
pub(crate) fn ensure_teacher_firewall(tcp_port: u16, udp_port: u16) {
    let status = teacher_firewall_status(tcp_port, udp_port);
    if status.is_ok() {
        println!("- {}", status.message);
        return;
    }
    println!(
        "- {} Windows sẽ hỏi quyền, thầy bấm Yes giúp em.",
        status.message
    );
    match repair_teacher_firewall(tcp_port, udp_port) {
        Ok(msg) => println!("- {msg}"),
        Err(e) => eprintln!("[QLPM-AI] {e}"),
    }
}

#[cfg(not(windows))]
pub(crate) fn ensure_teacher_firewall(_tcp_port: u16, _udp_port: u16) {}

pub const MOBILE_HTTP_RULE_NAME: &str = "QLPM_Teacher_Mobile_HTTP";

#[cfg(windows)]
const REMOVE_MOBILE_BLOCK_RULES_SCRIPT: &str = "$ErrorActionPreference='SilentlyContinue'; \
    $exe=$env:QLPM_FW_EXE; $tcp=$env:QLPM_FW_TCP_PORT; \
    Get-NetFirewallRule -Direction Inbound -Action Block -Enabled True | ForEach-Object { \
      $r=$_; $app=$r|Get-NetFirewallApplicationFilter; $port=$r|Get-NetFirewallPortFilter; \
      $proto=[string]$port.Protocol; \
      $tcpBlock=(($proto -eq 'TCP') -or ($proto -eq '6') -or ($proto -eq 'Any')) -and ($port.LocalPort -contains $tcp); \
      if (($app.Program -eq $exe) -or $tcpBlock) { \
        $r|Remove-NetFirewallRule } }";

/// Check Windows firewall status for the optional Mobile Wi-Fi LAN TCP port.
#[cfg(windows)]
pub fn mobile_firewall_status(mobile_port: u16) -> FirewallStatus {
    let Ok(exe) = std::env::current_exe() else {
        return FirewallStatus {
            state: "unknown",
            message: "Chưa kiểm chứng được tường lửa cho cổng Điện thoại LAN.".into(),
        };
    };
    let exe = exe.to_string_lossy().into_owned();
    let allow_ok = netsh_show_rule_verbose(MOBILE_HTTP_RULE_NAME)
        .map(|out| firewall_rule_matches(&out, MOBILE_HTTP_RULE_NAME, "TCP", mobile_port, &exe))
        .unwrap_or(false);
    match netsh_show_all_rules_verbose() {
        Some(all) => {
            if block_rule_conflicts(&all, &exe, mobile_port, 0) {
                FirewallStatus {
                    state: "blocked",
                    message: format!(
                        "Tường lửa đang CHẶN cổng TCP {mobile_port} cho Điện thoại LAN. Bấm \"Mở cổng tường lửa Mobile\" (chọn Yes khi Windows hỏi UAC)."
                    ),
                }
            } else if allow_ok {
                FirewallStatus {
                    state: "ok",
                    message: format!(
                        "Tường lửa đã mở cổng TCP {mobile_port} (chỉ trong mạng LAN) cho Điện thoại."
                    ),
                }
            } else {
                FirewallStatus {
                    state: "missing",
                    message: format!(
                        "Tường lửa chưa mở cổng TCP {mobile_port} cho Điện thoại LAN. Nếu điện thoại quét QR không vào được, bấm \"Mở cổng tường lửa Mobile\"."
                    ),
                }
            }
        }
        None => FirewallStatus {
            state: "unknown",
            message: format!(
                "Chưa kiểm chứng được tường lửa cổng TCP {mobile_port}. Nếu điện thoại không vào được, bấm \"Mở cổng tường lửa Mobile\"."
            ),
        },
    }
}

#[cfg(not(windows))]
pub fn mobile_firewall_status(_mobile_port: u16) -> FirewallStatus {
    FirewallStatus {
        state: "ok",
        message: "Không áp dụng tường lửa Windows trên hệ điều hành này.".into(),
    }
}

#[cfg(windows)]
pub(crate) fn setup_mobile_firewall(mobile_port: u16) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if let Ok(mut command) = qlpm_common::system_tools::system_tool_command("powershell.exe") {
        let _ = command
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                REMOVE_MOBILE_BLOCK_RULES_SCRIPT,
            ])
            .env("QLPM_FW_EXE", exe.as_os_str())
            .env("QLPM_FW_TCP_PORT", mobile_port.to_string())
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    let exe_str = exe.to_string_lossy().into_owned();
    let _ = netsh(&[
        "advfirewall",
        "firewall",
        "delete",
        "rule",
        &format!("name={MOBILE_HTTP_RULE_NAME}"),
    ]);
    let port_s = mobile_port.to_string();
    let program = format!("program={exe_str}");
    let localport = format!("localport={port_s}");
    if !netsh(&[
        "advfirewall",
        "firewall",
        "add",
        "rule",
        &format!("name={MOBILE_HTTP_RULE_NAME}"),
        "dir=in",
        "action=allow",
        "protocol=TCP",
        &localport,
        &program,
        "remoteip=LocalSubnet",
        "profile=any",
        "enable=yes",
    ]) {
        return Err(format!(
            "Không tạo được rule tường lửa {MOBILE_HTTP_RULE_NAME}."
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn relaunch_elevated_mobile_setup(mobile_port: u16) -> Result<(), String> {
    #[repr(C)]
    struct ShellExecuteInfoW {
        cb_size: u32,
        f_mask: u32,
        hwnd: *mut core::ffi::c_void,
        lp_verb: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show: i32,
        h_inst_app: *mut core::ffi::c_void,
        lp_id_list: *mut core::ffi::c_void,
        lp_class: *const u16,
        hkey_class: *mut core::ffi::c_void,
        dw_hot_key: u32,
        h_icon_or_monitor: *mut core::ffi::c_void,
        h_process: *mut core::ffi::c_void,
    }
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteExW(info: *mut ShellExecuteInfoW) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn WaitForSingleObject(h: *mut core::ffi::c_void, ms: u32) -> u32;
        fn CloseHandle(h: *mut core::ffi::c_void) -> i32;
    }
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let verb = wide("runas");
    let file = wide(&exe.to_string_lossy());
    let params = wide(&format!("--setup-mobile-firewall {mobile_port}"));
    let mut info = ShellExecuteInfoW {
        cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
        f_mask: 0x0000_0040,
        hwnd: core::ptr::null_mut(),
        lp_verb: verb.as_ptr(),
        lp_file: file.as_ptr(),
        lp_parameters: params.as_ptr(),
        lp_directory: core::ptr::null(),
        n_show: 0,
        h_inst_app: core::ptr::null_mut(),
        lp_id_list: core::ptr::null_mut(),
        lp_class: core::ptr::null(),
        hkey_class: core::ptr::null_mut(),
        dw_hot_key: 0,
        h_icon_or_monitor: core::ptr::null_mut(),
        h_process: core::ptr::null_mut(),
    };
    unsafe {
        if ShellExecuteExW(&mut info) == 0 || info.h_process.is_null() {
            return Err("Windows chưa cấp quyền quản trị (có thể thầy đã bấm No). Thầy bấm lại nút Mở cổng tường lửa Mobile và chọn Yes giúp em.".into());
        }
        WaitForSingleObject(info.h_process, 60_000);
        CloseHandle(info.h_process);
    }
    Ok(())
}

/// One-click repair for the optional Mobile Wi-Fi LAN firewall rule (UAC if needed).
#[cfg(windows)]
pub fn repair_mobile_firewall(mobile_port: u16) -> Result<String, String> {
    if is_elevated() {
        setup_mobile_firewall(mobile_port)?;
    } else {
        relaunch_elevated_mobile_setup(mobile_port)?;
    }
    let after = mobile_firewall_status(mobile_port);
    if after.is_ok() {
        Ok(format!(
            "Đã mở cổng tường lửa cho Điện thoại LAN. {}",
            after.message
        ))
    } else {
        Err(format!(
            "Chưa xác nhận mở được cổng tường lửa Mobile: {}",
            after.message
        ))
    }
}

#[cfg(not(windows))]
pub fn repair_mobile_firewall(_mobile_port: u16) -> Result<String, String> {
    Ok("Không áp dụng tường lửa Windows trên hệ điều hành này.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Realistic `netsh advfirewall firewall show rule name=QLPM_Teacher_TCP
    /// verbose` output (English Windows) for the rule setup_teacher_firewall
    /// creates. Regression fixture for 26/12/2026: the same rule pointing at
    /// an older extracted folder must NOT count as present.
    fn netsh_tcp_rule(program: &str) -> String {
        format!(
            "\r\nRule Name:                            QLPM_Teacher_TCP\r\n\
             ----------------------------------------------------------------------\r\n\
             Enabled:                              Yes\r\n\
             Direction:                            In\r\n\
             Profiles:                             Domain,Private,Public\r\n\
             Grouping:                             \r\n\
             LocalIP:                              Any\r\n\
             RemoteIP:                             LocalSubnet\r\n\
             Protocol:                             TCP\r\n\
             LocalPort:                            45450\r\n\
             RemotePort:                           Any\r\n\
             Edge traversal:                       No\r\n\
             Action:                               Allow\r\n\
             Program:                              {program}\r\n\
             InterfaceTypes:                       Any\r\n\
             Security:                             NotRequired\r\n\
             Rule source:                          Local Setting\r\n\
             Ok.\r\n"
        )
    }

    const EXE_NOW: &str = r"C:\Users\ThayChau\Desktop\QLPM-AI-moi\QLPM_AI_Server.exe";

    #[test]
    fn firewall_rule_matches_current_exe_only() {
        let good = netsh_tcp_rule(EXE_NOW);
        assert!(firewall_rule_matches(
            &good,
            "QLPM_Teacher_TCP",
            "TCP",
            45450,
            EXE_NOW
        ));
        // Case / separator / verbatim-prefix differences are the same file.
        assert!(firewall_rule_matches(
            &good,
            "QLPM_Teacher_TCP",
            "TCP",
            45450,
            r"\\?\c:/users/thaychau/desktop/qlpm-ai-moi/qlpm_ai_server.exe"
        ));

        // The 26/12/2026 root cause: same-named rule from the previous
        // extracted copy. Name-only checking said "present"; the running
        // exe in the new folder was never allowed inbound.
        let stale = netsh_tcp_rule(r"C:\Users\ThayChau\Downloads\QLPM-AI-cu\QLPM_AI_Server.exe");
        assert!(!firewall_rule_matches(
            &stale,
            "QLPM_Teacher_TCP",
            "TCP",
            45450,
            EXE_NOW
        ));

        // Port-scoped rule (Program: Any) is not our program-scoped rule.
        let port_only = netsh_tcp_rule("Any");
        assert!(!firewall_rule_matches(
            &port_only,
            "QLPM_Teacher_TCP",
            "TCP",
            45450,
            EXE_NOW
        ));

        // Missing rule / unrelated output.
        assert!(!firewall_rule_matches(
            "No rules match the specified criteria.\r\nOk.\r\n",
            "QLPM_Teacher_TCP",
            "TCP",
            45450,
            EXE_NOW
        ));
    }

    #[test]
    fn firewall_rule_rejects_wrong_port_profile_state_or_scope() {
        let good = netsh_tcp_rule(EXE_NOW);
        for (label, mutated) in [
            ("wrong local port", good.replace("45450", "45451")),
            (
                "wrong protocol",
                good.replace(
                    "Protocol:                             TCP",
                    "Protocol:                             UDP",
                ),
            ),
            (
                "private/domain only",
                good.replace("Domain,Private,Public", "Domain,Private"),
            ),
            (
                "disabled",
                good.replace(
                    "Enabled:                              Yes",
                    "Enabled:                              No",
                ),
            ),
            (
                "outbound",
                good.replace(
                    "Direction:                            In",
                    "Direction:                            Out",
                ),
            ),
            (
                "block action",
                good.replace(
                    "Action:                               Allow",
                    "Action:                               Block",
                ),
            ),
            (
                "remote any",
                good.replace(
                    "RemoteIP:                             LocalSubnet",
                    "RemoteIP:                             Any",
                ),
            ),
        ] {
            assert!(
                !firewall_rule_matches(&mutated, "QLPM_Teacher_TCP", "TCP", 45450, EXE_NOW),
                "{label} must not count as the teacher rule"
            );
        }
        // Asking for the UDP rule against TCP output must fail too.
        assert!(!firewall_rule_matches(
            &good,
            "QLPM_Teacher_UDP",
            "UDP",
            45451,
            EXE_NOW
        ));
    }

    #[test]
    fn firewall_rule_matches_vietnamese_netsh_and_duplicate_blocks() {
        // Vietnamese labels/values (best-effort localization): matching is
        // value-based, so this must pass without English labels.
        let vi = format!(
            "Tên quy tắc: QLPM_Teacher_TCP\r\n\
             ----------------------------------------------------------------------\r\n\
             Đã bật: Có\r\n\
             Hướng: Vào\r\n\
             Hồ sơ: Miền,Riêng tư,Công khai\r\n\
             IP cục bộ: Bất kỳ\r\n\
             IP từ xa: Mạng con cục bộ\r\n\
             Giao thức: TCP\r\n\
             Cổng cục bộ: 45450\r\n\
             Cổng từ xa: Bất kỳ\r\n\
             Hành động: Cho phép\r\n\
             Chương trình: {EXE_NOW}\r\n\
             Ok.\r\n"
        );
        assert!(firewall_rule_matches(
            &vi,
            "QLPM_Teacher_TCP",
            "TCP",
            45450,
            EXE_NOW
        ));

        // Duplicate same-named rules: one stale + one correct = traffic is
        // allowed by the correct one, so present.
        let stale = netsh_tcp_rule(r"C:\Users\ThayChau\Downloads\QLPM-AI-cu\QLPM_AI_Server.exe");
        let both = format!("{stale}\r\n{}", netsh_tcp_rule(EXE_NOW));
        assert!(firewall_rule_matches(
            &both,
            "QLPM_Teacher_TCP",
            "TCP",
            45450,
            EXE_NOW
        ));

        // Fields must match within one block, not be mixed across blocks:
        // correct program on the wrong port + wrong program on the right
        // port still leaves the running exe blocked.
        let wrong_port = netsh_tcp_rule(EXE_NOW).replace("45450", "45499");
        let mixed = format!("{wrong_port}\r\n{stale}");
        assert!(!firewall_rule_matches(
            &mixed,
            "QLPM_Teacher_TCP",
            "TCP",
            45450,
            EXE_NOW
        ));
    }

    #[test]
    fn windows_path_matching_tolerates_mojibake_but_not_other_folders() {
        assert!(windows_paths_match(
            r"C:\Users\Thầy Châu\Desktop\QLPM\QLPM_AI_Server.exe",
            "C:\\Users\\Th\u{fffd}\u{fffd}y Ch\u{fffd}u\\Desktop\\QLPM\\QLPM_AI_Server.exe"
        ));
        assert!(!windows_paths_match(
            r"C:\Users\Thầy Châu\Desktop\QLPM\QLPM_AI_Server.exe",
            r"C:\Users\Thầy Châu\Downloads\QLPM\QLPM_AI_Server.exe"
        ));
        assert_eq!(
            extract_windows_path(r"C:\Program Files\QLPM AI\QLPM_AI_Server.exe").as_deref(),
            Some(r"C:\Program Files\QLPM AI\QLPM_AI_Server.exe")
        );
        assert_eq!(extract_windows_path("Any"), None);
    }
    fn netsh_block_rule(program: &str, action: &str) -> String {
        format!(
            "\r\nRule Name:                            QLPM_AI_Server\r\n\
             ----------------------------------------------------------------------\r\n\
             Enabled:                              Yes\r\n\
             Direction:                            In\r\n\
             Profiles:                             Domain,Private,Public\r\n\
             LocalIP:                              Any\r\n\
             RemoteIP:                             Any\r\n\
             Protocol:                             TCP\r\n\
             LocalPort:                            Any\r\n\
             RemotePort:                           Any\r\n\
             Action:                               {action}\r\n\
             Program:                              {program}\r\n\
             Ok.\r\n"
        )
    }

    #[test]
    fn block_rule_for_program_or_port_is_a_conflict() {
        let block = netsh_block_rule(EXE_NOW, "Block");
        assert!(block_rule_conflicts(&block, EXE_NOW, 45450, 45451));
        let old = netsh_block_rule(
            r"C:\Users\ThayChau\Downloads\QLPM-AI-cu\QLPM_AI_Server.exe",
            "Block",
        );
        assert!(!block_rule_conflicts(&old, EXE_NOW, 45450, 45451));
        let allow = netsh_block_rule(EXE_NOW, "Allow");
        assert!(!block_rule_conflicts(&allow, EXE_NOW, 45450, 45451));
        let port_block = netsh_tcp_rule("Any").replace(
            "Action:                               Allow",
            "Action:                               Block",
        );
        assert!(block_rule_conflicts(&port_block, EXE_NOW, 45450, 45451));
        let disabled = block.replace(
            "Enabled:                              Yes",
            "Enabled:                              No",
        );
        assert!(!block_rule_conflicts(&disabled, EXE_NOW, 45450, 45451));
        let vi = format!(
            "Tên quy tắc: QLPM_AI_Server\r\n\
             ----------------------------------------------------------------------\r\n\
             Đã bật: Có\r\nHướng: Vào\r\nGiao thức: TCP\r\nCổng cục bộ: Bất kỳ\r\n\
             Hành động: Chặn\r\nChương trình: {EXE_NOW}\r\nOk.\r\n"
        );
        assert!(block_rule_conflicts(&vi, EXE_NOW, 45450, 45451));
        let mixed = format!("{}\r\n{}", netsh_tcp_rule(EXE_NOW), block);
        assert!(block_rule_conflicts(&mixed, EXE_NOW, 45450, 45451));
    }

    #[test]
    fn powershell_script_takes_values_from_environment_only() {
        // Giá trị (đường dẫn exe có thể chứa dấu nháy Unicode) không bao
        // giờ được nội suy vào mã PowerShell.
        assert!(REMOVE_BLOCK_RULES_SCRIPT.contains("$env:QLPM_FW_EXE"));
        assert!(REMOVE_BLOCK_RULES_SCRIPT.contains("$env:QLPM_FW_TCP_PORT"));
        assert!(REMOVE_BLOCK_RULES_SCRIPT.contains("$env:QLPM_FW_UDP_PORT"));
        assert!(!REMOVE_BLOCK_RULES_SCRIPT.contains("{exe}"));
        assert!(!REMOVE_BLOCK_RULES_SCRIPT.contains("45450"));
        assert!(!REMOVE_BLOCK_RULES_SCRIPT.contains("45451"));
        // Xóa rule chặn phải xét đúng giao thức: cổng TCP chỉ đi với
        // TCP/Any, cổng UDP chỉ đi với UDP/Any.
        assert!(REMOVE_BLOCK_RULES_SCRIPT.contains("$port.Protocol"));
        assert!(REMOVE_BLOCK_RULES_SCRIPT.contains("-eq 'TCP'"));
        assert!(REMOVE_BLOCK_RULES_SCRIPT.contains("-eq 'UDP'"));
        assert!(REMOVE_BLOCK_RULES_SCRIPT.contains("$tcpBlock"));
        assert!(REMOVE_BLOCK_RULES_SCRIPT.contains("$udpBlock"));
    }

    #[test]
    fn firewall_status_cache_expires_invalidates_and_rejects_stale_write_back() {
        // Một test duy nhất cho cache tĩnh toàn cục: chạy song song với
        // test cache khác sẽ tranh invalidate/generation.
        invalidate_firewall_status_cache();
        let status = FirewallStatus {
            state: "ok",
            message: "đã mở".to_string(),
        };
        assert!(store_firewall_status_if_current(
            firewall_status_generation(),
            45450,
            45451,
            status
        ));
        let now = std::time::Instant::now();
        assert_eq!(
            cached_firewall_status(45450, 45451, now).map(|s| s.state),
            Some("ok")
        );
        // Khác cổng thì không dùng cache của cổng cũ.
        assert!(cached_firewall_status(45452, 45451, now).is_none());
        // Quá TTL 45 giây thì hết hạn.
        assert!(
            cached_firewall_status(45450, 45451, now + std::time::Duration::from_secs(46))
                .is_none()
        );
        invalidate_firewall_status_cache();
        assert!(cached_firewall_status(45450, 45451, now).is_none());

        // Race invalidate với /api/info: lần kiểm chứng bắt đầu trước
        // lúc sửa tường lửa (generation cũ) xong sau invalidate thì
        // không được ghi ngược kết quả cũ vào cache.
        let stale_generation = firewall_status_generation();
        invalidate_firewall_status_cache();
        let stale = FirewallStatus {
            state: "blocked",
            message: "trạng thái trước khi sửa".to_string(),
        };
        assert!(!store_firewall_status_if_current(
            stale_generation,
            45450,
            45451,
            stale
        ));
        assert!(cached_firewall_status(45450, 45451, std::time::Instant::now()).is_none());
        // Kết quả tính sau invalidate (generation hiện tại) lưu bình thường.
        let fresh = FirewallStatus {
            state: "ok",
            message: "đã sửa".to_string(),
        };
        assert!(store_firewall_status_if_current(
            firewall_status_generation(),
            45450,
            45451,
            fresh
        ));
        assert_eq!(
            cached_firewall_status(45450, 45451, std::time::Instant::now()).map(|s| s.state),
            Some("ok")
        );
        invalidate_firewall_status_cache();
    }
}
