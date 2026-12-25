//! QLPM-AI v1.1 — Student Workstation Installer CLI (supports silent install & WiX MSI CustomAction).
//! Supports:
//!   --install-student --room <room> --password <pass> [--server <ip|AUTO>] [--dir <path>] [--quiet] [--dry-run]
//!   --uninstall --password <pass> [--dir <path>] [--quiet] [--dry-run]

pub mod provisioning;

use provisioning::{
    build_student_provisioning_plan, execute_setup_plan, execute_uninstall_plan,
    verify_uninstall_request, write_student_config, StudentInstallSpec,
};
use std::path::PathBuf;

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.windows(2).find_map(|w| if w[0] == flag { Some(w[1].clone()) } else { None })
}

fn find_adjacent_maytram(args: &[String]) -> Option<PathBuf> {
    if let Some(p) = arg_value(args, "--maytram-src") {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return Some(pb);
        }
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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let quiet = args.iter().any(|a| a == "--quiet" || a == "-q");
    let dry_run = args.iter().any(|a| a == "--dry-run");
    let dir = arg_value(&args, "--dir")
        .map(|raw| {
            let mut s = raw.trim().to_string();
            while s.ends_with("\\.") || s.ends_with("/.") {
                s.truncate(s.len() - 2);
            }
            while s.len() > 3 && (s.ends_with('\\') || s.ends_with('/')) {
                s.pop();
            }
            PathBuf::from(s)
        })
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData\QLPM-AI"));

    if args.iter().any(|a| a == "--install-student") {
        let room = arg_value(&args, "--room").unwrap_or_else(|| "phongmay".to_string());
        let server = arg_value(&args, "--server").unwrap_or_else(|| "AUTO".to_string());
        let Some(password) = arg_value(&args, "--password") else {
            if !quiet {
                eprintln!("Lỗi: Cần truyền --password <mat_khau_giao_vien> để chống học sinh gỡ cài đặt.");
            }
            std::process::exit(2);
        };

        let spec = StudentInstallSpec {
            install_dir: dir,
            room_key: room,
            server_ip: server,
            teacher_password: password,
            enable_remote_power_wol: true,
        };
        match build_student_provisioning_plan(&spec) {
            Ok(plan) => {
                if dry_run {
                    if let Err(e) = write_student_config(&spec, &plan) {
                        if !quiet {
                            eprintln!("Lỗi ghi cấu hình: {e}");
                        }
                        std::process::exit(1);
                    }
                    if !quiet {
                        println!("[QLPM-AI Installer Dry-Run] Đã tạo cấu hình tại: {}", plan.config_path.display());
                        println!("[QLPM-AI Installer Dry-Run] {} bước thiết lập sẵn sàng.", plan.windows_setup_commands.len());
                    }
                    return;
                }
                let src = find_adjacent_maytram(&args);
                match execute_setup_plan(&spec, &plan, src.as_deref(), true) {
                    Ok(logs) => {
                        if !quiet {
                            println!("[QLPM-AI v1.1 Installer] Hoàn tất cài đặt máy học sinh:");
                            for line in logs {
                                println!("  - {line}");
                            }
                        }
                    }
                    Err(e) => {
                        if !quiet {
                            eprintln!("Lỗi cài đặt: {e}");
                        }
                        std::process::exit(1);
                    }
                }
            }
            Err(e) => {
                if !quiet {
                    eprintln!("Lỗi cài đặt: {e}");
                }
                std::process::exit(1);
            }
        }
        return;
    }

    if args.iter().any(|a| a == "--uninstall") {
        let password = arg_value(&args, "--password").unwrap_or_default();
        let cfg_path = dir.join("agent_config.conf");
        match verify_uninstall_request(&cfg_path, &password) {
            Ok(()) => {
                if dry_run {
                    if !quiet {
                        println!("[QLPM-AI Installer Dry-Run] Xác thực mật khẩu giáo viên thành công.");
                    }
                    return;
                }
                let spec = StudentInstallSpec {
                    install_dir: dir.clone(),
                    room_key: "uninstall".to_string(),
                    server_ip: "AUTO".to_string(),
                    teacher_password: password,
                    enable_remote_power_wol: false,
                };
                match build_student_provisioning_plan(&spec)
                    .and_then(|plan| execute_uninstall_plan(&dir, &plan, true))
                {
                    Ok(logs) => {
                        if !quiet {
                            println!("[QLPM-AI v1.1 Installer] Đã gỡ cài đặt & hoàn nguyên sạch:");
                            for line in logs {
                                println!("  - {line}");
                            }
                        }
                    }
                    Err(e) => {
                        if !quiet {
                            eprintln!("Lỗi gỡ cài đặt: {e}");
                        }
                        std::process::exit(1);
                    }
                }
            }
            Err(e) => {
                if !quiet {
                    eprintln!("[TỪ CHỐI GỠ CÀI ĐẶT] {e}");
                }
                std::process::exit(3);
            }
        }
        return;
    }

    println!("QLPM-AI Installer (v1.1)");
    println!("Cách dùng:");
    println!("  CaiDat_QLPM_AI --install-student --room phongmay --password <MK> [--server AUTO] [--dir <path>] [--quiet] [--dry-run]");
    println!("  CaiDat_QLPM_AI --uninstall --password <MK> [--dir <path>] [--quiet] [--dry-run]");
}
