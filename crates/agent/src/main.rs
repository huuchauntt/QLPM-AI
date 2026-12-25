//! QLPM-AI v1.1 — Student Workstation Agent (`MayTram`).
//! Modes:
//!   --selftest
//!   --watchdog [--config <path>]
//!   --worker [--config <path>] [--tamper-alert <N>]
//!   --connect <ip:port> [--room <key>] [--id <id>] [--student <name>] [--mac <mac>] [--workdir <dir>] [--dry-run-os] [--live-loop] [--tamper-alert <N>]
//!   --discover [--room <key>] [--udp-port <port>] [--timeout-ms <ms>] ...

pub mod actions;
pub mod capture;
pub mod coccoc_lock;
pub mod config;
pub mod jpeg;
pub mod net_client;
pub mod safeguard;
pub mod screen_lock;
pub mod win_os;

use coccoc_lock::{apply_lock_plan, build_coccoc_lock_plan, rollback_firewall_lock};
use config::AgentConfig;
use net_client::AgentSessionOptions;
use qlpm_common::discovery::DEFAULT_UDP_DISCOVERY_PORT;
use safeguard::SafeGuardEngine;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::Duration;

fn parse_flag_value(args: &[String], flag: &str) -> Option<String> {
    args.windows(2).find_map(|w| {
        if w[0] == flag {
            Some(w[1].clone())
        } else {
            None
        }
    })
}

fn default_config_path(args: &[String]) -> PathBuf {
    if let Some(p) = parse_flag_value(args, "--config") {
        return PathBuf::from(p);
    }
    if let Ok(env_p) = std::env::var("QLPM_AGENT_CONFIG") {
        if !env_p.trim().is_empty() {
            return PathBuf::from(env_p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let cand = dir.join("agent_config.conf");
            if cand.exists() {
                return cand;
            }
        }
    }
    PathBuf::from("agent_config.conf")
}

fn load_agent_config(path: &PathBuf) -> AgentConfig {
    AgentConfig::load_from_file(path).unwrap_or(AgentConfig {
        room_key: "phongmay".to_string(),
        server_ip: "AUTO".to_string(),
        tcp_port: 45450,
        udp_port: DEFAULT_UDP_DISCOVERY_PORT,
        uninstall_password_hash: String::new(),
        watchdog_enabled: true,
        always_on_safeguard: true,
        auto_lock_on_violation: true,
        mac_address: String::new(),
    })
}

fn run_watchdog(args: &[String]) {
    win_os::hide_console_if_windows();
    let cfg_path = default_config_path(args);
    let exe_path = match std::env::current_exe() {
        Ok(p) => p,
        Err(_) => return,
    };

    let mut tamper_count: u32 = 0;
    loop {
        let mut child_cmd = Command::new(&exe_path);
        child_cmd
            .arg("--worker")
            .arg("--config")
            .arg(&cfg_path);
        if tamper_count > 0 {
            child_cmd.arg("--tamper-alert").arg(tamper_count.to_string());
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            child_cmd.creation_flags(CREATE_NO_WINDOW);
        }

        match child_cmd.status() {
            Ok(status) if status.success() => break,
            Ok(_) | Err(_) => {
                tamper_count = tamper_count.saturating_add(1);
                thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

fn run_worker(args: &[String]) {
    win_os::hide_console_if_windows();
    let cfg_path = default_config_path(args);
    let cfg = load_agent_config(&cfg_path);

    if cfg.always_on_safeguard {
        let sg = SafeGuardEngine::default();
        let baseline_plan = build_coccoc_lock_plan(&sg.blocked_domains, "192.168.1.0/24", false);
        let _ = apply_lock_plan(&baseline_plan);
    }

    let machine_id = win_os::detect_machine_id();
    let student_name = win_os::detect_student_name();
    let mac = if !cfg.mac_address.trim().is_empty()
        && !cfg.mac_address.eq_ignore_ascii_case("AUTO_DETECT")
    {
        cfg.mac_address.clone()
    } else {
        win_os::detect_mac_address()
    };

    let mut pending_tamper: u32 = parse_flag_value(args, "--tamper-alert")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);

    loop {
        let server_addr = if cfg.server_ip.trim().is_empty()
            || cfg.server_ip.trim().eq_ignore_ascii_case("AUTO")
        {
            match net_client::discover_teacher_lan(
                &cfg.room_key,
                cfg.udp_port,
                Duration::from_secs(5),
            ) {
                Ok((ip, port)) => format!("{ip}:{port}"),
                Err(_) => {
                    thread::sleep(Duration::from_secs(2));
                    continue;
                }
            }
        } else {
            format!("{}:{}", cfg.server_ip.trim(), cfg.tcp_port)
        };

        let opts = AgentSessionOptions {
            execute_os_actions: true,
            enable_background_loop: true,
            password_hash: cfg.uninstall_password_hash.clone(),
            workdir_override: None,
            initial_tamper_count: pending_tamper,
            always_on_safeguard: cfg.always_on_safeguard,
            auto_lock_on_violation: cfg.auto_lock_on_violation,
        };

        let _ = net_client::run_agent_session_with_options(
            &server_addr,
            &cfg.room_key,
            &machine_id,
            &student_name,
            &mac,
            &opts,
            None,
        );
        pending_tamper = 0;
        thread::sleep(Duration::from_secs(3));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--selftest") {
        let sg = SafeGuardEngine::default();
        let plan = build_coccoc_lock_plan(&sg.blocked_domains, "192.168.1.0/24", true);
        let msg = apply_lock_plan(&plan).unwrap_or_else(|e| e);
        let rb_msg = rollback_firewall_lock(&plan).unwrap_or_else(|e| e);
        let bmp = capture::capture_screen_thumbnail(160, 90, "Desktop sạch", false);
        let jpg = capture::capture_screen_jpeg(320, 180, "Desktop sạch", false, 60);
        println!("[QLPM-AI v1.1 · MayTram SelfTest OK]");
        println!(
            "- Always-On SafeGuard: {} từ khóa nhạy cảm, {} giả lập, {} game",
            sg.sensitive_keywords.len(),
            sg.emulator_processes.len(),
            sg.game_processes.len()
        );
        println!("- Khóa Cốc Cốc 4 lớp: {msg}");
        println!("- Hoàn nguyên Firewall: {rb_msg}");
        println!("- Chụp ảnh màn hình BMP 160x90: {} bytes", bmp.len());
        println!("- Chụp ảnh màn hình JPEG 320x180: {} bytes", jpg.len());
        println!("- Định danh tự động: ID='{}' · MAC='{}'", win_os::detect_machine_id(), win_os::detect_mac_address());
        return;
    }

    if args.iter().any(|a| a == "--watchdog") {
        run_watchdog(&args);
        return;
    }

    if args.iter().any(|a| a == "--worker") {
        run_worker(&args);
        return;
    }

    let connect_arg = parse_flag_value(&args, "--connect");
    let has_discover = args.iter().any(|a| a == "--discover");

    if connect_arg.is_some() || has_discover {
        let room = parse_flag_value(&args, "--room").unwrap_or_else(|| "phongmay".to_string());
        let id_arg = parse_flag_value(&args, "--id");
        let workdir_arg = parse_flag_value(&args, "--workdir");
        let student = parse_flag_value(&args, "--student")
            .unwrap_or_else(win_os::detect_student_name);
        let mac = parse_flag_value(&args, "--mac").unwrap_or_else(win_os::detect_mac_address);
        let max_commands =
            parse_flag_value(&args, "--max-commands").and_then(|v| v.parse::<usize>().ok());
        let dry_run_os = args.iter().any(|a| a == "--dry-run-os");
        let live_loop = args.iter().any(|a| a == "--live-loop");
        let tamper_alert = parse_flag_value(&args, "--tamper-alert")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0);

        let server_addr = if let Some(addr) = connect_arg {
            addr
        } else {
            let udp_port = parse_flag_value(&args, "--udp-port")
                .and_then(|v| v.parse::<u16>().ok())
                .unwrap_or(DEFAULT_UDP_DISCOVERY_PORT);
            let timeout_ms = parse_flag_value(&args, "--timeout-ms")
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(5000);

            match net_client::discover_teacher_lan(&room, udp_port, Duration::from_millis(timeout_ms))
            {
                Ok((ip, tcp_port)) => {
                    let discovered = format!("{ip}:{tcp_port}");
                    println!("[MayTram Discover OK] {discovered}");
                    if id_arg.is_none() && workdir_arg.is_none() {
                        return;
                    }
                    discovered
                }
                Err(err) => {
                    eprintln!("[MayTram Discover ERROR] {err}");
                    std::process::exit(1);
                }
            }
        };

        let machine_id = id_arg.unwrap_or_else(win_os::detect_machine_id);
        let cfg_path = default_config_path(&args);
        let cfg = load_agent_config(&cfg_path);

        let opts = AgentSessionOptions {
            execute_os_actions: !dry_run_os,
            enable_background_loop: live_loop,
            password_hash: cfg.uninstall_password_hash,
            workdir_override: workdir_arg.map(PathBuf::from),
            initial_tamper_count: tamper_alert,
            always_on_safeguard: cfg.always_on_safeguard,
            auto_lock_on_violation: cfg.auto_lock_on_violation,
        };

        match net_client::run_agent_session_with_options(
            &server_addr,
            &room,
            &machine_id,
            &student,
            &mac,
            &opts,
            max_commands,
        ) {
            Ok(res) => {
                println!(
                    "[MayTram Session OK] Đã xử lý {} lệnh từ {}",
                    res.commands_handled, server_addr
                );
                for line in &res.log_lines {
                    println!("  {line}");
                }
                return;
            }
            Err(err) => {
                eprintln!("[MayTram Session ERROR] {err}");
                std::process::exit(1);
            }
        }
    }

    // Default invocation (no args) behaves as background worker for easy double-click launch.
    let cfg_path = default_config_path(&args);
    let cfg = load_agent_config(&cfg_path);
    println!(
        "[QLPM-AI v1.1 · MayTram] Khởi chạy ngầm · Phòng='{}' · Máy chủ='{}' · Watchdog={} · SafeGuard={}",
        cfg.room_key, cfg.server_ip, cfg.watchdog_enabled, cfg.always_on_safeguard
    );
    if cfg.always_on_safeguard {
        let sg = SafeGuardEngine::default();
        let baseline_plan = build_coccoc_lock_plan(&sg.blocked_domains, "192.168.1.0/24", false);
        let _ = apply_lock_plan(&baseline_plan);
    }
}
