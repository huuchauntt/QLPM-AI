//! QLPM AI vNext — Student & Teacher All-in-One Installer CLI.
//! Supports:
//!   --install-student --room <room> --password <pass> [--server <ip|AUTO>] [--dir <path>]
//!   --uninstall --password <pass> [--dir <path>]

pub mod provisioning;

use provisioning::{
    build_student_provisioning_plan, verify_uninstall_request, write_student_config,
    StudentInstallSpec,
};
use std::path::PathBuf;

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.windows(2).find_map(|w| if w[0] == flag { Some(w[1].clone()) } else { None })
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = arg_value(&args, "--dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData\QLPM_vNext"));

    if args.iter().any(|a| a == "--install-student") {
        let room = arg_value(&args, "--room").unwrap_or_else(|| "phongmay".to_string());
        let server = arg_value(&args, "--server").unwrap_or_else(|| "AUTO".to_string());
        let Some(password) = arg_value(&args, "--password") else {
            eprintln!("Lỗi: Cần truyền --password <mat_khau_giao_vien> để chống học sinh gỡ cài đặt.");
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
                if let Err(e) = write_student_config(&spec, &plan) {
                    eprintln!("Lỗi ghi cấu hình: {e}");
                    std::process::exit(1);
                }
                println!("[QLPM Installer] Đã tạo cấu hình bảo vệ mật khẩu tại: {}", plan.config_path.display());
                println!("[QLPM Installer] {} bước thiết lập tự khởi động, ACL & Wake-on-LAN sẵn sàng.", plan.windows_setup_commands.len());
            }
            Err(e) => {
                eprintln!("Lỗi cài đặt: {e}");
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
                println!("[QLPM Installer] Xác thực mật khẩu giáo viên thành công. Tiến hành gỡ cài đặt & hoàn nguyên sạch...");
            }
            Err(e) => {
                eprintln!("[TỪ CHỐI GỠ CÀI ĐẶT] {e}");
                std::process::exit(3);
            }
        }
        return;
    }

    println!("QLPM AI vNext Installer (v17.0.0-alpha.1)");
    println!("Cách dùng:");
    println!("  CaiDat_QuanLiPhongMay_vNext --install-student --room phongmay --password <MK> [--server AUTO]");
    println!("  CaiDat_QuanLiPhongMay_vNext --uninstall --password <MK>");
}
