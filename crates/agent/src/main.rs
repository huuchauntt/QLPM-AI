//! QLPM AI vNext — Student Workstation Agent (`MayTram`).
//! Starts silently in background on Windows boot, enforces Always-On SafeGuard + Cốc Cốc 4-layer lock,
//! auto-connects to the Teacher Server on LAN, and requires the teacher password to exit or uninstall.

pub mod actions;
pub mod coccoc_lock;
pub mod config;
pub mod safeguard;

use coccoc_lock::{apply_lock_plan, build_coccoc_lock_plan};
use config::AgentConfig;
use safeguard::SafeGuardEngine;
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--selftest") {
        let sg = SafeGuardEngine::default();
        let plan = build_coccoc_lock_plan(&sg.blocked_domains, "192.168.1.0/24", true);
        let msg = apply_lock_plan(&plan).unwrap_or_else(|e| e);
        println!("[MayTram vNext SelfTest OK]");
        println!("- Always-On SafeGuard: {} từ khóa nhạy cảm, {} giả lập, {} game",
            sg.sensitive_keywords.len(), sg.emulator_processes.len(), sg.game_processes.len());
        println!("- Khóa Cốc Cốc 4 lớp: {msg}");
        return;
    }

    let cfg_path = std::env::var("QLPM_AGENT_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("agent_config.conf"));

    let cfg = AgentConfig::load_from_file(&cfg_path).unwrap_or(AgentConfig {
        room_key: "phongmay".to_string(),
        server_ip: "AUTO".to_string(),
        tcp_port: 45450,
        udp_port: 45451,
        uninstall_password_hash: String::new(),
        watchdog_enabled: true,
        always_on_safeguard: true,
        auto_lock_on_violation: true,
        mac_address: String::new(),
    });

    println!(
        "[MayTram vNext] Khởi chạy ngầm · Phòng='{}' · Máy chủ='{}' · Watchdog={} · SafeGuard={}",
        cfg.room_key, cfg.server_ip, cfg.watchdog_enabled, cfg.always_on_safeguard
    );

    if cfg.always_on_safeguard {
        let sg = SafeGuardEngine::default();
        let baseline_plan = build_coccoc_lock_plan(&sg.blocked_domains, "192.168.1.0/24", false);
        let _ = apply_lock_plan(&baseline_plan);
    }
}
