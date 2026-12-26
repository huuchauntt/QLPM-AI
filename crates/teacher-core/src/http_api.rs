//! Zero-dependency HTTP/1.1 bridge exposing the QLPM-AI v1.1 Teacher LAN server to the Teacher UI.
//!
//! Endpoints:
//! - `GET /` -> serves the Teacher dashboard HTML file (`text/html; charset=utf-8`, 100% offline CSS)
//! - `GET /api/info` -> JSON metadata (`name`, `version`, `tcp_port`, `online_count`); never exposes the room secret
//!
//! Security: a fresh random token is generated per run and embedded into the
//! served HTML; every `/api/*` request must carry it in `X-QLPM-Token`.
//! `Host` must be `127.0.0.1:<port>`/`localhost:<port>` and `Origin`, when
//! present, must match. No CORS headers are emitted. Dangerous actions require
//! explicit `targets` (`targets=all` for the whole room).
//! - `GET /api/stations` -> JSON array of live `ConnectedStationSnapshot` (incl. `thumb_format`, `thumb_seq`)
//! - `GET /api/acks` -> JSON array of recent student `ActionAck` records (newest first)
//! - `GET /api/violations` -> JSON array of recent SafeGuard / TamperAttempt violations (newest first)
//! - `GET /api/layout` -> saved `server_data/room_layout.json` (or `{}`)
//! - `POST /api/layout` -> persist room layout JSON atomically on server
//! - `GET /api/thumb/<machine_id>` -> raw `image/jpeg` or `image/bmp` thumbnail bytes (or 404)
//! - `POST /api/action/close-all[?targets=...]` -> `TeacherPacket::CloseAllStudentApps`
//! - `POST /api/action/launch-all?program=<prog>[&maximize=true|false][&targets=...]` -> `TeacherPacket::LaunchApp`
//! - `POST /api/action/clear-desktop[?targets=...]` -> `TeacherPacket::ClearDesktop`
//! - `POST /api/action/collect[?source_dir=NopBai][&targets=...]` -> `TeacherPacket::CollectFiles`
//! - `POST /api/action/lock[?message=...][&targets=...]` -> `TeacherPacket::SetScreenLock { locked: true, .. }`
//! - `POST /api/action/unlock[?targets=...]` -> `TeacherPacket::SetScreenLock { locked: false, .. }`
//! - `POST /api/action/power?mode=shutdown|restart|cancel[&delay=10][&targets=...]` -> `TeacherPacket::Power`
//! - `POST /api/action/internet-lock?enabled=true|false[&subnet=AUTO][&targets=...]` -> `TeacherPacket::SetHardInternetLock`
//! - `POST /api/action/refresh-thumb[?targets=...]` -> `TeacherPacket::RequestThumb`
//! - `POST /api/action/stream-mode?mode=hd|thumb[&targets=...]` -> `TeacherPacket::SetStreamMode`
//! - `POST /api/action/checkin[?prompt=...][&targets=...]` -> `TeacherPacket::RequestCheckIn`
//! - `POST /api/action/wol?macs=AA:BB:CC:DD:EE:FF,...[&broadcast=255.255.255.255]` -> UDP Wake-on-LAN
//! - `POST /api/action/send-file?filename=<name>[&subdir=BaiTap][&targets=...]` (raw body) -> `TeacherPacket::PushFile`
//! - `GET /api/rooms` -> room profiles (`id`, `name`, `active` only — never the code or derived key)
//! - `POST /api/rooms` JSON `{name, code}` -> create a room profile (does not switch)
//! - `POST /api/rooms/<id>/select` -> switch the running server to that room, no restart
//! - `POST /api/rooms/<id>/edit` JSON `{name, code?}` -> edit (renaming requires re-entering the code)
//! - `POST /api/rooms/<id>/delete` JSON `{confirm:true}` -> delete (UI confirms first)

use crate::lan_server::{ConnectedStationSnapshot, TeacherServerHandle};
use crate::rooms::{RoomStore, RoomSummary};
use qlpm_common::crypto::{ct_eq, hex_encode, random_bytes};
use qlpm_common::protocol::{validate_machine_id, SafetyViolationEvent, MAX_COLLECT_BYTES};
use qlpm_common::wire::TeacherPacket;
use qlpm_common::wol;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const MAX_HTTP_HEADER_BYTES: usize = 64 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 16 * 1024 * 1024;
const MAX_HTTP_CONNECTIONS: usize = 64;
const TOKEN_PLACEHOLDER: &str = "__QLPM_TOKEN__";

/// Embed the per-run API token into the UI HTML.
///
/// Only the quoted placeholder `"__QLPM_TOKEN__"` is replaced. Replacing
/// every bare occurrence also rewrote the `window.__QLPM_TOKEN__` fallback
/// identifier into `window.<hex token>`, which is a JavaScript syntax
/// error whenever the random token starts with a digit — the whole UI
/// script died, leaving a dead "Đang kết nối Server..." page with
/// unresponsive buttons (found in real classroom testing 26/12/2026).
fn inject_api_token(html: &str, api_token: &str) -> String {
    let quoted = format!("\"{TOKEN_PLACEHOLDER}\"");
    if html.contains(&quoted) {
        html.replace(&quoted, &format!("\"{api_token}\""))
    } else if let Some(pos) = html.find("</head>") {
        let mut injected = html.to_string();
        injected.insert_str(
            pos,
            &format!("<script>window.QLPM_API_TOKEN=\"{api_token}\";</script>"),
        );
        injected
    } else {
        format!("<script>window.QLPM_API_TOKEN=\"{api_token}\";</script>{html}")
    }
}

/// Firewall status/repair callbacks supplied by the teacher binary so the
/// UI can show control-port health and offer one-click repair (UAC).
#[derive(Clone)]
pub struct FirewallHooks {
    pub status: Arc<dyn Fn() -> (String, String) + Send + Sync>,
    pub repair: Arc<dyn Fn() -> Result<String, String> + Send + Sync>,
}

/// Multi-room profile store supplied by the teacher binary. `None` when
/// the room comes from the `QLPM_ROOM_SECRET` environment override
/// (technician mode): the rooms API then reports that profiles are off.
/// `on_room_switched` lets the binary refresh the instance registry /
/// tray label with the new active room name.
#[derive(Clone)]
pub struct RoomHooks {
    pub store: Arc<Mutex<RoomStore>>,
    pub on_room_switched: Arc<dyn Fn(&str) + Send + Sync>,
}

/// Start the lightweight HTTP/1.1 bridge on `bind_addr` (supports port `0` for ephemeral test binding).
/// Returns `(bound_port, shutdown_flag)`.
pub fn start_http_bridge(
    bind_addr: &str,
    server: TeacherServerHandle,
    ui_html_path: PathBuf,
    firewall_hooks: Option<FirewallHooks>,
    room_hooks: Option<RoomHooks>,
) -> Result<(u16, Arc<AtomicBool>), String> {
    let listener = TcpListener::bind(bind_addr)
        .map_err(|e| format!("Không mở được cổng HTTP bridge '{bind_addr}': {e}"))?;
    let bound_port = listener
        .local_addr()
        .map_err(|e| format!("Không đọc được địa chỉ HTTP bridge cục bộ: {e}"))?
        .port();
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("Không đặt được nonblocking cho HTTP listener: {e}"))?;

    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_clone = Arc::clone(&shutdown);
    let next_req_id = Arc::new(AtomicU64::new(1));
    // Fresh per-run API token, embedded into the served HTML only.
    let api_token = Arc::new(hex_encode(&random_bytes(32)));
    let active_connections = Arc::new(AtomicUsize::new(0));

    thread::Builder::new()
        .name("qlpm-http-bridge".to_string())
        .spawn(move || {
            while !shutdown_clone.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _peer)) => {
                        if active_connections.fetch_add(1, Ordering::SeqCst)
                            >= MAX_HTTP_CONNECTIONS
                        {
                            active_connections.fetch_sub(1, Ordering::SeqCst);
                            let _ = stream.shutdown(std::net::Shutdown::Both);
                            continue;
                        }
                        let srv = server.clone();
                        let html_path = ui_html_path.clone();
                        let req_counter = Arc::clone(&next_req_id);
                        let token = Arc::clone(&api_token);
                        let hooks = firewall_hooks.clone();
                        let rooms = room_hooks.clone();
                        let active = Arc::clone(&active_connections);
                        let spawned = thread::Builder::new()
                            .name("qlpm-http-conn".to_string())
                            .spawn(move || {
                                handle_http_connection(
                                    stream,
                                    srv,
                                    html_path,
                                    req_counter,
                                    token,
                                    bound_port,
                                    hooks,
                                    rooms,
                                );
                                active.fetch_sub(1, Ordering::SeqCst);
                            });
                        if spawned.is_err() {
                            active_connections.fetch_sub(1, Ordering::SeqCst);
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(15));
                    }
                    Err(_) => {
                        if shutdown_clone.load(Ordering::SeqCst) {
                            break;
                        }
                        thread::sleep(Duration::from_millis(50));
                    }
                }
            }
        })
        .map_err(|e| format!("Không khởi chạy được luồng HTTP bridge: {e}"))?;

    Ok((bound_port, shutdown))
}

fn handle_http_connection(
    mut stream: TcpStream,
    server: TeacherServerHandle,
    ui_html_path: PathBuf,
    next_req_id: Arc<AtomicU64>,
    api_token: Arc<String>,
    bound_port: u16,
    firewall_hooks: Option<FirewallHooks>,
    room_hooks: Option<RoomHooks>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let (request_head, body) = match read_http_request(&mut stream) {
        Ok(req) => req,
        Err((status, message)) => {
            // Idle browser preconnect sockets time out with zero bytes
            // read; answering them surfaces a raw JSON error page in the
            // browser. Close silently instead.
            if status == "0" {
                return;
            }
            let body = format!(r#"{{"ok":false,"error":"{}"}}"#, json_escape(&message));
            let _ = write_http_response(
                &mut stream,
                status,
                "application/json; charset=utf-8",
                body.as_bytes(),
            );
            return;
        }
    };

    let first_line = request_head.lines().next().unwrap_or("");
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_target = parts.next().unwrap_or("");

    if method.is_empty() || raw_target.is_empty() {
        let _ = write_http_response(
            &mut stream,
            "400 Bad Request",
            "application/json; charset=utf-8",
            br#"{"ok":false,"error":"Malformed HTTP request"}"#,
        );
        return;
    }

    let (path, query) = match raw_target.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (raw_target, None),
    };

    // Host must be the loopback address this bridge is bound to (blocks DNS
    // rebinding); Origin, when present, must be exactly that origin.
    let allowed_hosts = [
        format!("127.0.0.1:{bound_port}"),
        format!("localhost:{bound_port}"),
    ];
    let host_ok = header_value(&request_head, "host")
        .map(|h| allowed_hosts.iter().any(|a| a.eq_ignore_ascii_case(h.trim())))
        .unwrap_or(false);
    if !host_ok {
        let _ = write_http_response(
            &mut stream,
            "403 Forbidden",
            "application/json; charset=utf-8",
            br#"{"ok":false,"error":"Host not allowed"}"#,
        );
        return;
    }
    if let Some(origin) = header_value(&request_head, "origin") {
        let origin_ok = allowed_hosts
            .iter()
            .any(|h| origin.trim().eq_ignore_ascii_case(&format!("http://{h}")));
        if !origin_ok {
            let _ = write_http_response(
                &mut stream,
                "403 Forbidden",
                "application/json; charset=utf-8",
                br#"{"ok":false,"error":"Origin not allowed"}"#,
            );
            return;
        }
    }

    // No CORS: preflight requests get no Access-Control-Allow-* headers.
    if method == "OPTIONS" {
        let _ = write_http_response(
            &mut stream,
            "405 Method Not Allowed",
            "application/json; charset=utf-8",
            br#"{"ok":false,"error":"OPTIONS not supported"}"#,
        );
        return;
    }

    // Every API call requires the per-run token embedded in the served HTML.
    if path.starts_with("/api/") {
        let token_ok = header_value(&request_head, "x-qlpm-token")
            .map(|t| ct_eq(t.trim().as_bytes(), api_token.as_bytes()))
            .unwrap_or(false);
        if !token_ok {
            let _ = write_http_response(
                &mut stream,
                "401 Unauthorized",
                "application/json; charset=utf-8",
                br#"{"ok":false,"error":"Missing or invalid X-QLPM-Token"}"#,
            );
            return;
        }
    }

    match (method, path) {
        ("GET", "/") => match fs::read(&ui_html_path) {
            Ok(bytes) => {
                let html = String::from_utf8_lossy(&bytes).into_owned();
                let html = inject_api_token(&html, &api_token);
                let _ = write_http_response(
                    &mut stream,
                    "200 OK",
                    "text/html; charset=utf-8",
                    html.as_bytes(),
                );
            }
            Err(e) => {
                let msg = format!(
                    "Không tìm thấy tệp giao diện '{}': {e}",
                    ui_html_path.display()
                );
                let _ = write_http_response(
                    &mut stream,
                    "404 Not Found",
                    "text/plain; charset=utf-8",
                    msg.as_bytes(),
                );
            }
        },
        ("GET", "/api/room-info") => {
            let json = format!(r#"{{"room_name":"{}"}}"#, json_escape(&server.room_name()));
            let _ = write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", json.as_bytes());
        }
        ("GET", "/api/info") => {
            let online_count = server.connected_stations().len();
            let (fw_state, fw_message) = firewall_hooks.as_ref()
                .map(|h| (h.status)())
                .unwrap_or_else(|| ("unknown".to_string(), "Chưa kiểm chứng được tường lửa.".to_string()));
            let exe_path = std::env::current_exe()
                .map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            let json = format!(
                r#"{{"name":"QLPM-AI","version":"{}","room_name":"{}","tcp_port":{},"online_count":{},"firewall_state":"{}","firewall_message":"{}","exe_path":"{}"}}"#,
                env!("CARGO_PKG_VERSION"),
                json_escape(&server.room_name()),
                server.bound_tcp_port(),
                online_count,
                json_escape(&fw_state),
                json_escape(&fw_message),
                json_escape(&exe_path)
            );
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
        }
        ("GET", "/api/stations") => {
            let stations = server.connected_stations();
            let json = serialize_stations_json(&stations);
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
        }
        ("GET", "/api/acks") => {
            let acks = server.recent_acks();
            let json = serialize_acks_json(&acks);
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
        }
        ("GET", "/api/connection-events") => {
            let events = server.connection_events();
            let json = serialize_connection_events_json(&events);
            let _ = write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", json.as_bytes());
        }
        ("GET", "/api/violations") => {
            let violations = server.recent_violations();
            let json = serialize_violations_json(&violations);
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
        }
        ("GET", "/api/layout") => {
            let json = server
                .load_layout_json()
                .unwrap_or_else(|| "{}".to_string());
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
        }
        ("POST", "/api/layout") => match std::str::from_utf8(&body) {
            Ok(text) => match server.save_layout_json(text) {
                Ok(()) => {
                    let _ = write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/json; charset=utf-8",
                        br#"{"ok":true}"#,
                    );
                }
                Err(err) => {
                    let msg = format!(r#"{{"ok":false,"error":"{}"}}"#, json_escape(&err));
                    let _ = write_http_response(
                        &mut stream,
                        "400 Bad Request",
                        "application/json; charset=utf-8",
                        msg.as_bytes(),
                    );
                }
            },
            Err(_) => {
                let _ = write_http_response(
                    &mut stream,
                    "400 Bad Request",
                    "application/json; charset=utf-8",
                    br#"{"ok":false,"error":"UTF-8 invalid"}"#,
                );
            }
        },
        ("GET", p) if p.starts_with("/api/thumb/") => {
            let raw_id = &p["/api/thumb/".len()..];
            let machine_id = url_decode(raw_id, false);
            match server.latest_thumb_with_format(&machine_id) {
                Some((fmt, img_bytes)) if !img_bytes.is_empty() => {
                    let content_type = if fmt.eq_ignore_ascii_case("jpeg")
                        || fmt.eq_ignore_ascii_case("jpg")
                    {
                        "image/jpeg"
                    } else {
                        "image/bmp"
                    };
                    let _ = write_http_response(&mut stream, "200 OK", content_type, &img_bytes);
                }
                _ => {
                    let _ = write_http_response(
                        &mut stream,
                        "404 Not Found",
                        "text/plain; charset=utf-8",
                        b"Thumbnail not available",
                    );
                }
            }
        }
        ("GET", "/api/rooms") => {
            respond_rooms(&mut stream, &server, &room_hooks, RoomsAction::List);
        }
        ("POST", "/api/rooms") => {
            respond_rooms(&mut stream, &server, &room_hooks, RoomsAction::Create(&body));
        }
        ("POST", p) if p.starts_with("/api/rooms/") => {
            let rest = &p["/api/rooms/".len()..];
            match rest.split_once('/') {
                Some((id, "select")) => {
                    let id = url_decode(id, false);
                    respond_rooms(&mut stream, &server, &room_hooks, RoomsAction::Select(&id));
                }
                Some((id, "edit")) => {
                    let id = url_decode(id, false);
                    respond_rooms(&mut stream, &server, &room_hooks, RoomsAction::Edit(&id, &body));
                }
                Some((id, "delete")) => {
                    let id = url_decode(id, false);
                    respond_rooms(&mut stream, &server, &room_hooks, RoomsAction::Delete(&id, &body));
                }
                _ => {
                    let _ = write_http_response(
                        &mut stream,
                        "404 Not Found",
                        "application/json; charset=utf-8",
                        br#"{"ok":false,"error":"Unknown rooms endpoint"}"#,
                    );
                }
            }
        }
        ("POST", "/api/action/firewall-repair") => {
            // May wait on a UAC prompt; runs on this connection thread.
            let (ok, message) = match firewall_hooks.as_ref() {
                Some(h) => match (h.repair)() {
                    Ok(m) => (true, m),
                    Err(e) => (false, e),
                },
                None => (false, "Bản chương trình này chưa hỗ trợ sửa tường lửa từ giao diện.".to_string()),
            };
            let (fw_state, fw_message) = firewall_hooks.as_ref()
                .map(|h| (h.status)())
                .unwrap_or_else(|| ("unknown".to_string(), String::new()));
            let json = format!(
                r#"{{"ok":{},"message":"{}","firewall_state":"{}","firewall_message":"{}"}}"#,
                ok, json_escape(&message), json_escape(&fw_state), json_escape(&fw_message)
            );
            let _ = write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", json.as_bytes());
        }
        ("POST", "/api/action/close-all") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::CloseAllStudentApps {
                request_id: req_id,
                extra_preserve: Vec::new(),
                force: true,
            };
            respond_action_result(&mut stream, req_id, dispatch_packet(&server, query, &packet));
        }
        ("POST", "/api/action/launch-all") => {
            let program = query
                .and_then(|q| query_param(q, "program"))
                .unwrap_or_default()
                .trim()
                .to_string();
            if program.is_empty() {
                let _ = write_http_response(
                    &mut stream,
                    "400 Bad Request",
                    "application/json; charset=utf-8",
                    br#"{"ok":false,"error":"Missing required query parameter: program"}"#,
                );
                return;
            }
            let maximize = query
                .and_then(|q| query_param(q, "maximize"))
                .map(|v| !matches!(v.to_ascii_lowercase().as_str(), "0" | "false" | "no"))
                .unwrap_or(true);
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::LaunchApp {
                request_id: req_id,
                program,
                args: Vec::new(),
                maximize,
            };
            respond_action_result(&mut stream, req_id, dispatch_packet(&server, query, &packet));
        }
        ("POST", "/api/action/clear-desktop") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::ClearDesktop {
                request_id: req_id,
                archive_first: true,
                preserve_shortcuts: true,
            };
            respond_action_result(&mut stream, req_id, dispatch_packet(&server, query, &packet));
        }
        ("POST", "/api/action/collect") => {
            let source_dir = query
                .and_then(|q| query_param(q, "source_dir"))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "NopBai".to_string());
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::CollectFiles {
                request_id: req_id,
                source_dir,
                max_bytes: MAX_COLLECT_BYTES,
            };
            respond_action_result(&mut stream, req_id, dispatch_packet(&server, query, &packet));
        }
        ("POST", "/api/action/lock") => {
            let message = query
                .and_then(|q| query_param(q, "message"))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Giáo viên đã khóa màn hình.".to_string());
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::SetScreenLock {
                request_id: req_id,
                locked: true,
                message,
            };
            respond_action_result(&mut stream, req_id, dispatch_packet(&server, query, &packet));
        }
        ("POST", "/api/action/unlock") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::SetScreenLock {
                request_id: req_id,
                locked: false,
                message: "Giáo viên đã mở khóa màn hình.".to_string(),
            };
            respond_action_result(&mut stream, req_id, dispatch_packet(&server, query, &packet));
        }
        ("POST", "/api/action/power") => {
            let Some(mode_str) = query
                .and_then(|q| query_param(q, "mode"))
                .map(|v| v.to_ascii_lowercase())
            else {
                let _ = write_http_response(
                    &mut stream,
                    "400 Bad Request",
                    "application/json; charset=utf-8",
                    br#"{"ok":false,"error":"Missing required query parameter: mode (shutdown, restart, or cancel)"}"#,
                );
                return;
            };
            let mode = match mode_str.as_str() {
                "shutdown" | "1" => 1u8,
                "restart" | "reboot" | "2" => 2u8,
                "cancel" | "3" => 3u8,
                _ => {
                    let _ = write_http_response(
                        &mut stream,
                        "400 Bad Request",
                        "application/json; charset=utf-8",
                        br#"{"ok":false,"error":"Invalid mode: use shutdown, restart, or cancel"}"#,
                    );
                    return;
                }
            };
            let delay_secs = query
                .and_then(|q| query_param(q, "delay"))
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(10);
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::Power {
                request_id: req_id,
                mode,
                delay_secs,
                reason: "Lệnh điều khiển nguồn từ máy giáo viên QLPM-AI".to_string(),
            };
            respond_action_result(&mut stream, req_id, dispatch_packet(&server, query, &packet));
        }
        ("POST", "/api/action/internet-lock") => {
            let enabled = match query
                .and_then(|q| query_param(q, "enabled"))
                .map(|v| v.to_ascii_lowercase())
                .as_deref()
            {
                Some("1" | "true" | "yes" | "on") => true,
                Some("0" | "false" | "no" | "off") => false,
                _ => {
                    let _ = write_http_response(
                        &mut stream,
                        "400 Bad Request",
                        "application/json; charset=utf-8",
                        br#"{"ok":false,"error":"Missing or invalid query parameter: enabled=true|false"}"#,
                    );
                    return;
                }
            };
            let subnet = query
                .and_then(|q| query_param(q, "subnet"))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "AUTO".to_string());
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::SetHardInternetLock {
                request_id: req_id,
                enabled,
                teacher_lan_subnet: subnet,
            };
            respond_action_result(&mut stream, req_id, dispatch_packet(&server, query, &packet));
        }
        ("POST", "/api/action/refresh-thumb") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::RequestThumb { request_id: req_id };
            respond_action_result(&mut stream, req_id, dispatch_packet(&server, query, &packet));
        }
        ("POST", "/api/action/stream-mode") => {
            let mode = query
                .and_then(|q| query_param(q, "mode"))
                .map(|v| v.to_ascii_lowercase())
                .unwrap_or_default();
            if mode != "hd" && mode != "thumb" {
                let _ = write_http_response(
                    &mut stream,
                    "400 Bad Request",
                    "application/json; charset=utf-8",
                    br#"{"ok":false,"error":"Missing or invalid query parameter: mode=hd|thumb"}"#,
                );
                return;
            }
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = if mode == "hd" {
                TeacherPacket::SetStreamMode {
                    request_id: req_id,
                    hd: true,
                    width: 1280,
                    height: 720,
                    interval_ms: 700,
                    quality: 72,
                }
            } else {
                TeacherPacket::SetStreamMode {
                    request_id: req_id,
                    hd: false,
                    width: 320,
                    height: 180,
                    interval_ms: 2500,
                    quality: 60,
                }
            };
            respond_action_result(&mut stream, req_id, dispatch_packet(&server, query, &packet));
        }
        ("POST", "/api/action/checkin") => {
            let prompt = query
                .and_then(|q| query_param(q, "prompt"))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "Vui lòng nhập Họ và tên + Lớp của em:".to_string());
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::RequestCheckIn {
                request_id: req_id,
                prompt,
            };
            respond_action_result(&mut stream, req_id, dispatch_packet(&server, query, &packet));
        }
        ("POST", "/api/action/wol") => {
            let macs_raw = query
                .and_then(|q| query_param(q, "macs"))
                .unwrap_or_default();
            let broadcast = query
                .and_then(|q| query_param(q, "broadcast"))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "255.255.255.255".to_string());
            let macs: Vec<&str> = macs_raw
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            if macs.is_empty() {
                let _ = write_http_response(
                    &mut stream,
                    "400 Bad Request",
                    "application/json; charset=utf-8",
                    br#"{"ok":false,"error":"Missing required query parameter: macs"}"#,
                );
                return;
            }
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let mut sent = 0usize;
            let mut errors = Vec::new();
            for mac in macs {
                match wol::send_magic_packet(mac, &broadcast) {
                    Ok(_) => sent += 1,
                    Err(err) => errors.push(format!("{mac}: {err}")),
                }
            }
            let res = if sent == 0 && !errors.is_empty() {
                Err(ActionError::server_error(errors.join("; ")))
            } else {
                Ok(sent)
            };
            respond_action_result(&mut stream, req_id, res);
        }
        ("POST", "/api/action/send-file") => {
            let filename = query
                .and_then(|q| query_param(q, "filename"))
                .unwrap_or_default()
                .trim()
                .to_string();
            if filename.is_empty() {
                let _ = write_http_response(
                    &mut stream,
                    "400 Bad Request",
                    "application/json; charset=utf-8",
                    br#"{"ok":false,"error":"Missing required query parameter: filename"}"#,
                );
                return;
            }
            let dest_subdir = query
                .and_then(|q| query_param(q, "subdir"))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "BaiTap".to_string());
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::PushFile {
                request_id: req_id,
                dest_subdir,
                filename,
                data: body,
            };
            respond_action_result(&mut stream, req_id, dispatch_packet(&server, query, &packet));
        }
        _ => {
            let _ = write_http_response(
                &mut stream,
                "404 Not Found",
                "application/json; charset=utf-8",
                br#"{"ok":false,"error":"Route not found"}"#,
            );
        }
    }
}

/// Action dispatch error carrying the HTTP status to return.
struct ActionError {
    status: &'static str,
    message: String,
}

impl ActionError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: "400 Bad Request",
            message: message.into(),
        }
    }
    fn server_error(message: impl Into<String>) -> Self {
        Self {
            status: "500 Internal Server Error",
            message: message.into(),
        }
    }
}

fn dispatch_packet(
    server: &TeacherServerHandle,
    query: Option<&str>,
    packet: &TeacherPacket,
) -> Result<usize, ActionError> {
    // Targets are mandatory and explicit: only `targets=all` means the whole
    // room. Missing/empty targets are a client error, never "everyone".
    let raw_targets = query.and_then(|q| query_param(q, "targets").or_else(|| query_param(q, "target")));
    let Some(raw_targets) = raw_targets else {
        return Err(ActionError::bad_request(
            "Missing required query parameter: targets (use targets=all for the whole room)",
        ));
    };
    let targets: Vec<String> = raw_targets
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect();
    if targets.is_empty() {
        return Err(ActionError::bad_request(
            "Empty targets: use targets=all for the whole room or list machine ids",
        ));
    }
    if targets.len() == 1 && targets[0].eq_ignore_ascii_case("all") {
        return server.send_to_all(packet).map_err(ActionError::server_error);
    }
    if targets.iter().any(|t| t.eq_ignore_ascii_case("all")) {
        return Err(ActionError::bad_request(
            "targets=all must not be combined with machine ids",
        ));
    }
    if let Some(invalid) = targets.iter().find(|t| !validate_machine_id(t)) {
        return Err(ActionError::bad_request(format!(
            "Invalid machine_id in targets: {invalid}"
        )));
    }

    let mut sent = 0usize;
    let mut errors = Vec::new();
    for id in targets {
        match server.send_to_station(&id, packet) {
            Ok(()) => sent += 1,
            Err(err) => errors.push(format!("{id}: {err}")),
        }
    }
    if sent == 0 && !errors.is_empty() {
        Err(ActionError::server_error(errors.join("; ")))
    } else {
        Ok(sent)
    }
}

fn respond_action_result(
    stream: &mut TcpStream,
    req_id: u64,
    res: Result<usize, ActionError>,
) {
    match res {
        Ok(sent) => {
            let body = format!(r#"{{"ok":true,"request_id":{req_id},"sent":{sent}}}"#);
            let _ = write_http_response(
                stream,
                "200 OK",
                "application/json; charset=utf-8",
                body.as_bytes(),
            );
        }
        Err(err) => {
            let body = format!(
                r#"{{"ok":false,"request_id":{req_id},"error":"{}"}}"#,
                json_escape(&err.message)
            );
            let _ = write_http_response(
                stream,
                err.status,
                "application/json; charset=utf-8",
                body.as_bytes(),
            );
        }
    }
}

// --- Multi-room profiles -------------------------------------------------
// Every route here sits behind the same per-run X-QLPM-Token check as the
// rest of /api/*. Responses carry id/name/active only: the room code and
// the derived key are never returned, and request bodies (which contain
// the code on create/edit) are never logged.

enum RoomsAction<'a> {
    List,
    Create(&'a [u8]),
    Select(&'a str),
    Edit(&'a str, &'a [u8]),
    Delete(&'a str, &'a [u8]),
}

fn rooms_json(summaries: &[RoomSummary], active_id: &str) -> String {
    let items: Vec<String> = summaries
        .iter()
        .map(|r| {
            format!(
                r#"{{"id":"{}","name":"{}","active":{}}}"#,
                json_escape(&r.id),
                json_escape(&r.name),
                r.active
            )
        })
        .collect();
    format!(
        r#"{{"ok":true,"active_id":"{}","rooms":[{}]}}"#,
        json_escape(active_id),
        items.join(",")
    )
}

fn respond_rooms_error(stream: &mut TcpStream, status: &str, message: &str) {
    let body = format!(r#"{{"ok":false,"error":"{}"}}"#, json_escape(message));
    let _ = write_http_response(stream, status, "application/json; charset=utf-8", body.as_bytes());
}

fn respond_rooms(
    stream: &mut TcpStream,
    server: &TeacherServerHandle,
    room_hooks: &Option<RoomHooks>,
    action: RoomsAction<'_>,
) {
    let Some(hooks) = room_hooks else {
        respond_rooms_error(
            stream,
            "409 Conflict",
            "Máy giáo viên đang chạy với mã phòng từ biến môi trường QLPM_ROOM_SECRET nên hồ sơ nhiều phòng tạm tắt. Thầy bỏ biến môi trường đó rồi mở lại chương trình để dùng nhiều phòng.",
        );
        return;
    };
    // The store lock is held across persist + server switch so two UI
    // tabs cannot interleave a select/edit/delete halfway.
    let mut store = hooks.store.lock().unwrap_or_else(|e| e.into_inner());
    let mut disconnected: Option<usize> = None;
    let mut message = String::new();

    let result: Result<(), String> = (|| {
        match action {
            RoomsAction::List => Ok(()),
            RoomsAction::Create(body) => {
                let fields = parse_flat_json(body)?;
                let name = fields.get("name").cloned().unwrap_or_default();
                let code = fields.get("code").cloned().unwrap_or_default();
                if code.is_empty() {
                    return Err("Thầy nhập mã phòng cho phòng mới giúp em (ít nhất 8 ký tự, không khoảng trắng).".to_string());
                }
                let created = store.create(&name, &code)?;
                message = format!(
                    "Đã tạo phòng '{}'. Thầy bấm vào tên phòng trong danh sách để chuyển sang phòng đó.",
                    created.name
                );
                Ok(())
            }
            RoomsAction::Select(id) => {
                let profile = store.select(id)?;
                disconnected = Some(server.switch_room(&profile.name, &profile.derived_key)?);
                (hooks.on_room_switched)(&profile.name);
                message = format!(
                    "Đã chuyển sang phòng '{}' (không cần khởi động lại). Máy học sinh của phòng này sẽ tự dò và kết nối; máy của phòng cũ đã ngắt.",
                    profile.name
                );
                Ok(())
            }
            RoomsAction::Edit(id, body) => {
                let fields = parse_flat_json(body)?;
                let name = fields.get("name").cloned().unwrap_or_default();
                let code = fields.get("code").map(|c| c.as_str());
                let (summary, active_changed) = store.edit(id, &name, code)?;
                if active_changed {
                    let profile = store.active().cloned().ok_or("Không còn phòng đang chọn.")?;
                    disconnected = Some(server.switch_room(&profile.name, &profile.derived_key)?);
                    (hooks.on_room_switched)(&profile.name);
                    message = format!(
                        "Đã sửa phòng đang dùng thành '{}' và áp dụng ngay (không cần khởi động lại). Máy học sinh cần chọn đúng tên phòng này và nhập mã phòng mới nếu thầy vừa đổi mã.",
                        summary.name
                    );
                } else {
                    message = format!("Đã sửa phòng '{}'.", summary.name);
                }
                Ok(())
            }
            RoomsAction::Delete(id, body) => {
                let fields = parse_flat_json(body)?;
                if fields.get("confirm").map(|v| v.as_str()) != Some("true") {
                    return Err("Chưa xác nhận xóa phòng.".to_string());
                }
                let deleted_name = store
                    .summaries()
                    .into_iter()
                    .find(|r| r.id == id)
                    .map(|r| r.name)
                    .unwrap_or_default();
                if let Some(new_active) = store.delete(id)? {
                    disconnected = Some(server.switch_room(&new_active.name, &new_active.derived_key)?);
                    (hooks.on_room_switched)(&new_active.name);
                    message = format!(
                        "Đã xóa phòng '{deleted_name}' và chuyển sang phòng '{}'.",
                        new_active.name
                    );
                } else {
                    message = format!("Đã xóa phòng '{deleted_name}'.");
                }
                Ok(())
            }
        }
    })();

    match result {
        Ok(()) => {
            let mut json = rooms_json(&store.summaries(), store.active_id());
            // Splice message/disconnected before the closing brace.
            json.pop();
            if !message.is_empty() {
                json.push_str(&format!(r#","message":"{}""#, json_escape(&message)));
            }
            if let Some(n) = disconnected {
                json.push_str(&format!(r#","disconnected":{n}"#));
            }
            json.push('}');
            let _ = write_http_response(stream, "200 OK", "application/json; charset=utf-8", json.as_bytes());
        }
        Err(err) => respond_rooms_error(stream, "400 Bad Request", &err),
    }
}

/// Minimal parser for the flat JSON objects the rooms UI sends:
/// `{"name":"...","code":"...","confirm":true}`. String values are
/// unescaped (including \uXXXX surrogate pairs); booleans/numbers/null
/// are kept as their literal text. Anything nested is rejected rather
/// than guessed at. Zero-dependency, like the rest of the bridge.
fn parse_flat_json(body: &[u8]) -> Result<std::collections::BTreeMap<String, String>, String> {
    let text = std::str::from_utf8(body)
        .map_err(|_| "Dữ liệu gửi lên không phải UTF-8 hợp lệ.".to_string())?;
    let chars: Vec<char> = text.chars().collect();
    let mut pos = 0usize;
    let err = || "Dữ liệu phòng gửi lên không hợp lệ.".to_string();
    let skip_ws = |pos: &mut usize| {
        while *pos < chars.len() && chars[*pos].is_whitespace() {
            *pos += 1;
        }
    };
    fn parse_string(chars: &[char], pos: &mut usize) -> Result<String, String> {
        let err = || "Dữ liệu phòng gửi lên không hợp lệ.".to_string();
        if chars.get(*pos) != Some(&'"') {
            return Err(err());
        }
        *pos += 1;
        let mut out = String::new();
        loop {
            let c = *chars.get(*pos).ok_or_else(err)?;
            *pos += 1;
            match c {
                '"' => return Ok(out),
                '\\' => {
                    let esc = *chars.get(*pos).ok_or_else(err)?;
                    *pos += 1;
                    match esc {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{0008}'),
                        'f' => out.push('\u{000C}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let hex = |chars: &[char], pos: &mut usize| -> Result<u32, String> {
                                let mut v = 0u32;
                                for _ in 0..4 {
                                    let d = chars
                                        .get(*pos)
                                        .and_then(|c| c.to_digit(16))
                                        .ok_or_else(err)?;
                                    v = v * 16 + d;
                                    *pos += 1;
                                }
                                Ok(v)
                            };
                            let mut unit = hex(chars, pos)?;
                            if (0xD800..0xDC00).contains(&unit)
                                && chars.get(*pos) == Some(&'\\')
                                && chars.get(*pos + 1) == Some(&'u')
                            {
                                *pos += 2;
                                let low = hex(chars, pos)?;
                                if (0xDC00..0xE000).contains(&low) {
                                    unit = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
                                } else {
                                    return Err(err());
                                }
                            }
                            out.push(char::from_u32(unit).ok_or_else(err)?);
                        }
                        _ => return Err(err()),
                    }
                }
                c if (c as u32) < 0x20 => return Err(err()),
                c => out.push(c),
            }
        }
    }

    skip_ws(&mut pos);
    if chars.get(pos) != Some(&'{') {
        return Err(err());
    }
    pos += 1;
    let mut fields = std::collections::BTreeMap::new();
    skip_ws(&mut pos);
    if chars.get(pos) == Some(&'}') {
        pos += 1;
        skip_ws(&mut pos);
        if pos != chars.len() {
            return Err(err());
        }
        return Ok(fields);
    }
    loop {
        skip_ws(&mut pos);
        let key = parse_string(&chars, &mut pos)?;
        skip_ws(&mut pos);
        if chars.get(pos) != Some(&':') {
            return Err(err());
        }
        pos += 1;
        skip_ws(&mut pos);
        let value = if chars.get(pos) == Some(&'"') {
            parse_string(&chars, &mut pos)?
        } else {
            // Literal: true / false / null / number.
            let start = pos;
            while pos < chars.len()
                && (chars[pos].is_ascii_alphanumeric() || matches!(chars[pos], '-' | '+' | '.'))
            {
                pos += 1;
            }
            if start == pos {
                return Err(err());
            }
            let literal: String = chars[start..pos].iter().collect();
            if !matches!(literal.as_str(), "true" | "false" | "null")
                && literal.parse::<f64>().is_err()
            {
                return Err(err());
            }
            literal
        };
        fields.insert(key, value);
        skip_ws(&mut pos);
        match chars.get(pos) {
            Some(',') => pos += 1,
            Some('}') => {
                pos += 1;
                break;
            }
            _ => return Err(err()),
        }
    }
    skip_ws(&mut pos);
    if pos != chars.len() {
        return Err(err());
    }
    Ok(fields)
}

fn header_value<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    for line in head.lines().skip(1) {
        if let Some((key, val)) = line.split_once(':') {
            if key.trim().eq_ignore_ascii_case(name) {
                return Some(val.trim());
            }
        }
    }
    None
}

fn read_http_request(
    stream: &mut TcpStream,
) -> Result<(String, Vec<u8>), (&'static str, String)> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 4096];
    let mut header_end: Option<(usize, usize)> = None;

    loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = Some((pos, 4));
            break;
        }
        if let Some(pos) = buf.windows(2).position(|w| w == b"\n\n") {
            header_end = Some((pos, 2));
            break;
        }
        if buf.len() >= MAX_HTTP_HEADER_BYTES {
            return Err((
                "431 Request Header Fields Too Large",
                "HTTP header vượt quá giới hạn".to_string(),
            ));
        }
        let n = match stream.read(&mut chunk) {
            Ok(n) => n,
            Err(e) if buf.is_empty() => {
                // Nothing received (idle preconnect / peer went away):
                // signal the caller to close without a response.
                let _ = e;
                return Err(("0", String::new()));
            }
            Err(e) => {
                return Err(("400 Bad Request", format!("Lỗi đọc HTTP request: {e}")));
            }
        };
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }

    let Some((head_len, sep_len)) = header_end else {
        return Err((
            "400 Bad Request",
            "HTTP request không có phần kết thúc header".to_string(),
        ));
    };

    let head = String::from_utf8_lossy(&buf[..head_len]).into_owned();
    if header_value(&head, "transfer-encoding").is_some() {
        return Err((
            "400 Bad Request",
            "Transfer-Encoding (chunked) không được hỗ trợ; hãy gửi Content-Length".to_string(),
        ));
    }
    let content_length = parse_content_length(&head);
    if content_length > MAX_HTTP_BODY_BYTES {
        return Err((
            "413 Payload Too Large",
            format!("Body vượt quá giới hạn {MAX_HTTP_BODY_BYTES} bytes"),
        ));
    }
    let mut body = buf[head_len + sep_len..].to_vec();

    while body.len() < content_length {
        let remaining = content_length - body.len();
        let to_read = remaining.min(chunk.len());
        let n = stream
            .read(&mut chunk[..to_read])
            .map_err(|e| ("400 Bad Request", format!("Lỗi đọc HTTP body: {e}")))?;
        if n == 0 {
            return Err((
                "400 Bad Request",
                "HTTP body bị cắt cụt (client ngắt giữa chừng)".to_string(),
            ));
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);

    Ok((head, body))
}

fn parse_content_length(head: &str) -> usize {
    for line in head.lines().skip(1) {
        if let Some((name, val)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                if let Ok(len) = val.trim().parse::<usize>() {
                    return len;
                }
            }
        }
    }
    0
}

fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> io::Result<()> {
    // No Access-Control-Allow-* headers: cross-origin pages must not be able
    // to call this bridge. CSP keeps the inline-script UI working while
    // blocking objects, base-uri hijacking and framing.
    let header = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Content-Security-Policy: default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'\r\n\
         X-Content-Type-Options: nosniff\r\n\
         X-Frame-Options: DENY\r\n\
         Referrer-Policy: no-referrer\r\n\
         Connection: close\r\n\
         \r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    if !body.is_empty() {
        stream.write_all(body)?;
    }
    stream.flush()
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if url_decode(k, true) == key {
                return Some(url_decode(v, true));
            }
        }
    }
    None
}

fn url_decode(input: &str, plus_as_space: bool) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        if plus_as_space && bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

fn serialize_string_array(items: &[String]) -> String {
    let mut out = String::from("[");
    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push('"');
        out.push_str(&json_escape(item));
        out.push('"');
    }
    out.push(']');
    out
}

pub fn serialize_acks_json(acks: &[(String, u64, bool, String)]) -> String {
    let mut out = String::from("[");
    for (idx, (machine_id, req_id, ok, summary)) in acks.iter().rev().take(40).enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            r#"{{"machine_id":"{}","request_id":{req_id},"ok":{ok},"summary":"{}"}}"#,
            json_escape(machine_id),
            json_escape(summary),
        ));
    }
    out.push(']');
    out
}

pub fn serialize_connection_events_json(events: &[crate::lan_server::ConnectionEvent]) -> String {
    let mut out = String::from("[");
    for (idx, ev) in events.iter().rev().take(50).enumerate() {
        if idx > 0 { out.push(','); }
        out.push_str(&format!(
            r#"{{"id":{},"peer_addr":"{}","machine_id":"{}","accepted":{},"kind":"{}","reason":"{}"}}"#,
            ev.id, json_escape(&ev.peer_addr), json_escape(&ev.machine_id), ev.accepted, json_escape(&ev.kind), json_escape(&ev.reason),
        ));
    }
    out.push(']');
    out
}

pub fn serialize_violations_json(violations: &[SafetyViolationEvent]) -> String {
    let mut out = String::from("[");
    for (idx, ev) in violations.iter().rev().take(50).enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            r#"{{"timestamp_iso":"{}","machine_id":"{}","student_name":"{}","category":"{}","matched_rule":"{}","detail":"{}","auto_locked":{}}}"#,
            json_escape(&ev.timestamp_iso),
            json_escape(&ev.machine_id),
            json_escape(&ev.student_name),
            json_escape(ev.category.as_vi_label()),
            json_escape(&ev.matched_rule),
            json_escape(&ev.detail),
            ev.auto_locked,
        ));
    }
    out.push(']');
    out
}

pub fn serialize_stations_json(stations: &[ConnectedStationSnapshot]) -> String {
    let mut out = String::from("[");
    for (idx, st) in stations.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let last_ack_json = match &st.last_ack {
            Some((req_id, ok, summary)) => format!(
                r#"{{"request_id":{req_id},"ok":{ok},"summary":"{}"}}"#,
                json_escape(summary)
            ),
            None => "null".to_string(),
        };
        out.push_str(&format!(
            r#"{{"machine_id":"{}","hostname":"{}","student_name":"{}","mac_address":"{}","peer_addr":"{}","active_app":"{}","window_title":"{}","cpu_pct":{},"ram_pct":{},"locked":{},"running_apps":{},"has_thumb":{},"thumb_size":{},"thumb_format":"{}","thumb_seq":{},"violations_count":{},"collected_files":{},"last_ack":{}}}"#,
            json_escape(&st.machine_id),
            json_escape(&st.hostname),
            json_escape(&st.student_name),
            json_escape(&st.mac_address),
            json_escape(&st.peer_addr),
            json_escape(&st.active_app),
            json_escape(&st.window_title),
            st.cpu_pct,
            st.ram_pct,
            st.locked,
            serialize_string_array(&st.running_apps),
            st.has_thumb,
            st.thumb_size,
            json_escape(&st.thumb_format),
            st.thumb_seq,
            st.violations_count,
            serialize_string_array(&st.collected_files),
            last_ack_json,
        ));
    }
    out.push(']');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lan_server::TeacherServer;
    use qlpm_common::crypto::{hex_encode, random_bytes};
    use qlpm_common::protocol::{read_frame, write_frame};
    use qlpm_common::wire::{agent_proof, AgentPacket, SecureSession};
    use std::time::{SystemTime, UNIX_EPOCH};

    const TEST_SECRET: &str = "test-room-secret-0123456789abcdef";

    fn http_request(port: u16, raw_req: &[u8]) -> Vec<u8> {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        stream.write_all(raw_req).unwrap();
        stream.flush().unwrap();
        let mut resp = Vec::new();
        stream.read_to_end(&mut resp).unwrap();
        resp
    }

    fn authed_request(port: u16, token: &str, method: &str, path: &str, body: &[u8]) -> String {
        let mut req = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-QLPM-Token: {token}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        req.extend_from_slice(body);
        String::from_utf8_lossy(&http_request(port, &req)).into_owned()
    }

    #[test]
    fn inject_api_token_never_corrupts_js_identifiers() {
        // Regression: token starting with a digit used to turn
        // `window.__QLPM_TOKEN__` into `window.5073...`, a JS syntax
        // error that killed the whole UI script.
        let html = "<script>const embedded = \"__QLPM_TOKEN__\";\nconst t = window.QLPM_API_TOKEN || embedded;</script>";
        let out = inject_api_token(html, "5073d66cdeadbeef");
        assert!(out.contains("const embedded = \"5073d66cdeadbeef\";"), "{out}");
        assert!(out.contains("window.QLPM_API_TOKEN"), "{out}");
        assert!(!out.contains("window.5073"), "{out}");
        // Fallback injection when the placeholder is absent.
        let out2 = inject_api_token("<head></head><body>x</body>", "abc123");
        assert!(out2.contains("window.QLPM_API_TOKEN=\"abc123\";"), "{out2}");
    }

    #[test]
    fn http_bridge_token_host_origin_targets_and_encrypted_agent() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("qlpm_http_test_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let html_path = dir.join("index.html");
        fs::write(
            &html_path,
            "<!doctype html><html><head><title>QLPM</title></head><body>QLPM-AI OK<script>const T=\"__QLPM_TOKEN__\";</script></body></html>",
        )
        .unwrap();

        let server =
            TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
        let tcp_port = server.bound_tcp_port();

        // Agent handshake (challenge-response) + encrypted session.
        let mut agent = TcpStream::connect(("127.0.0.1", tcp_port)).unwrap();
        agent.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let server_nonce = match TeacherPacket::read_from(&mut agent).unwrap() {
            TeacherPacket::Challenge { server_nonce } => server_nonce,
            other => panic!("Expected Challenge, got {other:?}"),
        };
        let agent_nonce = hex_encode(&random_bytes(16));
        AgentPacket::Hello {
            machine_id: "MAY01".into(),
            hostname: "LAB-01".into(),
            student_name: "Lê Minh \"An\"".into(),
            mac_address: "AA:BB:CC:DD:EE:11".into(),
            agent_nonce: agent_nonce.clone(),
            proof: agent_proof(TEST_SECRET, &agent_nonce, &server_nonce, "MAY01"),
        }
        .write_to(&mut agent)
        .unwrap();
        agent.flush().unwrap();
        match TeacherPacket::read_from(&mut agent).unwrap() {
            TeacherPacket::Welcome { accepted, .. } => assert!(accepted),
            other => panic!("Expected Welcome, got {other:?}"),
        }
        let mut session = SecureSession::new(TEST_SECRET, &agent_nonce, &server_nonce, false);
        let send_agent = |agent: &mut TcpStream, session: &mut SecureSession, pkt: &AgentPacket| {
            let sealed = session.seal(&pkt.encode());
            write_frame(agent, &sealed).unwrap();
            agent.flush().unwrap();
        };
        let jpg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x01, 0x02, 0xFF, 0xD9];
        send_agent(
            &mut agent,
            &mut session,
            &AgentPacket::ScreenThumb {
                width: 320,
                height: 180,
                format: "jpeg".into(),
                image_bytes: jpg.clone(),
            },
        );
        send_agent(
            &mut agent,
            &mut session,
            &AgentPacket::SafetyViolation {
                category_code: 6,
                matched_rule: "watchdog_restart".into(),
                detail: "MayTram bị tắt trái phép".into(),
                auto_locked: false,
            },
        );
        send_agent(
            &mut agent,
            &mut session,
            &AgentPacket::ActionAck {
                request_id: 99,
                ok: true,
                summary: "Sẵn sàng".into(),
            },
        );
        for _ in 0..100 {
            if server.latest_thumb("MAY01").is_some()
                && !server.recent_acks().is_empty()
                && !server.recent_violations().is_empty()
            {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }

        let (http_port, http_shutdown) =
            start_http_bridge("127.0.0.1:0", server.clone(), html_path, None, None).unwrap();

        // GET / embeds the per-run token and carries CSP, no CORS.
        let index_resp = String::from_utf8_lossy(&http_request(
            http_port,
            format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        ))
        .into_owned();
        assert!(index_resp.starts_with("HTTP/1.1 200 OK"));
        assert!(index_resp.contains("Content-Security-Policy:"));
        assert!(index_resp.contains("object-src 'none'"));
        assert!(!index_resp.contains("Access-Control-Allow-Origin"));
        assert!(!index_resp.contains("__QLPM_TOKEN__"), "placeholder must be replaced");
        let token = index_resp
            .split("const T=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .expect("token embedded in HTML")
            .to_string();
        assert_eq!(token.len(), 64);

        // API without token -> 401; with wrong token -> 401.
        let no_token = String::from_utf8_lossy(&http_request(
            http_port,
            format!(
                "GET /api/info HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        ))
        .into_owned();
        assert!(no_token.starts_with("HTTP/1.1 401"), "{no_token}");
        let wrong_token = authed_request(http_port, "deadbeef", "GET", "/api/info", b"");
        assert!(wrong_token.starts_with("HTTP/1.1 401"));

        // Evil Host (DNS rebinding) -> 403 even with the token.
        let evil_host = String::from_utf8_lossy(&http_request(
            http_port,
            format!(
                "GET /api/info HTTP/1.1\r\nHost: evil.example.com\r\nX-QLPM-Token: {token}\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        ))
        .into_owned();
        assert!(evil_host.starts_with("HTTP/1.1 403"), "{evil_host}");

        // Cross-site Origin -> 403; OPTIONS gets no CORS headers.
        let evil_origin = String::from_utf8_lossy(&http_request(
            http_port,
            format!(
                "POST /api/action/power?mode=shutdown&targets=all HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nOrigin: http://evil.example.com\r\nX-QLPM-Token: {token}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        ))
        .into_owned();
        assert!(evil_origin.starts_with("HTTP/1.1 403"), "{evil_origin}");
        let options_resp = String::from_utf8_lossy(&http_request(
            http_port,
            format!(
                "OPTIONS /api/action/power HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nOrigin: http://evil.example.com\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        ))
        .into_owned();
        assert!(!options_resp.contains("Access-Control-Allow"));

        // /api/info works with token and never leaks the room secret.
        let info_resp = authed_request(http_port, &token, "GET", "/api/info", b"");
        assert!(info_resp.contains(r#""name":"QLPM-AI""#));
        assert!(!info_resp.contains(TEST_SECRET));
        assert!(!info_resp.contains("room_key"));
        assert!(!info_resp.contains("room_secret"));

        // Stations / thumb / violations.
        let st_resp = authed_request(http_port, &token, "GET", "/api/stations", b"");
        assert!(st_resp.contains(r#""thumb_format":"jpeg""#));
        assert!(st_resp.contains(r#""student_name":"Lê Minh \"An\"""#));

        let thumb_req = format!(
            "GET /api/thumb/MAY01?seq=1 HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nX-QLPM-Token: {token}\r\nConnection: close\r\n\r\n"
        );
        let thumb_resp = http_request(http_port, thumb_req.as_bytes());
        let split_pos = thumb_resp.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        assert!(String::from_utf8_lossy(&thumb_resp[..split_pos]).contains("image/jpeg"));
        assert_eq!(&thumb_resp[split_pos + 4..], jpg.as_slice());

        let v_resp = authed_request(http_port, &token, "GET", "/api/violations", b"");
        assert!(v_resp.contains("watchdog_restart"));

        // Layout roundtrip.
        let layout_json = br#"{"rows":["Day 1","Day 2"],"machines":{},"order":["MAY01"]}"#;
        let save_resp = authed_request(http_port, &token, "POST", "/api/layout", layout_json);
        assert!(save_resp.starts_with("HTTP/1.1 200 OK"), "{save_resp}");
        let get_layout = authed_request(http_port, &token, "GET", "/api/layout", b"");
        assert!(get_layout.contains(r#""rows":["Day 1","Day 2"]"#));

        // Missing targets -> 400 (never whole room); targets=all works.
        let no_targets = authed_request(http_port, &token, "POST", "/api/action/lock", b"");
        assert!(no_targets.starts_with("HTTP/1.1 400"), "{no_targets}");
        let empty_targets =
            authed_request(http_port, &token, "POST", "/api/action/lock?targets=", b"");
        assert!(empty_targets.starts_with("HTTP/1.1 400"));
        let all_targets =
            authed_request(http_port, &token, "POST", "/api/action/lock?targets=all", b"");
        assert!(all_targets.starts_with("HTTP/1.1 200 OK"), "{all_targets}");
        let frame = read_frame(&mut agent).unwrap();
        let pkt = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
        assert!(matches!(pkt, TeacherPacket::SetScreenLock { locked: true, .. }));

        // Power without mode -> 400 (no default shutdown).
        let no_mode = authed_request(
            http_port,
            &token,
            "POST",
            "/api/action/power?targets=MAY01",
            b"",
        );
        assert!(no_mode.starts_with("HTTP/1.1 400"), "{no_mode}");

        // Stream mode + checkin + internet-lock with explicit targets.
        let sm_resp = authed_request(
            http_port,
            &token,
            "POST",
            "/api/action/stream-mode?mode=hd&targets=MAY01",
            b"",
        );
        assert!(sm_resp.starts_with("HTTP/1.1 200 OK"));
        let frame = read_frame(&mut agent).unwrap();
        match TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap() {
            TeacherPacket::SetStreamMode { hd, width, height, .. } => {
                assert!(hd);
                assert_eq!((width, height), (1280, 720));
            }
            other => panic!("Expected SetStreamMode, got {other:?}"),
        }

        let net_resp = authed_request(
            http_port,
            &token,
            "POST",
            "/api/action/internet-lock?enabled=false&targets=all",
            b"",
        );
        assert!(net_resp.starts_with("HTTP/1.1 200 OK"));
        let frame = read_frame(&mut agent).unwrap();
        match TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap() {
            TeacherPacket::SetHardInternetLock { enabled, teacher_lan_subnet, .. } => {
                assert!(!enabled);
                assert_eq!(teacher_lan_subnet, "AUTO");
            }
            other => panic!("Expected SetHardInternetLock, got {other:?}"),
        }

        // Send-file with explicit target.
        let payload = b"De thi Tin hoc 7";
        let send_file_resp = authed_request(
            http_port,
            &token,
            "POST",
            "/api/action/send-file?filename=DeThi.txt&subdir=BaiTap&targets=MAY01",
            payload,
        );
        assert!(send_file_resp.starts_with("HTTP/1.1 200 OK"), "{send_file_resp}");
        let frame = read_frame(&mut agent).unwrap();
        assert!(matches!(
            TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap(),
            TeacherPacket::PushFile { .. }
        ));

        http_shutdown.store(true, Ordering::SeqCst);
        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_flat_json_strings_escapes_and_literals() {
        let fields = parse_flat_json(
            r#"{"name":"Phòng Tin học 2","code":"a\"b\\c","confirm":true,"n":3}"#.as_bytes(),
        )
        .unwrap();
        assert_eq!(fields["name"], "Phòng Tin học 2");
        assert_eq!(fields["code"], "a\"b\\c");
        assert_eq!(fields["confirm"], "true");
        let unicode = parse_flat_json(br#"{"name":"Ph\u00f2ng \ud83d\ude00"}"#).unwrap();
        assert_eq!(unicode["name"], "Phòng \u{1F600}");
        assert!(parse_flat_json(br#"{"name":{"nested":1}}"#).is_err());
        assert!(parse_flat_json(b"not json").is_err());
        assert!(parse_flat_json(br#"{"name":"x"} trailing"#).is_err());
        assert!(parse_flat_json(b"{}").unwrap().is_empty());
    }

    #[test]
    fn rooms_api_token_auth_crud_switch_and_no_code_or_key_leak() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("qlpm_http_rooms_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let html_path = dir.join("index.html");
        fs::write(&html_path, "<html><head></head><body><script>const T=\"__QLPM_TOKEN__\";</script></body></html>").unwrap();

        // Migrated legacy room is the first active profile.
        let store = RoomStore::load_or_migrate(
            dir.join(crate::rooms::ROOMS_FILE_NAME),
            Some(dir.join("teacher_config.conf")),
            Some(("Phòng Tin học 1".into(), TEST_SECRET.into())),
        )
        .unwrap();
        let server = TeacherServer::start_with_room_name(
            "127.0.0.1", 0, 0, TEST_SECRET.into(), "Phòng Tin học 1".into(), dir.clone(),
        )
        .unwrap();
        let switched = Arc::new(Mutex::new(Vec::<String>::new()));
        let switched_cb = Arc::clone(&switched);
        let hooks = RoomHooks {
            store: Arc::new(Mutex::new(store)),
            on_room_switched: Arc::new(move |name: &str| {
                switched_cb.lock().unwrap().push(name.to_string())
            }),
        };
        let (http_port, http_shutdown) = start_http_bridge(
            "127.0.0.1:0",
            server.clone(),
            html_path,
            None,
            Some(hooks),
        )
        .unwrap();
        let index = String::from_utf8_lossy(&http_request(
            http_port,
            format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n").as_bytes(),
        ))
        .into_owned();
        let token = index
            .split("const T=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap()
            .to_string();

        // No token -> 401, same as every /api/* route.
        let no_token = String::from_utf8_lossy(&http_request(
            http_port,
            format!("GET /api/rooms HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n").as_bytes(),
        ))
        .into_owned();
        assert!(no_token.starts_with("HTTP/1.1 401"), "{no_token}");

        let list = authed_request(http_port, &token, "GET", "/api/rooms", b"");
        assert!(list.contains("Phòng Tin học 1"), "{list}");
        assert!(!list.contains(TEST_SECRET), "derived key must never be returned: {list}");

        // Create Phòng Tin học 2: code/derived key never echo back.
        let created = authed_request(
            http_port, &token, "POST", "/api/rooms",
            r#"{"name":"Phòng Tin học 2","code":"phongtin2-2026"}"#.as_bytes(),
        );
        assert!(created.starts_with("HTTP/1.1 200 OK"), "{created}");
        assert!(created.contains("Phòng Tin học 2"), "{created}");
        assert!(!created.contains("phongtin2-2026"), "code must never be returned: {created}");
        let derived2 = qlpm_common::discovery::derive_room_key("Phòng Tin học 2", "phongtin2-2026");
        assert!(!created.contains(&derived2), "derived key must never be returned");
        assert_eq!(server.room_name(), "Phòng Tin học 1", "create must not switch");

        // Find the new room id from the list response.
        let id2 = created
            .split("\"name\":\"Phòng Tin học 2\"")
            .next()
            .and_then(|head| head.rsplit("\"id\":\"").next())
            .and_then(|rest| rest.split('"').next())
            .unwrap()
            .to_string();
        assert!(!id2.is_empty());

        // Select switches the running server without restart.
        let selected = authed_request(
            http_port, &token, "POST", &format!("/api/rooms/{id2}/select"), b"{}",
        );
        assert!(selected.starts_with("HTTP/1.1 200 OK"), "{selected}");
        assert_eq!(server.room_name(), "Phòng Tin học 2");
        assert_eq!(switched.lock().unwrap().as_slice(), ["Phòng Tin học 2"]);
        let info = authed_request(http_port, &token, "GET", "/api/info", b"");
        assert!(info.contains("Phòng Tin học 2"), "{info}");

        // Rename active room without code -> 400; with code -> applies.
        let bad_edit = authed_request(
            http_port, &token, "POST", &format!("/api/rooms/{id2}/edit"),
            r#"{"name":"Phòng Tin học 2B"}"#.as_bytes(),
        );
        assert!(bad_edit.starts_with("HTTP/1.1 400"), "{bad_edit}");
        assert_eq!(server.room_name(), "Phòng Tin học 2");
        let edited = authed_request(
            http_port, &token, "POST", &format!("/api/rooms/{id2}/edit"),
            r#"{"name":"Phòng Tin học 2B","code":"phongtin2-2026"}"#.as_bytes(),
        );
        assert!(edited.starts_with("HTTP/1.1 200 OK"), "{edited}");
        assert_eq!(server.room_name(), "Phòng Tin học 2B");

        // Delete needs explicit confirm; deleting the active room
        // switches back to the remaining profile.
        let unconfirmed = authed_request(
            http_port, &token, "POST", &format!("/api/rooms/{id2}/delete"), b"{}",
        );
        assert!(unconfirmed.starts_with("HTTP/1.1 400"), "{unconfirmed}");
        let deleted = authed_request(
            http_port, &token, "POST", &format!("/api/rooms/{id2}/delete"),
            br#"{"confirm":true}"#,
        );
        assert!(deleted.starts_with("HTTP/1.1 200 OK"), "{deleted}");
        assert_eq!(server.room_name(), "Phòng Tin học 1");

        http_shutdown.store(true, Ordering::SeqCst);
        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }
}
