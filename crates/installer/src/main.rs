//! QLPM-AI Student Workstation Installer CLI.
//! Version comes from Cargo.toml (`CARGO_PKG_VERSION`), never hardcoded.
//!
//! Install / repair / upgrade:
//!   CaiDat_QLPM_AI --install-student --params-file <file> [--dir <path>] [--quiet] [--dry-run] [--start-now]
//!   CaiDat_QLPM_AI --install-student --room <room_secret> --password <pass> [--server <ip|AUTO>] ...
//!   CaiDat_QLPM_AI --install-student [--server <ip|AUTO>]   (repair/upgrade: keep existing secret+password)
//!
//! Uninstall (asks for the teacher password when interactive):
//!   CaiDat_QLPM_AI --uninstall [--params-file <file> | --password <pass>] [--purge-archive] [--quiet] [--dry-run]
//!   CaiDat_QLPM_AI --uninstall --admin-force-uninstall   (explicit admin override, no password)
//!
//! There are no default ROOM/PASSWORD values. The preferred secret channel
//! is `--params-file`: a key=value file in an admin-only folder that the
//! installer deletes after reading, so secrets never appear on a command
//! line. `--room`/`--password` remain for compatibility but are visible in
//! the process list while the installer runs.
//!
//! Exit codes: 0 success, 1 execution failure, 2 usage/validation error,
//! 3 uninstall authentication failure.

pub mod diagnostics;
pub mod gui;
pub mod provisioning;
pub mod updater;

use provisioning::{
    acquire_installer_mutex, build_provisioning_plan_with_password_hash, build_reprovision_plan,
    build_student_provisioning_plan, build_uninstall_plan, dry_run_install_report,
    dry_run_uninstall_report, ensure_agent_connected, execute_setup_plan, execute_uninstall_plan,
    read_params_file, verify_uninstall_request, ParamsFile, StudentInstallSpec,
};
use std::io::{BufRead, Write};
use std::path::PathBuf;

#[derive(Default)]
struct Cli {
    gui: bool,
    install: bool,
    uninstall: bool,
    quiet: bool,
    dry_run: bool,
    start_now: bool,
    admin_force_uninstall: bool,
    purge_archive: bool,
    room: Option<String>,
    room_name: Option<String>,
    check_connection: bool,
    apply_update: bool,
    server: Option<String>,
    last_teacher_ip: Option<String>,
    password: Option<String>,
    /// Mã ghép nối 6 số một lần (thay cho mật khẩu khi cài mới).
    pairing_code: Option<String>,
    /// Địa chỉ máy giáo viên đã kiểm chứng (GUI đặt sau khi kiểm tra kết
    /// nối đạt) để claim không phải dò lại và không đốt lượt thử.
    pairing_teacher_addr: Option<String>,
    params_file: Option<PathBuf>,
    maytram_src: Option<PathBuf>,
    dir: Option<PathBuf>,
}

fn parse_bool_value(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" => Some(true),
        "0" | "false" | "no" | "" => Some(false),
        _ => None,
    }
}

fn parse_cli(args: &[String]) -> Result<Cli, String> {
    let mut cli = Cli::default();
    let mut i = 1;
    while i < args.len() {
        let arg = &args[i];
        let (flag, inline_value) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_string(), Some(v.to_string())),
            _ => (arg.clone(), None),
        };
        let mut take_value = |cli_name: &str| -> Result<String, String> {
            if let Some(v) = &inline_value {
                return Ok(v.clone());
            }
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("Thiếu giá trị cho {cli_name}."))
        };
        match flag.as_str() {
            "--gui" => cli.gui = true,
            "--install-student" => cli.install = true,
            "--uninstall" => cli.uninstall = true,
            "--quiet" | "-q" => cli.quiet = true,
            "--dry-run" => cli.dry_run = true,
            "--start-now" => cli.start_now = true,
            "--admin-force-uninstall" => cli.admin_force_uninstall = true,
            "--purge-archive" => {
                // WiX passes --purge-archive "[PURGEARCHIVE]" where the
                // property may be empty; accept an optional boolean value.
                if let Some(v) = &inline_value {
                    cli.purge_archive = parse_bool_value(v)
                        .ok_or_else(|| format!("Giá trị --purge-archive không hợp lệ: '{v}'."))?;
                } else if let Some(next) = args.get(i + 1) {
                    if let Some(parsed) = parse_bool_value(next) {
                        cli.purge_archive = parsed;
                        i += 1;
                    } else {
                        cli.purge_archive = true;
                    }
                } else {
                    cli.purge_archive = true;
                }
            }
            "--room" => cli.room = Some(take_value("--room")?),
            "--room-name" => cli.room_name = Some(take_value("--room-name")?),
            "--check-connection" => cli.check_connection = true,
            "--apply-student-update" => cli.apply_update = true,
            "--server" => cli.server = Some(take_value("--server")?),
            "--password" => cli.password = Some(take_value("--password")?),
            "--pairing-code" => cli.pairing_code = Some(take_value("--pairing-code")?),
            "--params-file" => cli.params_file = Some(PathBuf::from(take_value("--params-file")?)),
            "--maytram-src" => cli.maytram_src = Some(PathBuf::from(take_value("--maytram-src")?)),
            "--dir" => cli.dir = Some(PathBuf::from(take_value("--dir")?)),
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            other => {
                return Err(format!(
                    "Tham số không nhận diện được: '{other}'. Dùng --help để xem cách dùng."
                ))
            }
        }
        i += 1;
    }
    if cli.install && cli.uninstall {
        return Err("Không dùng đồng thời --install-student và --uninstall.".to_string());
    }
    Ok(cli)
}

fn print_help() {
    println!(
        "QLPM-AI Installer (v{}) — bộ cài máy học sinh",
        env!("CARGO_PKG_VERSION")
    );
    println!("Nhấp đúp file này (không tham số) để mở cửa sổ cài đặt bằng chuột.");
    println!();
    println!("Cài mới bằng mã ghép nối 6 số một lần (khuyến nghị: không gõ mật khẩu giáo viên trên máy học sinh):");
    println!("  CaiDat_QLPM_AI --install-student --room-name <ten_phong> --room <ma_phong> --pairing-code <123456> [--server AUTO|<ip>]");
    println!("  (Tạo mã trên máy giáo viên: Cài đặt > Mật khẩu GV & ghép nối. Bộ cài chỉ nhận hash mật khẩu đã niêm phong.)");
    println!("Cài mới / cập nhật ROOM-SERVER-PASSWORD thủ công (dự phòng; khuyến nghị dùng file tham số để bí mật không nằm trên dòng lệnh):");
    println!("  CaiDat_QLPM_AI --install-student --params-file <file> [--dir <path>] [--quiet] [--dry-run] [--start-now]");
    println!("  CaiDat_QLPM_AI --install-student --room <secret_phong_24+> --password <mk_10+> [--server AUTO|<ip>]");
    println!("Sửa chữa/nâng cấp giữ nguyên secret + mật khẩu cũ (chỉ áp SERVER mới nếu truyền):");
    println!("  CaiDat_QLPM_AI --install-student [--server AUTO|<ip>] [--quiet]");
    println!("Gỡ cài đặt (hỏi mật khẩu giáo viên khi chạy tương tác):");
    println!("  CaiDat_QLPM_AI --uninstall [--params-file <file> | --password <mk>] [--purge-archive] [--quiet] [--dry-run]");
    println!("  CaiDat_QLPM_AI --uninstall --admin-force-uninstall   (quản trị viên ghi đè tường minh, không mật khẩu)");
    println!();
    println!("File tham số (key=value, bộ cài xóa file sau khi đọc):");
    println!("  room_name=<tên phòng>  (kèm room=<mã phòng> khi ghép nối)");
    println!("  room=<secret phòng >= 24 ký tự, hoặc mã phòng khi có room_name>");
    println!("  server=AUTO");
    println!("  pairing_code=<mã ghép nối 6 số một lần>  (hoặc password=<mật khẩu giáo viên >= 10 ký tự>)");
    println!();
    println!("--dry-run chỉ in kế hoạch, tuyệt đối không ghi/xóa file hay sửa hệ thống.");
}

fn normalize_dir(raw: &str) -> PathBuf {
    let mut s = raw.trim().to_string();
    while s.ends_with("\\.") || s.ends_with("/.") {
        s.truncate(s.len() - 2);
    }
    while s.len() > 3 && (s.ends_with('\\') || s.ends_with('/')) {
        s.pop();
    }
    PathBuf::from(s)
}

fn is_interactive() -> bool {
    #[cfg(windows)]
    {
        extern "system" {
            fn GetStdHandle(n_std_handle: i32) -> *mut core::ffi::c_void;
            fn GetConsoleMode(h_console_handle: *mut core::ffi::c_void, lp_mode: *mut u32) -> i32;
        }
        const STD_INPUT_HANDLE: i32 = -10;
        // SAFETY: querying the console mode of stdin only.
        unsafe {
            let handle = GetStdHandle(STD_INPUT_HANDLE);
            let mut mode = 0u32;
            !handle.is_null() && GetConsoleMode(handle, &mut mode) != 0
        }
    }
    #[cfg(not(windows))]
    {
        extern "C" {
            fn isatty(fd: i32) -> i32;
        }
        // SAFETY: isatty on stdin fd.
        unsafe { isatty(0) == 1 }
    }
}

/// One keystroke applied to a masked password buffer. Pure logic so the
/// '*' feedback behaviour is unit-testable without a console.
#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
enum MaskKey {
    Push(char),
    Backspace,
    Submit,
    Cancel,
    Ignore,
}

#[cfg_attr(not(windows), allow(dead_code))]
fn classify_mask_key(ch: char) -> MaskKey {
    match ch {
        '\r' | '\n' => MaskKey::Submit,
        '\u{3}' => MaskKey::Cancel, // Ctrl+C
        '\u{8}' | '\u{7f}' => MaskKey::Backspace,
        c if c.is_control() => MaskKey::Ignore,
        c => MaskKey::Push(c),
    }
}

/// Prompt on the console. Password prompts echo one '*' per typed
/// character (teacher feedback 26/12/2026: fully hidden input made it
/// look like the keyboard was not working).
fn prompt(label: &str, secret: bool) -> Option<String> {
    print!("{label}");
    let _ = std::io::stdout().flush();
    if secret {
        #[cfg(windows)]
        {
            if let Some(v) = prompt_masked_windows() {
                return v;
            }
        }
    }
    let mut line = String::new();
    match std::io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim_end_matches(['\r', '\n']).to_string()),
    }
}

/// Windows masked read: raw console mode (no echo, no line input),
/// ReadConsoleW one UTF-16 unit at a time, print '*' per character and
/// erase on Backspace. Returns None outer when the console is not
/// usable (caller falls back to line input); Some(None) on cancel/EOF.
#[cfg(windows)]
fn prompt_masked_windows() -> Option<Option<String>> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(n_std_handle: i32) -> *mut core::ffi::c_void;
        fn GetConsoleMode(h: *mut core::ffi::c_void, lp_mode: *mut u32) -> i32;
        fn SetConsoleMode(h: *mut core::ffi::c_void, dw_mode: u32) -> i32;
        fn ReadConsoleW(
            h: *mut core::ffi::c_void,
            lp_buffer: *mut u16,
            n_number_of_chars_to_read: u32,
            lp_number_of_chars_read: *mut u32,
            lp_input_control: *mut core::ffi::c_void,
        ) -> i32;
    }
    const STD_INPUT_HANDLE: i32 = -10;
    const ENABLE_PROCESSED_INPUT: u32 = 0x0001;
    const ENABLE_LINE_INPUT: u32 = 0x0002;
    const ENABLE_ECHO_INPUT: u32 = 0x0004;
    // SAFETY: console mode toggled on stdin and always restored below.
    unsafe {
        let handle = GetStdHandle(STD_INPUT_HANDLE);
        let mut mode = 0u32;
        if handle.is_null() || GetConsoleMode(handle, &mut mode) == 0 {
            return None;
        }
        if SetConsoleMode(
            handle,
            mode & !(ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT),
        ) == 0
        {
            return None;
        }
        let mut value = String::new();
        let mut result: Option<String> = None;
        loop {
            let mut unit: u16 = 0;
            let mut read: u32 = 0;
            if ReadConsoleW(handle, &mut unit, 1, &mut read, core::ptr::null_mut()) == 0
                || read == 0
            {
                break;
            }
            // Decode a single UTF-16 unit; surrogate pairs arrive as two
            // units and are reassembled by collecting then lossy-decoding
            // only complete chars is overkill for passwords — collect
            // units and decode at submit.
            let ch = char::from_u32(unit as u32).unwrap_or('\u{fffd}');
            match classify_mask_key(ch) {
                MaskKey::Submit => {
                    result = Some(value.clone());
                    break;
                }
                MaskKey::Cancel => break,
                MaskKey::Backspace => {
                    if value.pop().is_some() {
                        print!("\u{8} \u{8}");
                        let _ = std::io::stdout().flush();
                    }
                }
                MaskKey::Push(c) => {
                    value.push(c);
                    print!("*");
                    let _ = std::io::stdout().flush();
                }
                MaskKey::Ignore => {}
            }
        }
        SetConsoleMode(handle, mode);
        println!();
        Some(result)
    }
}

#[cfg(windows)]
fn is_elevated() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut core::ffi::c_void;
        fn CloseHandle(h_object: *mut core::ffi::c_void) -> i32;
    }
    // OpenProcessToken/GetTokenInformation live in advapi32, which the
    // MSVC linker does not pull in by default (LNK2019 without this).
    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(
            process_handle: *mut core::ffi::c_void,
            desired_access: u32,
            token_handle: *mut *mut core::ffi::c_void,
        ) -> i32;
        fn GetTokenInformation(
            token_handle: *mut core::ffi::c_void,
            token_information_class: u32,
            token_information: *mut core::ffi::c_void,
            token_information_length: u32,
            return_length: *mut u32,
        ) -> i32;
    }
    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_ELEVATION_CLASS: u32 = 20;
    // SAFETY: standard token elevation query; handle closed before return.
    unsafe {
        let mut token: *mut core::ffi::c_void = core::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation: u32 = 0;
        let mut returned: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TOKEN_ELEVATION_CLASS,
            &mut elevation as *mut u32 as *mut core::ffi::c_void,
            4,
            &mut returned,
        ) != 0;
        CloseHandle(token);
        ok && elevation != 0
    }
}

fn find_adjacent_maytram(cli: &Cli) -> Option<PathBuf> {
    if let Some(p) = &cli.maytram_src {
        return Some(p.clone());
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let cand = parent.join("MayTram.exe");
            if cand.exists() {
                return Some(cand);
            }
        }
    }
    None
}

fn load_params(cli: &Cli) -> Result<ParamsFile, String> {
    match &cli.params_file {
        // Dry-run must not modify anything, including the params file.
        Some(path) => read_params_file(path, !cli.dry_run),
        None => Ok(ParamsFile::default()),
    }
}

fn require_elevation(cli: &Cli, action: &str) -> Result<(), i32> {
    #[cfg(windows)]
    if !cli.dry_run && !is_elevated() {
        if !cli.quiet {
            eprintln!(
                "[CẦN QUYỀN QUẢN TRỊ] {action} cần quyền quản trị viên. Hãy đóng cửa sổ này, bấm chuột phải vào CaiDat_QLPM_AI.exe và chọn 'Run as administrator' (hoặc nhấp đúp để mở cửa sổ cài đặt, chương trình sẽ tự xin quyền). Chưa có thay đổi nào được thực hiện."
            );
        }
        return Err(3);
    }
    #[cfg(not(windows))]
    let _ = (cli, action);
    Ok(())
}

/// Thử nhận khóa công khai ký cập nhật từ máy giáo viên bằng luồng mã
/// phòng (ROOMCODE-AUTO) để bộ cài quyền quản trị ghim trên máy học
/// sinh. Dùng cho cài thủ công bằng mật khẩu và sửa chữa máy chưa có
/// khóa ghim: chỉ lấy khóa công khai, bỏ qua hash mật khẩu nhận kèm
/// (mật khẩu thủ công/cũ giữ nguyên). Thất bại không chặn cài đặt —
/// máy giữ khóa ghim cũ nếu có, chưa có thì cập nhật tự động bị từ
/// chối rõ ràng cho tới lần cài/ghép nối ghim được khóa.
fn try_fetch_update_public_key(
    room_key: &str,
    preferred_addr: Option<&str>,
    quiet: bool,
) -> Option<String> {
    match diagnostics::claim_pairing_password_hash(room_key, "ROOMCODE-AUTO", preferred_addr) {
        Ok((_hash, update_public_key, _teacher_ip)) => Some(update_public_key),
        Err(e) => {
            if !quiet {
                eprintln!(
                    "Cảnh báo: chưa nhận được khóa công khai cập nhật từ máy giáo viên để ghim ({e}) Cài đặt vẫn tiếp tục; nếu máy chưa có khóa ghim cũ, cập nhật tự động sẽ bị từ chối cho tới khi thầy mở chương trình máy giáo viên rồi cài lại máy này bằng bộ cài (chọn đúng phòng/mã phòng)."
                );
            }
            None
        }
    }
}

fn run_install(cli: &Cli, dir: PathBuf) -> i32 {
    // Check elevation BEFORE prompting for secrets or consuming a params
    // file (teacher feedback: Access is denied only surfaced after typing
    // the room secret and password, leaving a half-written config).
    if let Err(code) = require_elevation(cli, "Cài đặt máy học sinh") {
        return code;
    }
    let params = match load_params(cli) {
        Ok(p) => p,
        Err(e) => {
            if !cli.quiet {
                eprintln!("Lỗi: {e}");
            }
            return 2;
        }
    };
    // Explicit CLI values win over the params file.
    // Empty strings (e.g. an unset MSI property formatted into the command
    // line) mean "not supplied".
    let non_empty = |v: Option<String>| v.filter(|s| !s.is_empty());
    let mut room = non_empty(cli.room.clone()).or(params.room);
    let mut password = non_empty(cli.password.clone()).or(params.password);
    let mut pairing_code = non_empty(cli.pairing_code.clone()).or(params.pairing_code);
    let room_name = non_empty(cli.room_name.clone()).or(params.room_name);
    let server = non_empty(cli.server.clone()).or(params.server);
    // Khi thầy truyền tên phòng + mã phòng (cách ghép nối/GUI), khóa
    // phòng nội bộ được dẫn xuất tại chỗ; khi truyền thẳng secret 64 hex
    // hoặc secret >= 24 ký tự kiểu cũ thì giữ nguyên như trước. GUI đã
    // dẫn xuất sẵn nên không truyền room_name qua đường này.
    if let (Some(name), Some(code)) = (&room_name, &room) {
        room = Some(diagnostics::room_key_from_input(name, code));
    }

    // Interactive fallback: ask instead of failing when a teacher runs the
    // installer by hand without parameters and there is no existing config
    // to repair. Silent/MSI runs never prompt.
    if room.is_none()
        && password.is_none()
        && pairing_code.is_none()
        && !cli.quiet
        && is_interactive()
    {
        if provisioning::read_existing_install(&dir).is_none() {
            room = prompt(
                "Secret phòng (ROOM, >= 24 ký tự, lấy từ server giáo viên): ",
                false,
            )
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string());
            if room.is_some() {
                password =
                    prompt("Mật khẩu giáo viên (>= 10 ký tự): ", true).filter(|s| !s.is_empty());
            }
        }
    }

    let make_spec = |room_key: String,
                     teacher_password: String,
                     teacher_ip: String,
                     update_public_key: Option<String>| {
        StudentInstallSpec {
            install_dir: dir.clone(),
            room_key,
            server_ip: server.clone().unwrap_or_else(|| "AUTO".to_string()),
            last_teacher_ip: if !teacher_ip.is_empty() {
                teacher_ip
            } else {
                cli.last_teacher_ip.clone().unwrap_or_else(|| {
                    // A fixed --server is also the best fallback address.
                    server
                        .clone()
                        .filter(|v| !v.eq_ignore_ascii_case("AUTO"))
                        .unwrap_or_default()
                })
            },
            teacher_password,
            enable_remote_power_wol: true,
            update_public_key,
        }
    };
    let preferred_teacher_addr = cli
        .pairing_teacher_addr
        .clone()
        .or_else(|| server.clone().filter(|v| !v.eq_ignore_ascii_case("AUTO")));

    // Cài mới chỉ với tên phòng + mã phòng 4 ký tự: tự nhận bản băm
    // mật khẩu giáo viên, không cần mã ghép nối hay gõ mật khẩu.
    if room.is_some() && password.is_none() && pairing_code.is_none() {
        pairing_code = Some("ROOMCODE-AUTO".to_string());
    }
    let (spec, plan) = match (room, password, pairing_code) {
        (Some(room_key), None, Some(pairing_code)) => {
            // Ghép nối: nhận hash mật khẩu giáo viên từ máy giáo viên,
            // bộ cài không biết mật khẩu gốc. Dry-run tuyệt đối không
            // gửi claim để không tiêu thụ mã một lần.
            if cli.dry_run {
                let spec = make_spec(room_key, String::new(), String::new(), None);
                // Hash mẫu đúng định dạng chỉ để dựng kế hoạch dry-run;
                // không ghi đĩa, không phải hash thật.
                let sample_hash = format!(
                    "qlpm3$pbkdf2-hmac-sha256$600000${}${}",
                    "00".repeat(16),
                    "11".repeat(32)
                );
                match build_provisioning_plan_with_password_hash(&spec, &sample_hash) {
                    Ok(plan) => {
                        if !cli.quiet {
                            println!("[Dry-run] Ghép nối: chưa gửi mã ghép nối, mã vẫn còn nguyên. Khi cài thật, bộ cài nhận hash mật khẩu giáo viên và khóa công khai cập nhật đã niêm phong từ máy giáo viên rồi ghim khóa trên máy học sinh.");
                        }
                        (spec, plan)
                    }
                    Err(e) => {
                        if !cli.quiet {
                            eprintln!("Lỗi cài đặt: {e}");
                        }
                        return 2;
                    }
                }
            } else {
                let preferred_addr = preferred_teacher_addr.clone();
                if !cli.quiet {
                    println!("Đang kết nối máy giáo viên bằng mã phòng...");
                }
                match diagnostics::claim_pairing_password_hash(
                    &room_key,
                    &pairing_code,
                    preferred_addr.as_deref(),
                ) {
                    Ok((password_hash, update_public_key, teacher_ip)) => {
                        let spec =
                            make_spec(room_key, String::new(), teacher_ip, Some(update_public_key));
                        match build_provisioning_plan_with_password_hash(&spec, &password_hash) {
                            Ok(plan) => (spec, plan),
                            Err(e) => {
                                if !cli.quiet {
                                    eprintln!("Lỗi cài đặt: {e}");
                                }
                                return 2;
                            }
                        }
                    }
                    Err(e) => {
                        if !cli.quiet {
                            eprintln!("Ghép nối chưa đạt: {e}");
                        }
                        return 1;
                    }
                }
            }
        }
        (Some(room_key), Some(teacher_password), None) => {
            // Cài thủ công bằng mật khẩu vẫn ghim khóa cập nhật nếu liên
            // lạc được máy giáo viên (luồng mã phòng, chỉ lấy khóa công
            // khai). Chưa liên lạc được thì giữ khóa ghim cũ của máy
            // (nếu có); chưa có khóa nào thì cập nhật tự động bị từ
            // chối rõ ràng, không lặng lẽ coi như đã ghim.
            let update_public_key = if cli.dry_run {
                None
            } else {
                try_fetch_update_public_key(&room_key, preferred_teacher_addr.as_deref(), cli.quiet)
                    .or_else(|| {
                        provisioning::read_existing_install(&dir)
                            .and_then(|existing| existing.update_public_key)
                    })
            };
            let spec = make_spec(room_key, teacher_password, String::new(), update_public_key);
            match build_student_provisioning_plan(&spec) {
                Ok(plan) => (spec, plan),
                Err(e) => {
                    if !cli.quiet {
                        eprintln!("Lỗi cài đặt: {e}");
                    }
                    return 2;
                }
            }
        }
        (None, None, None) => {
            // Repair/upgrade: keep existing secret + password hash, apply a
            // new SERVER only when one was supplied.
            if !cli.quiet {
                println!(
                    "Máy này đã có cấu hình QLPM-AI: đang sửa chữa/nâng cấp, GIỮ NGUYÊN mã bí mật phòng và mật khẩu giáo viên cũ (không hỏi lại). Muốn đặt lại mật khẩu, hãy đặt mật khẩu mới trên máy giáo viên rồi ghép nối/cài lại bằng mã ghép nối, hoặc nhập mật khẩu thủ công trong cửa sổ cài đặt."
                );
            }
            match build_reprovision_plan(&dir, server.as_deref(), true) {
                Ok((mut spec, plan)) => {
                    // Máy cài từ bản cũ chưa có khóa ghim: lần chạy bộ
                    // cài quyền quản trị này là lần cài thủ công cuối để
                    // ghim khóa qua luồng mã phòng. Đã có khóa ghim thì
                    // giữ nguyên, sửa chữa không tự đổi khóa tin cậy.
                    if spec.update_public_key.is_none() && !cli.dry_run {
                        spec.update_public_key = try_fetch_update_public_key(
                            &spec.room_key.clone(),
                            preferred_teacher_addr.as_deref(),
                            cli.quiet,
                        );
                    }
                    (spec, plan)
                }
                Err(e) => {
                    if !cli.quiet {
                        eprintln!("Lỗi cài đặt: {e}");
                    }
                    return 2;
                }
            }
        }
        (Some(_), Some(_), Some(_)) => {
            if !cli.quiet {
                eprintln!(
                    "Lỗi cài đặt: chỉ chọn một cách — mã ghép nối (--pairing-code) hoặc mật khẩu thủ công (--password), không truyền cả hai."
                );
            }
            return 2;
        }
        _ => {
            if !cli.quiet {
                eprintln!(
                    "Lỗi cài đặt: cài mới cần ROOM kèm mã ghép nối (--pairing-code) hoặc PASSWORD thủ công; sửa chữa giữ nguyên cấu hình cũ thì không truyền cả ba."
                );
            }
            return 2;
        }
    };

    if cli.dry_run {
        if !cli.quiet {
            for line in dry_run_install_report(&spec, &plan) {
                println!("{line}");
            }
            match find_adjacent_maytram(cli) {
                Some(src) if src.exists() => {
                    println!("MayTram.exe nguồn: {}", src.display());
                }
                _ => println!(
                    "Cảnh báo: chưa thấy MayTram.exe nguồn cạnh bộ cài; khi cài thật sẽ báo lỗi nếu thư mục đích cũng chưa có MayTram.exe."
                ),
            }
        }
        return 0;
    }

    let _mutex = match acquire_installer_mutex() {
        Ok(m) => m,
        Err(e) => {
            if !cli.quiet {
                eprintln!("Lỗi cài đặt: {e}");
            }
            return 1;
        }
    };
    let source = find_adjacent_maytram(cli);
    let install_started_at = qlpm_common::agent_status::now_secs().saturating_sub(1);
    match execute_setup_plan(&spec, &plan, source.as_deref(), true) {
        Ok(logs) => {
            if !cli.quiet {
                println!(
                    "[QLPM-AI v{} Installer] Hoàn tất cài đặt máy học sinh:",
                    env!("CARGO_PKG_VERSION")
                );
                for line in logs {
                    println!("  - {line}");
                }
            }
            if cli.start_now {
                match ensure_agent_connected(&dir, install_started_at) {
                    Ok(_st) => {
                        if !cli.quiet {
                            println!("  - Chương trình máy học sinh đã kết nối tới máy giáo viên.");
                        }
                    }
                    Err(e) => {
                        if !cli.quiet {
                            eprintln!("Cài đặt chưa hoàn tất. {e}");
                        }
                        return 1;
                    }
                }
            }
            0
        }
        Err(e) => {
            if !cli.quiet {
                eprintln!("Lỗi cài đặt: {e}");
            }
            1
        }
    }
}

fn run_uninstall(cli: &Cli, dir: PathBuf) -> i32 {
    if let Err(code) = require_elevation(cli, "Gỡ cài đặt máy học sinh") {
        return code;
    }
    let params = match load_params(cli) {
        Ok(p) => p,
        Err(e) => {
            if !cli.quiet {
                eprintln!("Lỗi: {e}");
            }
            return 2;
        }
    };
    let purge_archive = cli.purge_archive || params.purge_archive;
    let plan = match build_uninstall_plan(&dir, purge_archive) {
        Ok(plan) => plan,
        Err(e) => {
            if !cli.quiet {
                eprintln!("Lỗi gỡ cài đặt: {e}");
            }
            return 2;
        }
    };

    if cli.admin_force_uninstall {
        #[cfg(windows)]
        if !is_elevated() {
            if !cli.quiet {
                eprintln!(
                    "[TỪ CHỐI GỠ CÀI ĐẶT] --admin-force-uninstall chỉ dùng khi chạy bằng quyền quản trị viên (Run as administrator)."
                );
            }
            return 3;
        }
        if !cli.quiet {
            println!("Gỡ cài đặt theo cờ quản trị viên tường minh (không xác thực mật khẩu).");
        }
    } else {
        let mut password = cli
            .password
            .clone()
            .filter(|s| !s.is_empty())
            .or(params.password);
        if password.is_none() && !cli.quiet && is_interactive() {
            password = prompt("Nhập mật khẩu giáo viên để gỡ cài đặt: ", true);
        }
        let cfg_path = dir.join(provisioning::CONFIG_FILE_NAME);
        if let Err(e) = verify_uninstall_request(&cfg_path, password.as_deref().unwrap_or("")) {
            if !cli.quiet {
                eprintln!("[TỪ CHỐI GỠ CÀI ĐẶT] {e}");
            }
            return 3;
        }
    }

    if cli.dry_run {
        if !cli.quiet {
            println!("[Dry-run] Xác thực mật khẩu thành công (chỉ đọc, không sửa gì).");
            for line in dry_run_uninstall_report(&plan) {
                println!("{line}");
            }
        }
        return 0;
    }

    let _mutex = match acquire_installer_mutex() {
        Ok(m) => m,
        Err(e) => {
            if !cli.quiet {
                eprintln!("Lỗi gỡ cài đặt: {e}");
            }
            return 1;
        }
    };
    match execute_uninstall_plan(&dir, &plan, true) {
        Ok(logs) => {
            if !cli.quiet {
                println!(
                    "[QLPM-AI v{} Installer] Đã gỡ cài đặt & hoàn nguyên:",
                    env!("CARGO_PKG_VERSION")
                );
                for line in logs {
                    println!("  - {line}");
                }
                println!(
                    "Lưu ý: nếu máy được cài bằng .msi, hãy gỡ nốt bản ghi MSI bằng lệnh quản trị: msiexec /x QLPM-AI-Student-v{}.msi /qn QLPM_ADMIN_FORCE_UNINSTALL=1 (hoặc gỡ trực tiếp bằng msiexec kèm PASSWORD/PARAMSFILE ngay từ đầu).",
                    env!("CARGO_PKG_VERSION")
                );
            }
            0
        }
        Err(e) => {
            if !cli.quiet {
                eprintln!("Lỗi gỡ cài đặt: {e}");
            }
            1
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cli = match parse_cli(&args) {
        Ok(cli) => cli,
        Err(e) => {
            eprintln!("Lỗi: {e}");
            std::process::exit(2);
        }
    };
    let dir = cli
        .dir
        .as_ref()
        .map(|p| normalize_dir(&p.to_string_lossy()))
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData\QLPM-AI"));

    // Double-click (no arguments) or explicit --gui: click-only window.
    // CLI modes below remain for bulk/MSI deployment.
    let code = if cli.apply_update {
        match updater::apply_student_update(&dir) {
            Ok(msg) => {
                println!("{msg}");
                0
            }
            Err(e) => {
                eprintln!("Cập nhật máy học sinh lỗi: {e}");
                1
            }
        }
    } else if cli.check_connection {
        let name = cli
            .room_name
            .clone()
            .unwrap_or_else(|| "Phòng Tin học".to_string());
        let code_input = cli.room.clone().unwrap_or_default();
        let (ok, lines) = diagnostics::check_connection(&name, &code_input);
        for line in lines {
            println!("{line}");
        }
        if ok {
            0
        } else {
            1
        }
    } else if cli.gui || (!cli.install && !cli.uninstall && args.len() <= 1) {
        gui::run_gui(dir)
    } else if cli.install {
        run_install(&cli, dir)
    } else if cli.uninstall {
        run_uninstall(&cli, dir)
    } else {
        print_help();
        0
    };
    std::process::exit(code);
}

#[cfg(test)]
mod prompt_tests {
    use super::*;

    #[test]
    fn masked_prompt_key_classification() {
        assert_eq!(classify_mask_key('a'), MaskKey::Push('a'));
        assert_eq!(classify_mask_key('1'), MaskKey::Push('1'));
        assert_eq!(classify_mask_key('\r'), MaskKey::Submit);
        assert_eq!(classify_mask_key('\n'), MaskKey::Submit);
        assert_eq!(classify_mask_key('\u{8}'), MaskKey::Backspace);
        assert_eq!(classify_mask_key('\u{7f}'), MaskKey::Backspace);
        assert_eq!(classify_mask_key('\u{3}'), MaskKey::Cancel);
        assert_eq!(classify_mask_key('\u{1b}'), MaskKey::Ignore);
    }
}
