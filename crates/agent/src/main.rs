//! QLPM-AI v1.0 — Student Workstation Agent (`MayTram`).
//! Starts silently in background on Windows boot, enforces Always-On SafeGuard + Cốc Cốc 4-layer lock,
//! auto-connects to the Teacher Server on LAN, and requires the teacher password to exit or uninstall.

pub mod actions;
pub mod capture;
pub mod coccoc_lock;
pub mod config;
pub mod net_client;
pub mod safeguard;

use coccoc_lock::{apply_lock_plan, build_coccoc_lock_plan};
use config::AgentConfig;
use qlpm_common::discovery::DEFAULT_UDP_DISCOVERY_PORT;
use safeguard::SafeGuardEngine;
use std::path::PathBuf;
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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--selftest") {
        let sg = SafeGuardEngine::default();
        let plan = build_coccoc_lock_plan(&sg.blocked_domains, "192.168.1.0/24", true);
        let msg = apply_lock_plan(&plan).unwrap_or_else(|e| e);
        let thumb = capture::capture_screen_thumbnail(160, 90, "Desktop sạch", false);
        println!("[QLPM-AI v1.0 · MayTram SelfTest OK]");
        println!(
            "- Always-On SafeGuard: {} từ khóa nhạy cảm, {} giả lập, {} game",
            sg.sensitive_keywords.len(),
            sg.emulator_processes.len(),
            sg.game_processes.len()
        );
        println!("- Khóa Cốc Cốc 4 lớp: {msg}");
        println!("- Chụp ảnh màn hình BMP 160x90: {} bytes", thumb.len());
        return;
    }

    let connect_arg = parse_flag_value(&args, "--connect");
    let has_discover = args.iter().any(|a| a == "--discover");

    if connect_arg.is_some() || has_discover {
        let room = parse_flag_value(&args, "--room").unwrap_or_else(|| "phongmay".to_string());
        let id_arg = parse_flag_value(&args, "--id");
        let workdir_arg = parse_flag_value(&args, "--workdir");
        let student =
            parse_flag_value(&args, "--student").unwrap_or_else(|| "Học sinh".to_string());
        let mac = parse_flag_value(&args, "--mac")
            .unwrap_or_else(|| "00:00:00:00:00:00".to_string());
        let max_commands =
            parse_flag_value(&args, "--max-commands").and_then(|v| v.parse::<usize>().ok());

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

        let machine_id = id_arg.unwrap_or_else(|| "MAY-01".to_string());
        let workdir = workdir_arg
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("qlpm_agent_workdir"));

        match net_client::run_agent_session(
            &server_addr,
            &room,
            &machine_id,
            &student,
            &mac,
            &workdir,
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

    let cfg_path = std::env::var("QLPM_AGENT_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("agent_config.conf"));

    let cfg = AgentConfig::load_from_file(&cfg_path).unwrap_or(AgentConfig {
        room_key: "phongmay".to_string(),
        server_ip: "AUTO".to_string(),
        tcp_port: 45450,
        udp_port: DEFAULT_UDP_DISCOVERY_PORT,
        uninstall_password_hash: String::new(),
        watchdog_enabled: true,
        always_on_safeguard: true,
        auto_lock_on_violation: true,
        mac_address: String::new(),
    });

    println!(
        "[QLPM-AI v1.0 · MayTram] Khởi chạy ngầm · Phòng='{}' · Máy chủ='{}' · Watchdog={} · SafeGuard={}",
        cfg.room_key, cfg.server_ip, cfg.watchdog_enabled, cfg.always_on_safeguard
    );

    if cfg.always_on_safeguard {
        let sg = SafeGuardEngine::default();
        let baseline_plan = build_coccoc_lock_plan(&sg.blocked_domains, "192.168.1.0/24", false);
        let _ = apply_lock_plan(&baseline_plan);
    }
}
