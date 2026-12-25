//! QLPM-AI v1.1 — Teacher Server Core.
//! Hosts LAN UDP discovery beacon, manages RoomLayout & Wake-on-LAN, handles file push/collect,
//! and writes automatic daily SafetyViolation logs.

pub mod http_api;
pub mod lan_server;
pub mod room_layout;
pub mod violation_log;

use crate::http_api::start_http_bridge;
use crate::lan_server::TeacherServer;
use qlpm_common::discovery::{TeacherBeacon, DEFAULT_TCP_PORT, DEFAULT_UDP_DISCOVERY_PORT};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

const DEFAULT_HTTP_PORT: u16 = 8787;

#[derive(Debug, Clone, PartialEq, Eq)]
struct ServeConfig {
    tcp_port: u16,
    udp_port: u16,
    http_port: u16,
    room_key: String,
    data_dir: PathBuf,
    ui_html: PathBuf,
}

impl Default for ServeConfig {
    fn default() -> Self {
        Self {
            tcp_port: DEFAULT_TCP_PORT,
            udp_port: DEFAULT_UDP_DISCOVERY_PORT,
            http_port: DEFAULT_HTTP_PORT,
            room_key: "phongmay".to_string(),
            data_dir: PathBuf::from("./server_data"),
            ui_html: PathBuf::from("teacher-ui/dist/index.html"),
        }
    }
}

fn parse_serve_args(args: &[String]) -> Result<Option<ServeConfig>, String> {
    if !args.iter().any(|a| a == "--serve") {
        return Ok(None);
    }

    let mut cfg = ServeConfig::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--serve" => {
                i += 1;
            }
            "--tcp-port" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Thiếu giá trị cho --tcp-port".to_string())?;
                cfg.tcp_port = val
                    .parse::<u16>()
                    .map_err(|_| format!("Cổng --tcp-port không hợp lệ: '{val}'"))?;
                i += 2;
            }
            "--udp-port" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Thiếu giá trị cho --udp-port".to_string())?;
                cfg.udp_port = val
                    .parse::<u16>()
                    .map_err(|_| format!("Cổng --udp-port không hợp lệ: '{val}'"))?;
                i += 2;
            }
            "--http-port" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Thiếu giá trị cho --http-port".to_string())?;
                cfg.http_port = val
                    .parse::<u16>()
                    .map_err(|_| format!("Cổng --http-port không hợp lệ: '{val}'"))?;
                i += 2;
            }
            "--room" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Thiếu giá trị cho --room".to_string())?;
                if val.trim().is_empty() {
                    return Err("Mã phòng --room không được để trống".to_string());
                }
                cfg.room_key = val.clone();
                i += 2;
            }
            "--data-dir" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Thiếu giá trị cho --data-dir".to_string())?;
                cfg.data_dir = PathBuf::from(val);
                i += 2;
            }
            "--ui-html" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Thiếu giá trị cho --ui-html".to_string())?;
                cfg.ui_html = PathBuf::from(val);
                i += 2;
            }
            other => {
                return Err(format!("Tham số dòng lệnh không hợp lệ: '{other}'"));
            }
        }
    }

    Ok(Some(cfg))
}

fn print_banner() {
    let beacon = TeacherBeacon {
        room_key: "phongmay".to_string(),
        tcp_port: DEFAULT_TCP_PORT,
        teacher_label: "Phòng Tin học 01".to_string(),
    };
    println!("[QLPM-AI v1.1 — Teacher Core Server]");
    println!(
        "- LAN Discovery Beacon (UDP {DEFAULT_UDP_DISCOVERY_PORT}): {}",
        beacon.encode()
    );
    println!("- Control & Stream Port (TCP {DEFAULT_TCP_PORT}): Sẵn sàng tiếp nhận máy học sinh.");
    println!("- Tính năng lõi đã kích hoạt: JPEG/HD · Mở/Tắt App · Clear Desktop · Gửi/Thu bài · Bật(WOL)/Tắt máy · SafeGuard · Khóa Cốc Cốc 4 lớp.");
}

fn resolve_ui_html_path(requested: &PathBuf) -> PathBuf {
    if requested.exists() {
        return requested.clone();
    }
    let fallback = PathBuf::from("teacher-ui/index.html");
    if fallback.exists() {
        return fallback;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for rel in ["teacher-ui/index.html", "teacher-ui/dist/index.html"] {
                let cand = dir.join(rel);
                if cand.exists() {
                    return cand;
                }
            }
        }
    }
    requested.clone()
}

fn run_serve(cfg: ServeConfig) -> Result<(), String> {
    let server = TeacherServer::start(
        "0.0.0.0",
        cfg.tcp_port,
        cfg.udp_port,
        cfg.room_key.clone(),
        cfg.data_dir.clone(),
    )?;
    let bound_tcp = server.bound_tcp_port();
    let ui_html = resolve_ui_html_path(&cfg.ui_html);

    let http_bind = format!("127.0.0.1:{}", cfg.http_port);
    let (bound_http, http_shutdown) =
        start_http_bridge(&http_bind, server.clone(), ui_html.clone())?;

    println!("[QLPM-AI v1.1 — Teacher Core Server (--serve)]");
    println!("- Mã phòng (room_key): {}", cfg.room_key);
    println!("- LAN TCP Server     : 0.0.0.0:{bound_tcp}");
    if cfg.udp_port > 0 {
        println!("- UDP Discovery      : 255.255.255.255:{}", cfg.udp_port);
    } else {
        println!("- UDP Discovery      : Tắt (udp_port=0)");
    }
    println!("- HTTP Bridge / UI   : http://127.0.0.1:{bound_http}");
    println!("- Thư mục dữ liệu    : {}", cfg.data_dir.display());
    println!("- Giao diện HTML     : {}", ui_html.display());

    while !http_shutdown.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(250));
    }

    server.shutdown();
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse_serve_args(&args) {
        Ok(None) => print_banner(),
        Ok(Some(cfg)) => {
            if let Err(err) = run_serve(cfg) {
                eprintln!("[QLPM-AI Server Lỗi] {err}");
                std::process::exit(1);
            }
        }
        Err(err) => {
            eprintln!("[QLPM-AI Server Lỗi tham số] {err}");
            eprintln!("Cách dùng: QLPM_AI_Server --serve [--tcp-port 45450] [--udp-port 45451] [--http-port 8787] [--room phongmay] [--data-dir ./server_data]");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_serve_cli_options_and_default_banner_mode() {
        assert_eq!(parse_serve_args(&[]).unwrap(), None);

        let args: Vec<String> = [
            "--serve",
            "--tcp-port",
            "45500",
            "--udp-port",
            "45501",
            "--http-port",
            "9090",
            "--room",
            "tin7a",
            "--data-dir",
            "/tmp/qlpm_data",
        ]
        .iter()
        .map(|s| (*s).to_string())
        .collect();

        let cfg = parse_serve_args(&args).unwrap().unwrap();
        assert_eq!(cfg.tcp_port, 45500);
        assert_eq!(cfg.udp_port, 45501);
        assert_eq!(cfg.http_port, 9090);
        assert_eq!(cfg.room_key, "tin7a");
        assert_eq!(cfg.data_dir, PathBuf::from("/tmp/qlpm_data"));
    }
}
