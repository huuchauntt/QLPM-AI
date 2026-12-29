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
//! - `GET /api/attendance?date=YYYY-MM-DD` -> `{date, entries:[...]}` saved attendance (all rooms; date defaults to today)
//! - `POST /api/attendance/update?id=..&student_name=..&class_name=..` -> fix a mistyped name/class (online station display updates too)
//! - `GET /api/attendance/export?date=..` -> CSV download (UTF-8 BOM) of that day's attendance
//! - `GET /api/activity-log?date=..` -> `{date, entries:[...]}` saved per-lesson activity log (no routine screenshot/stream noise)
//! - `GET /api/activity-log/export?date=..` -> CSV download (UTF-8 BOM) of that day's activity log
//! - `GET /api/layout` -> saved layout of the active room (`server_data/layouts/<phòng>-<hash>.json`, or `{}`)
//! - `POST /api/layout` -> persist room layout JSON atomically on server
//! - `GET /api/thumb/<machine_id>` -> raw `image/jpeg` or `image/bmp` thumbnail bytes (or 404)
//! - `POST /api/action/close-all[?targets=...]` -> `TeacherPacket::CloseAllStudentApps`
//! - `POST /api/action/launch-all?program=<prog>[&maximize=true|false][&targets=...]` -> `TeacherPacket::LaunchApp`
//! - `POST /api/action/clear-desktop[?targets=...]` -> `TeacherPacket::ClearDesktop`
//! - `POST /api/action/collect[?source_dir=NopBai][&exam=1][&targets=...]` -> `TeacherPacket::CollectFiles` (exam=1: thu + kiểm chứng xong mới xóa bài trên máy HS)
//! - `POST /api/action/usb-lock?locked=true|false&targets=...` -> `TeacherPacket::SetUsbLock` (khóa USB thật; `/api/stations` có `usb_locked`, `usb_lock_error`)
//! - `GET /api/settings/paths` -> `{send_dir, collect_dir}`; `POST /api/settings/paths?send_dir=&collect_dir=` lưu bền vững trong `server_data`
//! - `POST /api/action/pick-folder?kind=send|collect` -> `{ok,path,send_dir,collect_dir}` hộp thoại chọn thư mục native Windows, lưu lựa chọn
//! - `GET /api/send-files` -> `{send_dir, files:[{name,size}]}` tệp thường trong thư mục gửi đã chọn
//! - `POST /api/action/send-from-folder?filename=&targets=...[&open=none|folder|file]` -> gửi tệp từ `send_dir` như send-file
//! - `POST /api/action/send-folder?targets=...[&open=none|folder|file]` -> gửi cả thư mục `send_dir` đệ quy, giữ cấu trúc dưới `Desktop\BaiTap\<tên thư mục gốc>`; trả `{ok, files, bytes, sent, message}`
//! - `GET /api/class-log` -> `{entries:[{time,type,text}]}` nhật ký lớp hôm nay (giờ địa phương, tối đa 500 dòng cuối, bền vững qua reload)
//! - `POST /api/class-log` JSON `{type,text}` -> ghi thêm một dòng nhật ký lớp (lọc nhiễu chụp ảnh/stream)
//! - `POST /api/action/lock[?message=...][&targets=...]` -> `TeacherPacket::SetScreenLock { locked: true, .. }`
//! - `POST /api/action/unlock[?targets=...]` -> `TeacherPacket::SetScreenLock { locked: false, .. }`
//! - `POST /api/action/power?mode=shutdown|restart|cancel[&delay=10][&targets=...]` -> `TeacherPacket::Power`
//! - `POST /api/action/internet-lock?enabled=true|false[&subnet=AUTO][&targets=...]` -> `TeacherPacket::SetHardInternetLock`
//! - `POST /api/action/refresh-thumb[?targets=...]` -> `TeacherPacket::RequestThumb`
//! - `POST /api/action/stream-mode?mode=hd|thumb[&targets=...]` -> `TeacherPacket::SetStreamMode`
//! - `POST /api/action/checkin[?prompt=...][&targets=...]` -> `TeacherPacket::RequestCheckIn`
//! - `POST /api/action/checkin-cancel[?targets=...]` -> `TeacherPacket::CancelCheckIn`
//! - `POST /api/action/remote-input?kind=1..7[&x=&y=&button=&wheel=&key=&modifiers=&text=][&targets=...]` -> `TeacherPacket::RemoteInput` (move kind=1 uses request_id 0)
//! - `POST /api/action/bubble?enabled=true|false[&locked=][&machine_number=][&chat_enabled=][&targets=...]` -> `TeacherPacket::SetBubble`
//! - `POST /api/action/message?text=...[&title=...][&targets=...]` -> `TeacherPacket::ShowMessage`
//! - `POST /api/action/open-collected` -> open newest `BaiDaThu/...` folder in Explorer (server-derived path only)
//! - `POST /api/action/machine-number?number=07&targets=MAY01` -> assign/persist one station's machine number
//! - `POST /api/action/hand-clear[?targets=...]` -> clear hand/help/done/message + confirmation ShowMessage
//! - `POST /api/action/rules[?internet_lock=][&app_lock=][&sensitive_keywords=][&coccoc_lock=][&targets=...]` -> `TeacherPacket::SetRules` tag 118 (partial update merged per station)
//! - `POST /api/action/wol?macs=AA:BB:CC:DD:EE:FF,...[&broadcast=255.255.255.255]` -> UDP Wake-on-LAN
//! - `POST /api/action/send-file?filename=<name>[&subdir=BaiTap][&targets=...][&open=none|folder|file]` (raw body) -> `TeacherPacket::PushFile` (open mặc định `folder`)
//! - `GET /api/rooms` -> room profiles (`id`, `name`, `active` only — never the code or derived key)
//! - `POST /api/rooms` JSON `{name, code}` -> create a room profile (does not switch)
//! - `POST /api/rooms/<id>/select` -> switch the running server to that room, no restart
//! - `POST /api/rooms/<id>/edit` JSON `{name, code?}` -> edit (renaming requires re-entering the code)
//! - `POST /api/rooms/<id>/delete` JSON `{confirm:true}` -> delete (UI confirms first)

use crate::lan_server::{validate_machine_number, ConnectedStationSnapshot, TeacherServerHandle};
use crate::records::{ActivityEntry, AttendanceEntry, ClassLogEntry, LocalDateTime};
use crate::rooms::{RoomStore, RoomSummary};
use qlpm_common::crypto::{ct_eq, hex_encode, random_bytes};
use qlpm_common::protocol::{
    is_safe_path_component, validate_machine_id, SafetyViolationEvent, MAX_COLLECT_BYTES,
};
use qlpm_common::wire::{
    TeacherPacket, MAX_REMOTE_INPUT_TEXT_CHARS, PUSH_OPEN_FILE, PUSH_OPEN_FOLDER, PUSH_OPEN_NONE,
    MAX_SHOW_MESSAGE_TEXT_CHARS, MAX_SHOW_MESSAGE_TITLE_CHARS, REMOTE_INPUT_BUTTON_DOWN,
    REMOTE_INPUT_BUTTON_UP, REMOTE_INPUT_KEY_DOWN, REMOTE_INPUT_KEY_UP, REMOTE_INPUT_MOVE,
    REMOTE_INPUT_TEXT, REMOTE_INPUT_WHEEL,
};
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
        ("GET", "/api/attendance") => {
            let date = query_date(query);
            match server.attendance_entries(&date) {
                Ok(entries) => {
                    let json = serialize_attendance_json(&date, &entries);
                    let _ = write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", json.as_bytes());
                }
                Err(err) => respond_bad_request(&mut stream, &err),
            }
        }
        ("POST", "/api/attendance/update") => {
            let id = query.and_then(|q| query_param(q, "id")).unwrap_or_default();
            let student_name = query.and_then(|q| query_param(q, "student_name"));
            let class_name = query.and_then(|q| query_param(q, "class_name"));
            match server.update_attendance(&id, student_name.as_deref(), class_name.as_deref()) {
                Ok(entry) => {
                    let json = format!(
                        r#"{{"ok":true,"entry":{}}}"#,
                        serialize_attendance_entry_json(&entry)
                    );
                    let _ = write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", json.as_bytes());
                }
                Err(err) => {
                    let status = if err.starts_with("Không tìm thấy") {
                        "404 Not Found"
                    } else {
                        "400 Bad Request"
                    };
                    let body = format!(r#"{{"ok":false,"error":"{}"}}"#, json_escape(&err));
                    let _ = write_http_response(&mut stream, status, "application/json; charset=utf-8", body.as_bytes());
                }
            }
        }
        ("GET", "/api/attendance/export") => {
            let date = query_date(query);
            match server.attendance_csv(&date) {
                Ok(csv) => {
                    let filename = format!("DiemDanh_{date}.csv");
                    let disposition = format!("attachment; filename=\"{filename}\"");
                    let _ = write_http_response_with_headers(
                        &mut stream,
                        "200 OK",
                        "text/csv; charset=utf-8",
                        &csv,
                        &[("Content-Disposition", &disposition)],
                    );
                }
                Err(err) => respond_bad_request(&mut stream, &err),
            }
        }
        ("GET", "/api/activity-log") => {
            let date = query_date(query);
            match server.activity_entries(&date) {
                Ok(entries) => {
                    let json = serialize_activity_json(&date, &entries);
                    let _ = write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", json.as_bytes());
                }
                Err(err) => respond_bad_request(&mut stream, &err),
            }
        }
        ("GET", "/api/activity-log/export") => {
            let date = query_date(query);
            match server.activity_csv(&date) {
                Ok(csv) => {
                    let filename = format!("NhatKyHoatDong_{date}.csv");
                    let disposition = format!("attachment; filename=\"{filename}\"");
                    let _ = write_http_response_with_headers(
                        &mut stream,
                        "200 OK",
                        "text/csv; charset=utf-8",
                        &csv,
                        &[("Content-Disposition", &disposition)],
                    );
                }
                Err(err) => respond_bad_request(&mut stream, &err),
            }
        }
        ("GET", "/api/class-log") => {
            // Nhật ký lớp hôm nay của phòng đang dùng: sự kiện server tự
            // sinh (kết nối/ngắt/lệnh/vi phạm, đã lọc nhiễu) gộp với dòng
            // giao diện đã POST, bền vững qua reload/mở lại cửa sổ app.
            match server.class_log_entries() {
                Ok(entries) => {
                    let json = serialize_class_log_json(&entries);
                    let _ = write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", json.as_bytes());
                }
                Err(err) => respond_bad_request(&mut stream, &err),
            }
        }
        ("POST", "/api/class-log") => {
            match parse_flat_json(&body) {
                Ok(fields) => {
                    let kind = fields.get("type").cloned().unwrap_or_else(|| "info".to_string());
                    let text = fields.get("text").cloned().unwrap_or_default();
                    match server.append_class_log(&kind, &text) {
                        Ok(Some(entry)) => {
                            let json = format!(
                                r#"{{"ok":true,"stored":true,"entry":{{"time":"{}","type":"{}","text":"{}"}}}}"#,
                                json_escape(&entry.time),
                                json_escape(&entry.kind),
                                json_escape(&entry.text)
                            );
                            let _ = write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", json.as_bytes());
                        }
                        Ok(None) => {
                            // Nhiễu chụp ảnh/stream: không ghi, như nhật
                            // ký hoạt động hiện tại.
                            let _ = write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", br#"{"ok":true,"stored":false}"#);
                        }
                        Err(message) => respond_bad_request(&mut stream, &message),
                    }
                }
                Err(_) => respond_bad_request(
                    &mut stream,
                    "Dữ liệu nhật ký lớp không hợp lệ: cần JSON {\"type\":\"...\",\"text\":\"...\"}",
                ),
            }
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
        ("GET", "/api/settings/paths") => {
            let settings = server.paths_settings();
            let json = format!(
                r#"{{"send_dir":"{}","collect_dir":"{}"}}"#,
                json_escape(&settings.send_dir),
                json_escape(&settings.collect_dir)
            );
            let _ = write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", json.as_bytes());
        }
        ("POST", "/api/settings/paths") => {
            let send_dir = query.and_then(|q| query_param(q, "send_dir"));
            let collect_dir = query.and_then(|q| query_param(q, "collect_dir"));
            if send_dir.is_none() && collect_dir.is_none() {
                respond_bad_request(
                    &mut stream,
                    "Missing query parameters: send_dir and/or collect_dir",
                );
                return;
            }
            match server.update_paths_settings(send_dir, collect_dir) {
                Ok(settings) => {
                    let json = format!(
                        r#"{{"ok":true,"send_dir":"{}","collect_dir":"{}"}}"#,
                        json_escape(&settings.send_dir),
                        json_escape(&settings.collect_dir)
                    );
                    let _ = write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", json.as_bytes());
                }
                Err(message) => respond_bad_request(&mut stream, &message),
            }
        }
        ("POST", "/api/action/pick-folder") => {
            let kind = query
                .and_then(|q| query_param(q, "kind"))
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            if kind != "send" && kind != "collect" {
                respond_bad_request(
                    &mut stream,
                    "Missing or invalid query parameter: kind=send|collect",
                );
                return;
            }
            let current = server.paths_settings();
            let (title, initial) = if kind == "send" {
                (
                    "Chọn thư mục chứa tệp để gửi bài cho học sinh",
                    current.send_dir.clone(),
                )
            } else {
                (
                    "Chọn thư mục lưu bài đã thu",
                    current.collect_dir.clone(),
                )
            };
            let initial_path = if initial.trim().is_empty() {
                None
            } else {
                Some(PathBuf::from(&initial))
            };
            // Hộp thoại native chặn luồng yêu cầu này tới khi giáo viên
            // chọn/hủy; hủy trả ok=false, không đổi lựa chọn đã lưu.
            match crate::folder_picker::pick_folder(title, initial_path.as_deref()) {
                Ok(Some(path)) => {
                    let path_text = path.to_string_lossy().into_owned();
                    let update = if kind == "send" {
                        server.update_paths_settings(Some(path_text.clone()), None)
                    } else {
                        server.update_paths_settings(None, Some(path_text.clone()))
                    };
                    match update {
                        Ok(settings) => {
                            let json = format!(
                                r#"{{"ok":true,"path":"{}","send_dir":"{}","collect_dir":"{}"}}"#,
                                json_escape(&path_text),
                                json_escape(&settings.send_dir),
                                json_escape(&settings.collect_dir)
                            );
                            let _ = write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", json.as_bytes());
                        }
                        Err(message) => {
                            let settings = server.paths_settings();
                            let json = format!(
                                r#"{{"ok":false,"path":"{}","send_dir":"{}","collect_dir":"{}","error":"{}"}}"#,
                                json_escape(&path_text),
                                json_escape(&settings.send_dir),
                                json_escape(&settings.collect_dir),
                                json_escape(&message)
                            );
                            let _ = write_http_response(&mut stream, "400 Bad Request", "application/json; charset=utf-8", json.as_bytes());
                        }
                    }
                }
                Ok(None) => {
                    let json = format!(
                        r#"{{"ok":false,"path":"","send_dir":"{}","collect_dir":"{}","error":"{}"}}"#,
                        json_escape(&current.send_dir),
                        json_escape(&current.collect_dir),
                        json_escape("Đã hủy chọn thư mục; lựa chọn cũ được giữ nguyên.")
                    );
                    let _ = write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", json.as_bytes());
                }
                Err(message) => {
                    let json = format!(
                        r#"{{"ok":false,"path":"","send_dir":"{}","collect_dir":"{}","error":"{}"}}"#,
                        json_escape(&current.send_dir),
                        json_escape(&current.collect_dir),
                        json_escape(&message)
                    );
                    let _ = write_http_response(&mut stream, "501 Not Implemented", "application/json; charset=utf-8", json.as_bytes());
                }
            }
        }
        ("GET", "/api/send-files") => {
            let settings = server.paths_settings();
            match list_send_files(&settings.send_dir) {
                Ok(files) => {
                    let rows: Vec<String> = files
                        .iter()
                        .map(|(name, size)| {
                            format!(
                                r#"{{"name":"{}","size":{}}}"#,
                                json_escape(name),
                                size
                            )
                        })
                        .collect();
                    let json = format!(
                        r#"{{"send_dir":"{}","files":[{}]}}"#,
                        json_escape(&settings.send_dir),
                        rows.join(",")
                    );
                    let _ = write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", json.as_bytes());
                }
                Err(message) => {
                    let json = format!(
                        r#"{{"ok":false,"send_dir":"{}","files":[],"error":"{}"}}"#,
                        json_escape(&settings.send_dir),
                        json_escape(&message)
                    );
                    let _ = write_http_response(&mut stream, "400 Bad Request", "application/json; charset=utf-8", json.as_bytes());
                }
            }
        }
        ("POST", "/api/action/send-from-folder") => {
            let filename = match validate_send_filename(
                &query
                    .and_then(|q| query_param(q, "filename"))
                    .unwrap_or_default(),
            ) {
                Ok(filename) => filename,
                Err(message) => {
                    respond_bad_request(&mut stream, &message);
                    return;
                }
            };
            let dest_subdir = match validate_dest_subdir(
                query.and_then(|q| query_param(q, "subdir")).as_deref(),
            ) {
                Ok(subdir) => subdir,
                Err(message) => {
                    respond_bad_request(&mut stream, &message);
                    return;
                }
            };
            let open_mode = match parse_open_param(query) {
                Ok(mode) => mode,
                Err(message) => {
                    respond_bad_request(&mut stream, &message);
                    return;
                }
            };
            let settings = server.paths_settings();
            match read_send_file(&settings.send_dir, &filename) {
                Ok((name, data)) => {
                    let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
                    let packet = TeacherPacket::PushFile {
                        request_id: req_id,
                        dest_subdir,
                        filename: name,
                        data,
                        open_mode,
                        open_subdir: String::new(),
                    };
                    respond_action_result(
                        &mut stream,
                        req_id,
                        dispatch_packet(&server, query, &packet),
                    );
                }
                Err(message) => respond_bad_request(&mut stream, &message),
            }
        }
        ("POST", "/api/action/send-folder") => {
            // Gửi toàn bộ thư mục gửi đã chọn, đệ quy giữ cấu trúc dưới
            // Desktop\BaiTap\<tên thư mục gốc>\...; open chỉ áp dụng một
            // lần sau tệp cuối (folder/file đều mở thư mục gốc đã gửi).
            let open_mode = match parse_open_param(query) {
                Ok(mode) => mode,
                Err(message) => {
                    respond_bad_request(&mut stream, &message);
                    return;
                }
            };
            let targets = match parse_targets(query) {
                Ok(targets) => targets,
                Err(err) => {
                    let body = format!(
                        r#"{{"ok":false,"files":0,"bytes":0,"sent":0,"message":"{}"}}"#,
                        json_escape(&err.message)
                    );
                    let _ = write_http_response(&mut stream, err.status, "application/json; charset=utf-8", body.as_bytes());
                    return;
                }
            };
            let settings = server.paths_settings();
            match scan_send_folder(&settings.send_dir) {
                Ok(scan) => {
                    let total_files = scan.files.len();
                    let mut packets = Vec::with_capacity(total_files);
                    let mut request_ids = Vec::with_capacity(total_files);
                    for (idx, file) in scan.files.into_iter().enumerate() {
                        let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
                        request_ids.push(req_id);
                        let is_last = idx + 1 == total_files;
                        packets.push(TeacherPacket::PushFile {
                            request_id: req_id,
                            dest_subdir: file.dest_subdir,
                            filename: file.filename,
                            data: file.data,
                            open_mode: if is_last && open_mode != PUSH_OPEN_NONE {
                                PUSH_OPEN_FOLDER
                            } else {
                                PUSH_OPEN_NONE
                            },
                            open_subdir: if is_last && open_mode != PUSH_OPEN_NONE {
                                format!("BaiTap/{}", scan.root_name)
                            } else {
                                String::new()
                            },
                        });
                    }
                    match server.send_folder_packets(
                        targets.as_option(),
                        &packets,
                        &scan.root_name,
                        scan.total_bytes,
                    ) {
                        Ok(sent) => {
                            let open_note = match open_mode {
                                PUSH_OPEN_NONE => "chỉ gửi, không mở trên máy học sinh",
                                PUSH_OPEN_FILE => "open=file với cả thư mục: máy học sinh mở thư mục gốc đã gửi (không mở từng tệp)",
                                _ => "máy học sinh mở thư mục gốc đã gửi sau tệp cuối",
                            };
                            let mut message = format!(
                                "Đã gửi thư mục '{}' ({} tệp, {} bytes) tới {} máy, vào Desktop\\BaiTap\\{}; {}.",
                                scan.root_name, total_files, scan.total_bytes, sent, scan.root_name, open_note
                            );
                            if scan.skipped_symlinks > 0 {
                                message.push_str(&format!(
                                    " Đã bỏ qua {} liên kết (symlink/junction) để không gửi file ngoài thư mục.",
                                    scan.skipped_symlinks
                                ));
                            }
                            if scan.skipped_empty_dirs > 0 {
                                message.push_str(&format!(
                                    " {} thư mục con trống không được tạo lại trên máy học sinh.",
                                    scan.skipped_empty_dirs
                                ));
                            }
                            if sent == 0 {
                                message.push_str(" Chưa có máy học sinh nào đang kết nối để nhận.");
                            }
                            let ids: Vec<String> =
                                request_ids.iter().map(|id| id.to_string()).collect();
                            let json = format!(
                                r#"{{"ok":true,"files":{},"bytes":{},"sent":{},"request_id":{},"request_ids":[{}],"message":"{}"}}"#,
                                total_files,
                                scan.total_bytes,
                                sent,
                                request_ids.first().copied().unwrap_or(0),
                                ids.join(","),
                                json_escape(&message)
                            );
                            let _ = write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", json.as_bytes());
                        }
                        Err(message) => {
                            let body = format!(
                                r#"{{"ok":false,"files":{},"bytes":{},"sent":0,"message":"{}"}}"#,
                                total_files,
                                scan.total_bytes,
                                json_escape(&message)
                            );
                            let _ = write_http_response(&mut stream, "500 Internal Server Error", "application/json; charset=utf-8", body.as_bytes());
                        }
                    }
                }
                Err(message) => {
                    let body = format!(
                        r#"{{"ok":false,"files":0,"bytes":0,"sent":0,"message":"{}"}}"#,
                        json_escape(&message)
                    );
                    let _ = write_http_response(&mut stream, "400 Bad Request", "application/json; charset=utf-8", body.as_bytes());
                }
            }
        }
        ("POST", "/api/action/usb-lock") => {
            match parse_bool_param(query, "locked") {
                Ok(Some(locked)) => {
                    let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
                    let packet = TeacherPacket::SetUsbLock {
                        request_id: req_id,
                        locked,
                    };
                    respond_action_result(
                        &mut stream,
                        req_id,
                        dispatch_packet(&server, query, &packet),
                    );
                }
                Ok(None) => respond_bad_request(
                    &mut stream,
                    "Missing required query parameter: locked=true|false",
                ),
                Err(message) => respond_bad_request(&mut stream, &message),
            }
        }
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
            // exam=1: thu bài kiểm tra hai pha — chỉ xóa bài trên máy học
            // sinh sau khi máy giáo viên lưu và kiểm chứng đủ bài thu.
            let exam = match parse_bool_param(query, "exam") {
                Ok(value) => value.unwrap_or(false),
                Err(message) => {
                    respond_bad_request(&mut stream, &message);
                    return;
                }
            };
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::CollectFiles {
                request_id: req_id,
                source_dir,
                max_bytes: MAX_COLLECT_BYTES,
            };
            let result = match parse_targets(query) {
                Ok(targets) => server
                    .send_collect(targets.as_option(), &packet, exam)
                    .map_err(ActionError::server_error),
                Err(err) => Err(err),
            };
            respond_action_result(&mut stream, req_id, result);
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
            let subnet = match validate_lan_subnet(
                query
                    .and_then(|q| query_param(q, "subnet"))
                    .as_deref(),
            ) {
                Ok(subnet) => subnet,
                Err(message) => {
                    respond_bad_request(&mut stream, &message);
                    return;
                }
            };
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
        ("POST", "/api/action/checkin-cancel") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::CancelCheckIn { request_id: req_id };
            // dispatch -> lan_server clears checkin_pending for stations reached.
            respond_action_result(&mut stream, req_id, dispatch_packet(&server, query, &packet));
        }
        ("POST", "/api/action/remote-input") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            match build_remote_input_packet(query, req_id) {
                Ok(packet) => {
                    let packet_req_id = packet_request_id(&packet);
                    respond_action_result(
                        &mut stream,
                        packet_req_id,
                        dispatch_packet(&server, query, &packet),
                    );
                }
                Err(message) => respond_bad_request(&mut stream, &message),
            }
        }
        ("POST", "/api/action/bubble") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            match (parse_bubble_params(query), parse_targets(query)) {
                (Ok(params), Ok(targets)) => {
                    let res = server
                        .send_bubble(
                            targets.as_option(),
                            req_id,
                            params.enabled,
                            params.locked,
                            params.machine_number.as_deref(),
                            params.chat_enabled,
                        )
                        .map_err(ActionError::server_error);
                    respond_action_result(&mut stream, req_id, res);
                }
                (Err(message), _) => respond_bad_request(&mut stream, &message),
                (_, Err(err)) => respond_action_result(&mut stream, req_id, Err(err)),
            }
        }
        ("POST", "/api/action/machine-number") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let number = query.and_then(|q| query_param(q, "number"));
            match (number, parse_targets(query)) {
                (Some(number), Ok(ParsedTargets::List(ids))) if ids.len() == 1 => {
                    let machine_id = ids[0].clone();
                    match validate_machine_number(&number)
                        .and_then(|n| server.assign_machine_number(&machine_id, &n).map(|sent| (n, sent)))
                    {
                        Ok((number, sent)) => {
                            let json = format!(
                                r#"{{"ok":true,"request_id":{req_id},"sent":{sent},"machine_id":"{}","machine_number":"{}","saved":true}}"#,
                                json_escape(&machine_id),
                                json_escape(&number)
                            );
                            let _ = write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", json.as_bytes());
                        }
                        Err(message) => respond_bad_request(&mut stream, &message),
                    }
                }
                (Some(_), Ok(_)) => respond_bad_request(
                    &mut stream,
                    "machine-number requires exactly one machine in targets (not targets=all)",
                ),
                (None, _) => respond_bad_request(
                    &mut stream,
                    "Missing required query parameter: number",
                ),
                (_, Err(err)) => respond_action_result(&mut stream, req_id, Err(err)),
            }
        }
        ("POST", "/api/action/hand-clear") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            match parse_targets(query) {
                Ok(targets) => {
                    let res = server
                        .clear_hand_and_notify(targets.as_option(), req_id)
                        .map_err(ActionError::server_error);
                    respond_action_result(&mut stream, req_id, res);
                }
                Err(err) => respond_action_result(&mut stream, req_id, Err(err)),
            }
        }
        ("POST", "/api/action/rules") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            match (parse_rules_params(query), parse_targets(query)) {
                (Ok(params), Ok(targets)) => {
                    let res = server
                        .send_rules(
                            targets.as_option(),
                            req_id,
                            params.internet_lock,
                            params.app_lock,
                            params.sensitive_keywords,
                            params.coccoc_lock,
                        )
                        .map_err(ActionError::server_error);
                    respond_action_result(&mut stream, req_id, res);
                }
                (Err(message), _) => respond_bad_request(&mut stream, &message),
                (_, Err(err)) => respond_action_result(&mut stream, req_id, Err(err)),
            }
        }
        ("POST", "/api/action/message") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            match build_message_packet(query, req_id) {
                Ok(packet) => {
                    respond_action_result(&mut stream, req_id, dispatch_packet(&server, query, &packet));
                }
                Err(message) => respond_bad_request(&mut stream, &message),
            }
        }
        ("POST", "/api/action/open-collected") => {
            // Path is derived only from server state/disk (newest
            // BaiDaThu session, else the BaiDaThu root). Any client-sent
            // path parameter is deliberately ignored.
            let target = server.collected_open_target();
            match open_folder_in_explorer(&target) {
                Ok(opened) => {
                    let json = format!(
                        r#"{{"ok":true,"path":"{}","opened":{}}}"#,
                        json_escape(&target.to_string_lossy()),
                        opened
                    );
                    let _ = write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/json; charset=utf-8",
                        json.as_bytes(),
                    );
                }
                Err(message) => {
                    let json = format!(
                        r#"{{"ok":false,"path":"{}","error":"{}"}}"#,
                        json_escape(&target.to_string_lossy()),
                        json_escape(&message)
                    );
                    let _ = write_http_response(
                        &mut stream,
                        "500 Internal Server Error",
                        "application/json; charset=utf-8",
                        json.as_bytes(),
                    );
                }
            }
        }
        ("POST", "/api/action/wol") => {
            let macs_raw = query
                .and_then(|q| query_param(q, "macs"))
                .unwrap_or_default();
            let broadcast = match validate_wol_broadcast(
                query
                    .and_then(|q| query_param(q, "broadcast"))
                    .as_deref(),
            ) {
                Ok(broadcast) => broadcast,
                Err(message) => {
                    respond_bad_request(&mut stream, &message);
                    return;
                }
            };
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
            // Kiểm tra toàn bộ đầu vào trước khi gửi gói UDP nào: một
            // MAC sai hoặc danh sách quá dài không được gửi một phần.
            if macs.len() > MAX_WOL_MACS {
                respond_bad_request(
                    &mut stream,
                    &format!(
                        "Danh sách MAC bật máy quá dài ({} máy, tối đa {MAX_WOL_MACS}).",
                        macs.len()
                    ),
                );
                return;
            }
            if let Some(invalid) = macs.iter().find(|mac| wol::parse_mac(mac).is_err()) {
                respond_bad_request(
                    &mut stream,
                    &format!("Địa chỉ MAC không hợp lệ: '{invalid}'"),
                );
                return;
            }
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let mut sent = 0usize;
            let mut errors = Vec::new();
            for mac in &macs {
                match wol::send_magic_packet(mac, &broadcast) {
                    Ok(_) => sent += 1,
                    Err(err) => errors.push(format!("{mac}: {err}")),
                }
            }
            server.log_teacher_wol(
                &macs.iter().map(|m| m.to_string()).collect::<Vec<_>>(),
                sent,
            );
            let res = if sent == 0 && !errors.is_empty() {
                Err(ActionError::server_error(errors.join("; ")))
            } else {
                Ok(sent)
            };
            respond_action_result(&mut stream, req_id, res);
        }
        ("POST", "/api/action/send-file") => {
            let filename = match validate_send_filename(
                &query
                    .and_then(|q| query_param(q, "filename"))
                    .unwrap_or_default(),
            ) {
                Ok(filename) => filename,
                Err(message) => {
                    respond_bad_request(&mut stream, &message);
                    return;
                }
            };
            let dest_subdir = match validate_dest_subdir(
                query.and_then(|q| query_param(q, "subdir")).as_deref(),
            ) {
                Ok(subdir) => subdir,
                Err(message) => {
                    respond_bad_request(&mut stream, &message);
                    return;
                }
            };
            let open_mode = match parse_open_param(query) {
                Ok(mode) => mode,
                Err(message) => {
                    respond_bad_request(&mut stream, &message);
                    return;
                }
            };
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::PushFile {
                request_id: req_id,
                dest_subdir,
                filename,
                data: body,
                open_mode,
                open_subdir: String::new(),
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

/// Explicit action targets: `targets=all` or a list of machine ids.
enum ParsedTargets {
    All,
    List(Vec<String>),
}

impl ParsedTargets {
    /// `None` for all-stations helpers in lan_server.
    fn as_option(&self) -> Option<&[String]> {
        match self {
            ParsedTargets::All => None,
            ParsedTargets::List(ids) => Some(ids),
        }
    }
}

fn parse_targets(query: Option<&str>) -> Result<ParsedTargets, ActionError> {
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
        return Ok(ParsedTargets::All);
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
    Ok(ParsedTargets::List(targets))
}

fn dispatch_packet(
    server: &TeacherServerHandle,
    query: Option<&str>,
    packet: &TeacherPacket,
) -> Result<usize, ActionError> {
    match parse_targets(query)? {
        ParsedTargets::All => server.send_to_all(packet).map_err(ActionError::server_error),
        ParsedTargets::List(targets) => {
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

fn respond_bad_request(stream: &mut TcpStream, message: &str) {
    let body = format!(r#"{{"ok":false,"error":"{}"}}"#, json_escape(message));
    let _ = write_http_response(
        stream,
        "400 Bad Request",
        "application/json; charset=utf-8",
        body.as_bytes(),
    );
}

fn packet_request_id(packet: &TeacherPacket) -> u64 {
    match packet {
        TeacherPacket::RemoteInput { request_id, .. }
        | TeacherPacket::SetBubble { request_id, .. }
        | TeacherPacket::ShowMessage { request_id, .. }
        | TeacherPacket::CancelCheckIn { request_id } => *request_id,
        _ => 0,
    }
}

fn parse_bool_param(query: Option<&str>, key: &str) -> Result<Option<bool>, String> {
    match query
        .and_then(|q| query_param(q, key))
        .map(|v| v.trim().to_ascii_lowercase())
        .as_deref()
    {
        None => Ok(None),
        Some("1" | "true" | "yes" | "on") => Ok(Some(true)),
        Some("0" | "false" | "no" | "off") => Ok(Some(false)),
        Some(_) => Err(format!("Invalid query parameter: {key}=true|false")),
    }
}

fn parse_u16_param(query: Option<&str>, key: &str) -> Result<Option<u16>, String> {
    match query.and_then(|q| query_param(q, key)) {
        None => Ok(None),
        Some(raw) => raw
            .trim()
            .parse::<u16>()
            .map(Some)
            .map_err(|_| format!("Invalid query parameter: {key} must be an integer 0..=65535")),
    }
}

fn check_text_len(field: &str, text: &str, max_chars: usize) -> Result<(), String> {
    if text.chars().count() > max_chars {
        return Err(format!(
            "Query parameter {field} exceeds {max_chars} characters"
        ));
    }
    Ok(())
}

/// Build a validated RemoteInput packet from query parameters.
/// kind: 1=move (request_id forced to 0), 2/3=button down/up, 4=wheel,
/// 5/6=key down/up, 7=text. x/y are permille 0..=1000, button 0..=2,
/// modifiers is a 4-bit mask (Shift/Ctrl/Alt/Win).
fn build_remote_input_packet(query: Option<&str>, request_id: u64) -> Result<TeacherPacket, String> {
    let kind = parse_u16_param(query, "kind")?
        .ok_or_else(|| "Missing required query parameter: kind (1..7)".to_string())?;
    if !(REMOTE_INPUT_MOVE as u16..=REMOTE_INPUT_TEXT as u16).contains(&kind) {
        return Err("Invalid query parameter: kind must be 1..7".to_string());
    }
    let kind = kind as u8;

    let x = parse_u16_param(query, "x")?;
    let y = parse_u16_param(query, "y")?;
    let needs_xy = matches!(
        kind,
        REMOTE_INPUT_MOVE | REMOTE_INPUT_BUTTON_DOWN | REMOTE_INPUT_BUTTON_UP | REMOTE_INPUT_WHEEL
    );
    if needs_xy && (x.is_none() || y.is_none()) {
        return Err("Missing required query parameters: x and y (permille 0..=1000)".to_string());
    }
    let x = x.unwrap_or(0);
    let y = y.unwrap_or(0);
    if x > 1000 || y > 1000 {
        return Err("Invalid query parameters: x and y must be permille 0..=1000".to_string());
    }

    let button = parse_u16_param(query, "button")?.unwrap_or(0);
    if button > 2 {
        return Err("Invalid query parameter: button must be 0 (left), 1 (right) or 2 (middle)".to_string());
    }

    let wheel = match query.and_then(|q| query_param(q, "wheel")) {
        None => 0i16,
        Some(raw) => raw
            .trim()
            .parse::<i16>()
            .map_err(|_| "Invalid query parameter: wheel must be an integer -32768..=32767".to_string())?,
    };
    if kind == REMOTE_INPUT_WHEEL && wheel == 0 {
        return Err("Missing or invalid query parameter: wheel must be non-zero for kind=4".to_string());
    }

    let key_code = parse_u16_param(query, "key")?
        .or(parse_u16_param(query, "key_code")?)
        .unwrap_or(0);
    if matches!(kind, REMOTE_INPUT_KEY_DOWN | REMOTE_INPUT_KEY_UP) && !(1..=255).contains(&key_code) {
        return Err("Missing or invalid query parameter: key (Windows virtual-key code 1..=255)".to_string());
    }

    let modifiers = parse_u16_param(query, "modifiers")?.unwrap_or(0);
    if modifiers > 0x0F {
        return Err("Invalid query parameter: modifiers must be a 4-bit mask 0..=15".to_string());
    }

    let text = query
        .and_then(|q| query_param(q, "text"))
        .unwrap_or_default();
    check_text_len("text", &text, MAX_REMOTE_INPUT_TEXT_CHARS)?;
    if kind == REMOTE_INPUT_TEXT && text.is_empty() {
        return Err("Missing required query parameter: text for kind=7".to_string());
    }

    Ok(TeacherPacket::RemoteInput {
        // Move is fire-and-forget at pointer rate: request_id 0, no ack.
        request_id: if kind == REMOTE_INPUT_MOVE { 0 } else { request_id },
        kind,
        x,
        y,
        button: button as u8,
        wheel,
        key_code,
        modifiers: modifiers as u8,
        text,
    })
}

/// Validated bubble parameters. `machine_number` is an override; when
/// absent each station keeps its persisted number (see lan_server
/// `send_bubble`). Chat defaults to off.
struct BubbleParams {
    enabled: bool,
    locked: bool,
    machine_number: Option<String>,
    chat_enabled: bool,
}

fn parse_bubble_params(query: Option<&str>) -> Result<BubbleParams, String> {
    let enabled = parse_bool_param(query, "enabled")?
        .ok_or_else(|| "Missing required query parameter: enabled=true|false".to_string())?;
    let locked = parse_bool_param(query, "locked")?.unwrap_or(false);
    let chat_enabled = parse_bool_param(query, "chat_enabled")?.unwrap_or(false);
    let machine_number = match query.and_then(|q| query_param(q, "machine_number")) {
        Some(raw) if !raw.trim().is_empty() => Some(validate_machine_number(&raw)?),
        _ => None,
    };
    Ok(BubbleParams {
        enabled,
        locked,
        machine_number,
        chat_enabled,
    })
}

/// Partial per-rule SafeGuard update; at least one rule must be present.
/// Unspecified rules keep each station's current state when merged in
/// lan_server `send_rules`.
#[derive(Debug, Default, PartialEq, Eq)]
struct RulesParams {
    internet_lock: Option<bool>,
    app_lock: Option<bool>,
    sensitive_keywords: Option<bool>,
    coccoc_lock: Option<bool>,
}

fn parse_rules_params(query: Option<&str>) -> Result<RulesParams, String> {
    let params = RulesParams {
        internet_lock: parse_bool_param(query, "internet_lock")?,
        app_lock: parse_bool_param(query, "app_lock")?,
        sensitive_keywords: parse_bool_param(query, "sensitive_keywords")?,
        coccoc_lock: parse_bool_param(query, "coccoc_lock")?,
    };
    if params == RulesParams::default() {
        return Err(
            "Missing query parameters: set at least one of internet_lock, app_lock, sensitive_keywords, coccoc_lock (true|false)"
                .to_string(),
        );
    }
    Ok(params)
}

/// Build a validated ShowMessage packet (`text` is required, title has a
/// teacher-friendly default).
fn build_message_packet(query: Option<&str>, request_id: u64) -> Result<TeacherPacket, String> {
    let text = query
        .and_then(|q| query_param(q, "text"))
        .unwrap_or_default();
    if text.trim().is_empty() {
        return Err("Missing required query parameter: text".to_string());
    }
    check_text_len("text", &text, MAX_SHOW_MESSAGE_TEXT_CHARS)?;
    let title = query
        .and_then(|q| query_param(q, "title"))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Thông báo từ giáo viên".to_string());
    check_text_len("title", &title, MAX_SHOW_MESSAGE_TITLE_CHARS)?;
    Ok(TeacherPacket::ShowMessage {
        request_id,
        title,
        text,
    })
}

/// Trần số MAC trong một yêu cầu bật máy qua mạng (phòng máy tối đa
/// 128 kết nối; 256 đủ cho cả phòng kể cả máy đang tắt).
const MAX_WOL_MACS: usize = 256;

/// Tên tệp gửi bài phải là một thành phần đường dẫn Windows an toàn
/// thuần túy: không thư mục/traversal, không ký tự cấm, không tên
/// thiết bị CON/NUL/COM1..., không chấm/khoảng trắng cuối tên.
fn validate_send_filename(raw: &str) -> Result<String, String> {
    // Không cắt khoảng trắng đầu/cuối lặng lẽ: tên gửi đi phải đúng
    // tên giáo viên chọn, không thành một tệp khác.
    let name = raw;
    if name.trim().is_empty() {
        return Err("Missing required query parameter: filename".to_string());
    }
    if name != name.trim() || !is_safe_path_component(name) {
        return Err(format!(
            "Tên tệp gửi bài không hợp lệ: '{raw}'. Thầy chọn tệp có tên thường (không chứa / \\ : * ? \" < > |, không trùng tên thiết bị Windows CON/NUL/COM1...) nhé."
        ));
    }
    Ok(name.to_string())
}

/// Thư mục đích trên máy học sinh (`subdir`, mặc định `BaiTap`): 1-10
/// thành phần tương đối an toàn, chuẩn hóa dấu phân cách thành `/`.
/// Chặn `..`, đường dẫn tuyệt đối/ổ đĩa/UNC và tên thiết bị Windows
/// ngay ở máy giáo viên thay vì trông chờ agent từ chối.
fn validate_dest_subdir(raw: Option<&str>) -> Result<String, String> {
    let raw = raw.map(str::trim).filter(|v| !v.is_empty());
    let Some(raw) = raw else {
        return Ok("BaiTap".to_string());
    };
    if raw.chars().count() > 512 {
        return Err("Thư mục đích gửi bài quá dài (tối đa 512 ký tự).".to_string());
    }
    let segments: Vec<&str> = raw.split(['/', '\\']).collect();
    if segments.is_empty() || segments.len() > 10 {
        return Err(format!(
            "Thư mục đích gửi bài không hợp lệ: '{raw}' (tối đa 10 cấp thư mục)."
        ));
    }
    let mut cleaned = Vec::with_capacity(segments.len());
    for segment in segments {
        let segment = segment.trim();
        if !is_safe_path_component(segment) {
            return Err(format!(
                "Thư mục đích gửi bài không hợp lệ: '{raw}'. Chỉ dùng thư mục tương đối an toàn, ví dụ BaiTap hoặc BaiTap/Nhom1."
            ));
        }
        cleaned.push(segment.to_string());
    }
    Ok(cleaned.join("/"))
}

/// Phân tích IPv4 nghiêm ngặt: 4 octet thập phân, không số 0 dẫn đầu
/// (tránh hiểu nhầm bát phân), không ký tự lạ.
fn parse_strict_ipv4(raw: &str) -> Option<[u8; 4]> {
    let parts: Vec<&str> = raw.trim().split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let mut octets = [0u8; 4];
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty()
            || part.len() > 3
            || !part.chars().all(|c| c.is_ascii_digit())
            || (part.len() > 1 && part.starts_with('0'))
        {
            return None;
        }
        octets[i] = part.parse().ok()?;
    }
    Some(octets)
}

/// Địa chỉ broadcast Wake-on-LAN: IPv4 thật trong mạng cục bộ/broadcast
/// toàn mạng. Chặn hostname, cổng chèn thêm, loopback, multicast và
/// 0.0.0.0 — gói WOL chỉ được phát trong LAN của phòng máy.
fn validate_wol_broadcast(raw: Option<&str>) -> Result<String, String> {
    let raw = raw.map(str::trim).filter(|v| !v.is_empty());
    let Some(raw) = raw else {
        return Ok("255.255.255.255".to_string());
    };
    let Some(octets) = parse_strict_ipv4(raw) else {
        return Err(format!(
            "Địa chỉ broadcast Wake-on-LAN không hợp lệ: '{raw}' (cần IPv4, ví dụ 255.255.255.255 hoặc 192.168.1.255)."
        ));
    };
    if octets[0] == 0 || octets[0] == 127 || (224..=239).contains(&octets[0]) {
        return Err(format!(
            "Địa chỉ broadcast Wake-on-LAN không hợp lệ: '{raw}' (không dùng loopback/multicast/0.x)."
        ));
    }
    Ok(format!(
        "{}.{}.{}.{}",
        octets[0], octets[1], octets[2], octets[3]
    ))
}

/// Subnet LAN cho khóa Internet: `AUTO` (agent tự suy) hoặc CIDR IPv4
/// nghiêm ngặt `a.b.c.d/prefix` với prefix 1..=32, chuẩn hóa về địa
/// chỉ mạng. `/0` bị từ chối vì nghĩa là toàn bộ Internet — khóa sẽ
/// vô hiệu. Chuỗi lạ không bao giờ được gửi xuống agent.
fn validate_lan_subnet(raw: Option<&str>) -> Result<String, String> {
    let raw = raw.map(str::trim).filter(|v| !v.is_empty());
    let Some(raw) = raw else {
        return Ok("AUTO".to_string());
    };
    if raw.eq_ignore_ascii_case("AUTO") {
        return Ok("AUTO".to_string());
    }
    let invalid = || {
        format!(
            "Subnet khóa Internet không hợp lệ: '{raw}' (cần AUTO hoặc CIDR IPv4, ví dụ 192.168.1.0/24)."
        )
    };
    let (ip_part, prefix_part) = raw.split_once('/').ok_or_else(invalid)?;
    if prefix_part.is_empty()
        || prefix_part.len() > 2
        || !prefix_part.chars().all(|c| c.is_ascii_digit())
        || (prefix_part.len() > 1 && prefix_part.starts_with('0'))
    {
        return Err(invalid());
    }
    let prefix: u32 = prefix_part.parse().map_err(|_| invalid())?;
    if prefix == 0 || prefix > 32 {
        return Err(invalid());
    }
    let octets = parse_strict_ipv4(ip_part).ok_or_else(invalid)?;
    let ip = u32::from_be_bytes(octets);
    let mask = u32::MAX << (32 - prefix);
    let network = (ip & mask).to_be_bytes();
    Ok(format!(
        "{}.{}.{}.{}/{}",
        network[0], network[1], network[2], network[3], prefix
    ))
}

/// Liệt kê tệp thường (không thư mục con, không symlink) trong thư mục
/// gửi bài giáo viên đã chọn, sắp xếp theo tên. Chưa chọn thư mục thì
/// danh sách rỗng; thư mục đã chọn không còn tồn tại thì lỗi rõ.
fn list_send_files(send_dir: &str) -> Result<Vec<(String, u64)>, String> {
    let dir = send_dir.trim();
    if dir.is_empty() {
        return Ok(Vec::new());
    }
    let entries = fs::read_dir(dir).map_err(|e| {
        format!("Không đọc được thư mục gửi bài '{dir}': {e}. Thầy chọn lại thư mục gửi bài nhé.")
    })?;
    let mut files: Vec<(String, u64)> = Vec::new();
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        // file_type() không đi theo symlink: liên kết bị bỏ qua, chỉ tệp
        // thường nằm thẳng trong thư mục đã chọn mới được liệt kê/gửi.
        if !file_type.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.is_empty() || name.chars().any(|c| c.is_control()) {
            continue;
        }
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        files.push((name, size));
        if files.len() >= 1_000 {
            break;
        }
    }
    files.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    Ok(files)
}

/// Đọc một tệp từ thư mục gửi đã chọn để gửi như `send-file`.
/// `filename` phải là tên tệp thuần một thành phần (chặn path traversal),
/// tệp phải là tệp thường không phải symlink, dung lượng tối đa như
/// giới hạn body của send-file (16 MB).
fn read_send_file(send_dir: &str, filename: &str) -> Result<(String, Vec<u8>), String> {
    let dir = send_dir.trim();
    if dir.is_empty() {
        return Err(
            "Chưa chọn thư mục gửi bài. Thầy chọn thư mục chứa tệp đề/bài tập trước nhé."
                .to_string(),
        );
    }
    let name = filename;
    if name != name.trim() || !is_safe_path_component(name) {
        return Err(format!(
            "Tên tệp không hợp lệ (chỉ tên tệp thuần trong thư mục gửi, chặn path traversal): '{filename}'"
        ));
    }
    let path = PathBuf::from(dir).join(name);
    let meta = fs::symlink_metadata(&path).map_err(|e| {
        format!("Không tìm thấy tệp '{name}' trong thư mục gửi bài '{dir}': {e}")
    })?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(format!(
            "Tệp '{name}' không phải tệp thường trong thư mục gửi bài (không gửi thư mục/liên kết)."
        ));
    }
    if meta.len() > MAX_HTTP_BODY_BYTES as u64 {
        return Err(format!(
            "Tệp '{name}' dung lượng {} bytes vượt giới hạn gửi {} bytes như send-file.",
            meta.len(),
            MAX_HTTP_BODY_BYTES
        ));
    }
    let data = fs::read(&path)
        .map_err(|e| format!("Không đọc được tệp '{name}' trong thư mục gửi bài: {e}"))?;
    if data.len() > MAX_HTTP_BODY_BYTES {
        return Err(format!(
            "Tệp '{name}' vượt giới hạn gửi {} bytes như send-file.",
            MAX_HTTP_BODY_BYTES
        ));
    }
    Ok((name.to_string(), data))
}

/// `?open=none|folder|file` cho gửi tệp/thư mục. Mặc định `folder`
/// (tương thích hành vi cũ: gửi xong mở thư mục chứa, chọn sẵn tệp).
fn parse_open_param(query: Option<&str>) -> Result<u8, String> {
    match query
        .and_then(|q| query_param(q, "open"))
        .map(|v| v.trim().to_ascii_lowercase())
        .as_deref()
    {
        None | Some("") | Some("folder") => Ok(PUSH_OPEN_FOLDER),
        Some("none") => Ok(PUSH_OPEN_NONE),
        Some("file") => Ok(PUSH_OPEN_FILE),
        Some(other) => Err(format!(
            "Tham số open không hợp lệ: '{other}'. Thầy chọn open=none (chỉ gửi), open=folder (gửi + mở thư mục chứa) hoặc open=file (gửi + mở file) nhé."
        )),
    }
}

/// Giới hạn an toàn khi gửi cả thư mục: đủ cho bài tập/Scratch/hình ảnh
/// một tiết học, chặn gửi nhầm thư mục khổng lồ làm nghẽn mạng LAN.
const MAX_SEND_FOLDER_FILES: usize = 500;
const MAX_SEND_FOLDER_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SEND_FOLDER_FILE_BYTES: u64 = 15 * 1024 * 1024;
const MAX_SEND_FOLDER_DEPTH: usize = 10;

#[derive(Debug)]
struct SendFolderFile {
    /// `BaiTap/<gốc>/<thư mục con...>` trên máy học sinh.
    dest_subdir: String,
    filename: String,
    data: Vec<u8>,
}

#[derive(Debug)]
struct SendFolderScan {
    root_name: String,
    files: Vec<SendFolderFile>,
    total_bytes: u64,
    skipped_symlinks: usize,
    skipped_empty_dirs: usize,
}

/// Quét đệ quy thư mục gửi đã chọn để gửi cả thư mục, giữ cấu trúc dưới
/// `Desktop\BaiTap\<tên thư mục gốc>\...` trên máy học sinh.
///
/// An toàn: không đi theo symlink/junction (bỏ qua và đếm), mọi thành
/// phần đường dẫn phải là tên Windows an toàn, chống trùng tên không
/// phân biệt hoa/thường (Windows), giới hạn số tệp/tổng dung lượng/
/// từng tệp/độ sâu. Lỗi tiếng Việt rõ ràng khi chưa chọn thư mục, thư
/// mục rỗng hoặc quá lớn — không gửi một phần rồi mới báo lỗi.
fn scan_send_folder(send_dir: &str) -> Result<SendFolderScan, String> {
    let dir = send_dir.trim();
    if dir.is_empty() {
        return Err(
            "Chưa chọn thư mục gửi bài. Thầy chọn thư mục chứa bài tập trước, rồi mới gửi cả thư mục nhé."
                .to_string(),
        );
    }
    let root = PathBuf::from(dir);
    let root_meta = fs::symlink_metadata(&root).map_err(|e| {
        format!("Không đọc được thư mục gửi bài '{dir}': {e}. Thầy chọn lại thư mục gửi bài nhé.")
    })?;
    if !root_meta.is_dir() {
        return Err(format!(
            "Thư mục gửi bài '{dir}' không phải thư mục. Thầy chọn lại thư mục chứa bài tập nhé."
        ));
    }
    let root_name = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !is_safe_path_component(&root_name) {
        return Err(format!(
            "Tên thư mục gốc '{root_name}' không dùng được làm thư mục đích trên máy học sinh. Thầy chọn một thư mục con có tên rõ ràng (không phải ổ đĩa gốc) nhé."
        ));
    }

    // (đường dẫn tuyệt đối, các thành phần tương đối từ gốc)
    let mut pending: Vec<(PathBuf, Vec<String>)> = vec![(root.clone(), Vec::new())];
    let mut found: Vec<(Vec<String>, PathBuf, u64)> = Vec::new();
    let mut skipped_symlinks = 0usize;
    let mut skipped_empty_dirs = 0usize;
    let mut total_bytes = 0u64;
    while let Some((current, rel_parts)) = pending.pop() {
        let entries = fs::read_dir(&current).map_err(|e| {
            format!("Không đọc được thư mục '{}': {e}", current.display())
        })?;
        let mut child_dirs = Vec::new();
        let mut has_file = false;
        for entry in entries {
            let entry = entry.map_err(|e| format!("Lỗi đọc thư mục gửi bài: {e}"))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let file_type = entry
                .file_type()
                .map_err(|e| format!("Lỗi đọc mục '{name}' trong thư mục gửi: {e}"))?;
            // file_type() không đi theo symlink: liên kết bị bỏ qua để
            // không gửi file ngoài thư mục đã chọn.
            if file_type.is_symlink() {
                skipped_symlinks += 1;
                continue;
            }
            if !is_safe_path_component(&name) {
                return Err(format!(
                    "Tên '{}' trong thư mục gửi không dùng được trên máy học sinh (ký tự đặc biệt/tên dành riêng của Windows). Thầy đổi tên rồi gửi lại nhé.",
                    entry.path().display()
                ));
            }
            let mut child_rel = rel_parts.clone();
            child_rel.push(name.clone());
            if file_type.is_dir() {
                if child_rel.len() > MAX_SEND_FOLDER_DEPTH {
                    return Err(format!(
                        "Thư mục gửi lồng quá sâu (hơn {MAX_SEND_FOLDER_DEPTH} cấp tại '{}'). Thầy chọn thư mục bài tập gọn hơn nhé.",
                        entry.path().display()
                    ));
                }
                child_dirs.push((entry.path(), child_rel));
            } else if file_type.is_file() {
                has_file = true;
                let size = entry
                    .metadata()
                    .map(|m| m.len())
                    .map_err(|e| format!("Lỗi đọc kích thước '{}': {e}", entry.path().display()))?;
                if size > MAX_SEND_FOLDER_FILE_BYTES {
                    return Err(format!(
                        "Tệp '{}' dung lượng {size} bytes vượt giới hạn {MAX_SEND_FOLDER_FILE_BYTES} bytes cho một tệp khi gửi cả thư mục. Thầy nén hoặc gửi riêng tệp nhỏ hơn nhé.",
                        entry.path().display()
                    ));
                }
                total_bytes = total_bytes.saturating_add(size);
                if total_bytes > MAX_SEND_FOLDER_TOTAL_BYTES {
                    return Err(format!(
                        "Cả thư mục gửi vượt giới hạn tổng {MAX_SEND_FOLDER_TOTAL_BYTES} bytes. Thầy chia nhỏ thư mục rồi gửi từng phần nhé."
                    ));
                }
                found.push((child_rel, entry.path(), size));
                if found.len() > MAX_SEND_FOLDER_FILES {
                    return Err(format!(
                        "Thư mục gửi có hơn {MAX_SEND_FOLDER_FILES} tệp. Thầy chia nhỏ thư mục rồi gửi từng phần nhé."
                    ));
                }
            }
            // Mục đặc biệt khác (không phải tệp/thư mục thường) bị bỏ qua.
        }
        if !rel_parts.is_empty() && !has_file && child_dirs.is_empty() {
            skipped_empty_dirs += 1;
        }
        pending.extend(child_dirs);
    }

    if found.is_empty() {
        return Err(format!(
            "Thư mục gửi bài '{dir}' đang trống (không có tệp nào{}). Thầy đặt bài tập vào thư mục rồi gửi lại nhé.",
            if skipped_symlinks > 0 {
                ", chỉ có liên kết symlink/junction bị bỏ qua"
            } else {
                ""
            }
        ));
    }
    // Thứ tự ổn định theo đường dẫn tương đối; chống trùng tên không
    // phân biệt hoa/thường vì Windows coi chúng là một.
    found.sort_by(|a, b| {
        a.0.join("/")
            .to_lowercase()
            .cmp(&b.0.join("/").to_lowercase())
    });
    for pair in found.windows(2) {
        if pair[0].0.join("/").eq_ignore_ascii_case(&pair[1].0.join("/")) {
            return Err(format!(
                "Thư mục gửi có hai tệp trùng tên không phân biệt hoa/thường ('{}'), Windows trên máy học sinh sẽ ghi đè nhau. Thầy đổi tên một tệp rồi gửi lại nhé.",
                pair[0].0.join("/")
            ));
        }
    }

    let mut files = Vec::with_capacity(found.len());
    let mut read_total = 0u64;
    for (rel_parts, path, _size) in found {
        let data = fs::read(&path)
            .map_err(|e| format!("Không đọc được tệp '{}': {e}", path.display()))?;
        if data.len() as u64 > MAX_SEND_FOLDER_FILE_BYTES {
            return Err(format!(
                "Tệp '{}' vượt giới hạn {MAX_SEND_FOLDER_FILE_BYTES} bytes cho một tệp khi gửi cả thư mục.",
                path.display()
            ));
        }
        read_total = read_total.saturating_add(data.len() as u64);
        if read_total > MAX_SEND_FOLDER_TOTAL_BYTES {
            return Err(format!(
                "Cả thư mục gửi vượt giới hạn tổng {MAX_SEND_FOLDER_TOTAL_BYTES} bytes. Thầy chia nhỏ thư mục rồi gửi từng phần nhé."
            ));
        }
        let filename = rel_parts.last().cloned().unwrap_or_default();
        let mut dest_parts = vec!["BaiTap".to_string(), root_name.clone()];
        dest_parts.extend(rel_parts[..rel_parts.len() - 1].iter().cloned());
        files.push(SendFolderFile {
            dest_subdir: dest_parts.join("/"),
            filename,
            data,
        });
    }
    Ok(SendFolderScan {
        root_name,
        files,
        total_bytes: read_total,
        skipped_symlinks,
        skipped_empty_dirs,
    })
}

pub fn serialize_class_log_json(entries: &[ClassLogEntry]) -> String {
    let rows: Vec<String> = entries
        .iter()
        .map(|e| {
            format!(
                r#"{{"time":"{}","type":"{}","text":"{}"}}"#,
                json_escape(&e.time),
                json_escape(&e.kind),
                json_escape(&e.text)
            )
        })
        .collect();
    format!(r#"{{"entries":[{}]}}"#, rows.join(","))
}

/// Open a server-derived folder in Windows Explorer. Returns whether a
/// folder window was actually launched (false on non-Windows builds and
/// in unit tests, where the path is still reported to the UI). Explorer
/// exits with code 1 even on success, so only spawn errors are failures.
/// Tests must never launch a real Explorer window: on a Windows CI runner
/// it can hold the collected-files directory open and pollute the run,
/// while the route/path-derivation behaviour under test is identical.
fn open_folder_in_explorer(path: &std::path::Path) -> Result<bool, String> {
    #[cfg(all(windows, not(test)))]
    {
        std::process::Command::new("explorer")
            .arg(path)
            .spawn()
            .map(|_| true)
            .map_err(|e| format!("Không mở được Explorer cho '{}': {e}", path.display()))
    }
    #[cfg(any(not(windows), test))]
    {
        let _ = path;
        Ok(false)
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
    write_http_response_with_headers(stream, status, content_type, body, &[])
}

/// Same as `write_http_response`, plus caller-supplied headers (used for
/// the CSV download `Content-Disposition`). Header names/values are always
/// server-built here, never copied from the request.
fn write_http_response_with_headers(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
    extra_headers: &[(&str, &str)],
) -> io::Result<()> {
    // No Access-Control-Allow-* headers: cross-origin pages must not be able
    // to call this bridge. CSP keeps the inline-script UI working while
    // blocking objects, base-uri hijacking and framing.
    let mut extra = String::new();
    for (name, value) in extra_headers {
        extra.push_str(&format!("{name}: {value}\r\n"));
    }
    let header = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         {extra}\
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

/// `?date=YYYY-MM-DD` for the attendance/activity endpoints; defaults to
/// today (local) when omitted or empty. Validity is checked by the store.
fn query_date(query: Option<&str>) -> String {
    query
        .and_then(|q| query_param(q, "date"))
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| LocalDateTime::now_local().date)
}

fn serialize_attendance_entry_json(e: &AttendanceEntry) -> String {
    format!(
        r#"{{"id":"{}","room":"{}","class_name":"{}","date":"{}","period":"{}","machine_id":"{}","machine_number":"{}","user_name":"{}","student_name":"{}","checked_at":"{}","updated_at":"{}"}}"#,
        json_escape(&e.id),
        json_escape(&e.room),
        json_escape(&e.class_name),
        json_escape(&e.date),
        json_escape(&e.period),
        json_escape(&e.machine_id),
        json_escape(&e.machine_number),
        json_escape(&e.user_name),
        json_escape(&e.student_name),
        json_escape(&e.checked_at),
        json_escape(&e.updated_at),
    )
}

pub fn serialize_attendance_json(date: &str, entries: &[AttendanceEntry]) -> String {
    let rows: Vec<String> = entries.iter().map(serialize_attendance_entry_json).collect();
    format!(
        r#"{{"date":"{}","entries":[{}]}}"#,
        json_escape(date),
        rows.join(",")
    )
}

pub fn serialize_activity_json(date: &str, entries: &[ActivityEntry]) -> String {
    let rows: Vec<String> = entries
        .iter()
        .map(|e| {
            format!(
                r#"{{"at":"{}","room":"{}","machine_id":"{}","machine_number":"{}","student_name":"{}","kind":"{}","detail":"{}"}}"#,
                json_escape(&e.at),
                json_escape(&e.room),
                json_escape(&e.machine_id),
                json_escape(&e.machine_number),
                json_escape(&e.student_name),
                json_escape(&e.kind),
                json_escape(&e.detail),
            )
        })
        .collect();
    format!(
        r#"{{"date":"{}","entries":[{}]}}"#,
        json_escape(date),
        rows.join(",")
    )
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
            r#"{{"machine_id":"{}","hostname":"{}","student_name":"{}","user_name":"{}","mac_address":"{}","peer_addr":"{}","active_app":"{}","window_title":"{}","cpu_pct":{},"ram_pct":{},"locked":{},"running_apps":{},"has_thumb":{},"thumb_size":{},"thumb_format":"{}","thumb_seq":{},"violations_count":{},"collected_files":{},"last_ack":{},"hand":{},"help":{},"done":{},"student_message":"{}","student_event_at":"{}","checkin_pending":{},"collected_dir":"{}","last_collect_summary":"{}","machine_number":"{}","bubble_enabled":{},"bubble_locked":{},"chat_enabled":{},"internet_lock":{},"app_lock":{},"sensitive_keywords":{},"coccoc_lock":{},"usb_locked":{},"usb_lock_error":"{}"}}"#,
            json_escape(&st.machine_id),
            json_escape(&st.hostname),
            json_escape(&st.student_name),
            json_escape(&st.user_name),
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
            st.hand,
            st.help,
            st.done,
            json_escape(&st.student_message),
            json_escape(&st.student_event_at),
            st.checkin_pending,
            json_escape(&st.collected_dir),
            json_escape(&st.last_collect_summary),
            json_escape(&st.machine_number),
            st.bubble_enabled,
            st.bubble_locked,
            st.chat_enabled,
            st.internet_lock,
            st.app_lock,
            st.sensitive_keywords,
            st.coccoc_lock,
            st.usb_locked,
            json_escape(&st.usb_lock_error),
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

    #[test]
    fn send_file_and_subdir_validation_rejects_traversal_and_devices() {
        assert_eq!(validate_send_filename("DeThi.docx").unwrap(), "DeThi.docx");
        assert_eq!(validate_send_filename("Bài 1.pdf").unwrap(), "Bài 1.pdf");
        for bad in [
            "",
            "../evil.exe",
            "a/b.docx",
            "a\\b.docx",
            "CON",
            "con.txt",
            "NUL.docx",
            "COM1",
            "ten.",
            "ten ",
            " Bài 1.pdf ",
            "a:b.docx",
            "..",
        ] {
            assert!(validate_send_filename(bad).is_err(), "{bad:?}");
        }
        assert_eq!(validate_dest_subdir(None).unwrap(), "BaiTap");
        assert_eq!(validate_dest_subdir(Some("")).unwrap(), "BaiTap");
        assert_eq!(validate_dest_subdir(Some("BaiTap")).unwrap(), "BaiTap");
        assert_eq!(
            validate_dest_subdir(Some("BaiTap\\Nhom1")).unwrap(),
            "BaiTap/Nhom1"
        );
        for bad in [
            "../NopBai",
            "BaiTap/../NopBai",
            "/BaiTap",
            "C:/BaiTap",
            "\\\\server\\share",
            "CON",
            "BaiTap/NUL",
            "BaiTap//Nhom1",
            ".",
        ] {
            assert!(validate_dest_subdir(Some(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn wol_broadcast_and_lan_subnet_validation() {
        assert_eq!(validate_wol_broadcast(None).unwrap(), "255.255.255.255");
        assert_eq!(
            validate_wol_broadcast(Some("192.168.1.255")).unwrap(),
            "192.168.1.255"
        );
        for bad in [
            "evil.example.com",
            "255.255.255.255:9",
            "127.0.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "192.168.01.255",
            "999.1.1.1",
            "192.168.1",
        ] {
            assert!(validate_wol_broadcast(Some(bad)).is_err(), "{bad}");
        }

        assert_eq!(validate_lan_subnet(None).unwrap(), "AUTO");
        assert_eq!(validate_lan_subnet(Some("auto")).unwrap(), "AUTO");
        assert_eq!(
            validate_lan_subnet(Some("192.168.1.10/24")).unwrap(),
            "192.168.1.0/24"
        );
        assert_eq!(
            validate_lan_subnet(Some("10.0.0.0/8")).unwrap(),
            "10.0.0.0/8"
        );
        for bad in [
            "0.0.0.0/0",
            "192.168.1.0/33",
            "192.168.1.0",
            "192.168.1.0/024",
            "192.168.01.0/24",
            "evil;rm",
            "192.168.1.0/24;evil",
            "AUTO/24",
        ] {
            assert!(validate_lan_subnet(Some(bad)).is_err(), "{bad}");
        }
    }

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
        // Skip the automatic SetBubble pushed on connect.
        let pkt = loop {
            let frame = read_frame(&mut agent).unwrap();
            let pkt = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
            if !matches!(pkt, TeacherPacket::SetBubble { .. }) {
                break pkt;
            }
        };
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

    #[test]
    fn new_action_packet_validation() {
        // RemoteInput: move forces request_id 0, others keep it.
        let mv = build_remote_input_packet(Some("kind=1&x=500&y=250&targets=MAY01"), 77).unwrap();
        assert_eq!(
            mv,
            TeacherPacket::RemoteInput {
                request_id: 0, kind: 1, x: 500, y: 250, button: 0,
                wheel: 0, key_code: 0, modifiers: 0, text: String::new(),
            }
        );
        let key = build_remote_input_packet(Some("kind=5&key=65&modifiers=3"), 78).unwrap();
        assert!(matches!(key, TeacherPacket::RemoteInput { request_id: 78, key_code: 65, modifiers: 3, .. }));
        let txt = build_remote_input_packet(Some("kind=7&text=Hello%20class"), 79).unwrap();
        assert!(matches!(txt, TeacherPacket::RemoteInput { kind: 7, ref text, .. } if text == "Hello class"));
        // Invalid inputs are rejected, never clamped silently.
        for bad in [
            "x=1&y=2",                    // missing kind
            "kind=0&x=1&y=2",
            "kind=8&x=1&y=2",
            "kind=1&x=1001&y=2",          // permille out of range
            "kind=1&y=2",                 // missing x for move
            "kind=2&x=1&y=2&button=3",
            "kind=4&x=1&y=2&wheel=0",
            "kind=4&x=1&y=2&wheel=abc",
            "kind=5",                     // missing key
            "kind=5&key=0",
            "kind=5&key=65&modifiers=16",
            "kind=7",                     // missing text
            "kind=abc&x=1&y=2",
        ] {
            assert!(build_remote_input_packet(Some(bad), 1).is_err(), "must reject: {bad}");
        }
        let long_text = format!("kind=7&text={}", "a".repeat(MAX_REMOTE_INPUT_TEXT_CHARS + 1));
        assert!(build_remote_input_packet(Some(&long_text), 1).is_err());

        // Bubble: enabled required, machine number validated, chat off by default.
        assert!(parse_bubble_params(Some("locked=true")).is_err());
        assert!(parse_bubble_params(Some("enabled=maybe")).is_err());
        assert!(parse_bubble_params(Some("enabled=true&chat_enabled=maybe")).is_err());
        assert!(parse_bubble_params(Some("enabled=true&machine_number=07%3Cscript%3E")).is_err());
        let bubble = parse_bubble_params(Some("enabled=true&locked=true&machine_number=07&chat_enabled=true")).unwrap();
        assert!(bubble.enabled && bubble.locked && bubble.chat_enabled);
        assert_eq!(bubble.machine_number.as_deref(), Some("07"));
        let bubble = parse_bubble_params(Some("enabled=false")).unwrap();
        assert!(!bubble.enabled && !bubble.locked && !bubble.chat_enabled && bubble.machine_number.is_none());
        let long_number = format!("enabled=true&machine_number={}", "7".repeat(21));
        assert!(parse_bubble_params(Some(&long_number)).is_err());

        // Rules: at least one rule, each boolean.
        assert!(parse_rules_params(Some("targets=all")).is_err());
        assert!(parse_rules_params(Some("app_lock=maybe")).is_err());
        let rules = parse_rules_params(Some("internet_lock=true&sensitive_keywords=false")).unwrap();
        assert_eq!(rules.internet_lock, Some(true));
        assert_eq!(rules.sensitive_keywords, Some(false));
        assert_eq!(rules.app_lock, None);

        // Message: text required, title defaults.
        assert!(build_message_packet(Some("title=Hi"), 1).is_err());
        assert!(build_message_packet(Some("text=%20%20"), 1).is_err());
        let msg = build_message_packet(Some("text=Chao%20ca%20lop"), 6).unwrap();
        assert!(matches!(msg, TeacherPacket::ShowMessage { ref title, ref text, .. }
            if title == "Thông báo từ giáo viên" && text == "Chao ca lop"));
        let long_title = format!("text=x&title={}", "a".repeat(MAX_SHOW_MESSAGE_TITLE_CHARS + 1));
        assert!(build_message_packet(Some(&long_title), 1).is_err());
    }

    #[test]
    fn classroom_action_apis_dispatch_and_validate() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("qlpm_http_classroom_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let html_path = dir.join("index.html");
        fs::write(&html_path, "<html><head></head><body><script>const T=\"__QLPM_TOKEN__\";</script></body></html>").unwrap();
        let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
        let tcp_port = server.bound_tcp_port();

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
            student_name: "HS MAY01".into(),
            mac_address: "AA:BB:CC:DD:EE:11".into(),
            agent_nonce: agent_nonce.clone(),
            proof: agent_proof(TEST_SECRET, &agent_nonce, &server_nonce, "MAY01"),
        }
        .write_to(&mut agent)
        .unwrap();
        agent.flush().unwrap();
        assert!(matches!(TeacherPacket::read_from(&mut agent).unwrap(), TeacherPacket::Welcome { accepted: true, .. }));
        let mut session = SecureSession::new(TEST_SECRET, &agent_nonce, &server_nonce, false);
        let recv_teacher = |agent: &mut TcpStream, session: &mut SecureSession| loop {
            // Skip the automatic SetBubble pushed on (re)connect.
            let frame = read_frame(agent).unwrap();
            let packet = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
            if !matches!(packet, TeacherPacket::SetBubble { .. }) {
                break packet;
            }
        };
        let recv_any = |agent: &mut TcpStream, session: &mut SecureSession| {
            let frame = read_frame(agent).unwrap();
            TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap()
        };
        for _ in 0..500 {
            if server.connected_stations().len() == 1 { break; }
            thread::sleep(Duration::from_millis(10));
        }

        let (http_port, http_shutdown) =
            start_http_bridge("127.0.0.1:0", server.clone(), html_path, None, None).unwrap();
        let index_resp = String::from_utf8_lossy(&http_request(
            http_port,
            format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n").as_bytes(),
        ))
        .into_owned();
        let token = index_resp
            .split("const T=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .expect("token embedded")
            .to_string();

        // Stations JSON carries the new classroom fields with defaults.
        let stations = authed_request(http_port, &token, "GET", "/api/stations", b"");
        for field in [
            "\"hand\":false", "\"help\":false", "\"done\":false",
            "\"student_message\":\"\"", "\"student_event_at\":\"\"",
            "\"checkin_pending\":false", "\"collected_dir\":\"\"",
            "\"last_collect_summary\":\"\"",
        ] {
            assert!(stations.contains(field), "stations missing {field}: {stations}");
        }

        // Check-in then cancel toggles checkin_pending.
        let resp = authed_request(http_port, &token, "POST", "/api/action/checkin?targets=MAY01", b"");
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        assert!(matches!(recv_teacher(&mut agent, &mut session), TeacherPacket::RequestCheckIn { .. }));
        let stations = authed_request(http_port, &token, "GET", "/api/stations", b"");
        assert!(stations.contains("\"checkin_pending\":true"), "{stations}");
        let resp = authed_request(http_port, &token, "POST", "/api/action/checkin-cancel?targets=MAY01", b"");
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        assert!(matches!(recv_teacher(&mut agent, &mut session), TeacherPacket::CancelCheckIn { .. }));
        let stations = authed_request(http_port, &token, "GET", "/api/stations", b"");
        assert!(stations.contains("\"checkin_pending\":false"), "{stations}");
        // Targets stay mandatory for the new actions too.
        let resp = authed_request(http_port, &token, "POST", "/api/action/checkin-cancel", b"");
        assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");

        // Remote input move: request_id 0 in response and packet.
        let resp = authed_request(
            http_port, &token, "POST",
            "/api/action/remote-input?kind=1&x=500&y=500&targets=MAY01", b"",
        );
        assert!(resp.contains("\"request_id\":0"), "{resp}");
        assert!(matches!(
            recv_teacher(&mut agent, &mut session),
            TeacherPacket::RemoteInput { request_id: 0, kind: 1, x: 500, y: 500, .. }
        ));
        let resp = authed_request(
            http_port, &token, "POST",
            "/api/action/remote-input?kind=9&x=1&y=2&targets=MAY01", b"",
        );
        assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");

        // Machine number: exactly one target, persisted, pushed to station.
        let resp = authed_request(
            http_port, &token, "POST",
            "/api/action/machine-number?number=07&targets=all", b"",
        );
        assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
        let resp = authed_request(
            http_port, &token, "POST",
            "/api/action/machine-number?number=07&targets=MAY01", b"",
        );
        assert!(resp.contains("\"machine_number\":\"07\""), "{resp}");
        assert!(resp.contains("\"saved\":true"), "{resp}");
        // Bubble + message dispatch. Bubble keeps the assigned number when
        // machine_number is not given, and can open chat.
        let resp = authed_request(
            http_port, &token, "POST",
            "/api/action/bubble?enabled=true&locked=true&chat_enabled=true&targets=MAY01", b"",
        );
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        let stations = authed_request(http_port, &token, "GET", "/api/stations", b"");
        for field in [
            "\"machine_number\":\"07\"", "\"bubble_enabled\":true",
            "\"bubble_locked\":true", "\"chat_enabled\":true",
            "\"internet_lock\":false", "\"app_lock\":true",
            "\"sensitive_keywords\":true", "\"coccoc_lock\":true",
        ] {
            assert!(stations.contains(field), "stations missing {field}: {stations}");
        }
        // Hand-clear sends a confirmation ShowMessage.
        let resp = authed_request(
            http_port, &token, "POST", "/api/action/hand-clear?targets=MAY01", b"",
        );
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        // Partial rules update: every rule toggles via SetRules tag 118,
        // unspecified rules keep the station's current state.
        let resp = authed_request(
            http_port, &token, "POST",
            "/api/action/rules?internet_lock=true&app_lock=false&sensitive_keywords=false&coccoc_lock=false&targets=MAY01", b"",
        );
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        let stations = authed_request(http_port, &token, "GET", "/api/stations", b"");
        assert!(stations.contains("\"internet_lock\":true"), "{stations}");
        assert!(stations.contains("\"app_lock\":false"), "{stations}");
        assert!(stations.contains("\"sensitive_keywords\":false"), "{stations}");
        assert!(stations.contains("\"coccoc_lock\":false"), "{stations}");
        // Partial re-enable keeps the other rules as they were.
        let resp = authed_request(
            http_port, &token, "POST",
            "/api/action/rules?app_lock=true&targets=MAY01", b"",
        );
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        let stations = authed_request(http_port, &token, "GET", "/api/stations", b"");
        assert!(stations.contains("\"app_lock\":true"), "{stations}");
        assert!(stations.contains("\"internet_lock\":true"), "{stations}");
        assert!(stations.contains("\"coccoc_lock\":false"), "{stations}");
        let resp = authed_request(
            http_port, &token, "POST", "/api/action/rules?targets=MAY01", b"",
        );
        assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
        // Drain queued packets: number push, bubble, hand-clear
        // confirmation, rules x2 (auto-bubble was skipped earlier).
        let mut seen = Vec::new();
        for _ in 0..5 {
            seen.push(format!("{:?}", recv_any(&mut agent, &mut session)));
        }
        let seen = seen.join(" | ");
        assert!(seen.contains("machine_number: \"07\""), "{seen}");
        assert!(seen.contains("chat_enabled: true"), "{seen}");
        assert!(seen.contains("ShowMessage"), "{seen}");
        assert!(seen.contains("SetRules"), "{seen}");
        let resp = authed_request(
            http_port, &token, "POST",
            "/api/action/message?title=Thong%20bao&text=Chao%20ca%20lop&targets=all", b"",
        );
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        assert!(matches!(
            recv_teacher(&mut agent, &mut session),
            TeacherPacket::ShowMessage { ref text, .. } if text == "Chao ca lop"
        ));
        let resp = authed_request(http_port, &token, "POST", "/api/action/message?targets=MAY01", b"");
        assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");

        // Open-collected: server-derived BaiDaThu root, client path ignored.
        let resp = authed_request(
            http_port, &token, "POST",
            "/api/action/open-collected?path=/etc/passwd", b"",
        );
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        assert!(resp.contains("BaiDaThu"), "{resp}");
        assert!(!resp.contains("/etc/passwd"), "{resp}");
        assert!(dir.join("BaiDaThu").is_dir());

        // New routes still require the token.
        let resp = authed_request(http_port, "deadbeef", "POST", "/api/action/open-collected", b"");
        assert!(resp.starts_with("HTTP/1.1 401"), "{resp}");

        http_shutdown.store(true, Ordering::SeqCst);
        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }
    #[test]
    fn paths_settings_send_files_usb_lock_and_exam_collect_api() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("qlpm_http_paths_{nanos}"));
        let send_dir = dir.join("DeThi");
        let collect_dir = dir.join("BaiKiemTra");
        fs::create_dir_all(send_dir.join("ThuMucCon")).unwrap();
        fs::write(send_dir.join("De_Le.txt"), b"de le").unwrap();
        fs::write(send_dir.join("De_Chan.txt"), b"de chan!").unwrap();
        fs::write(send_dir.join("ThuMucCon").join("An.txt"), b"an").unwrap();
        let html_path = dir.join("index.html");
        fs::write(&html_path, "<html><head></head><body><script>const T=\"__QLPM_TOKEN__\";</script></body></html>").unwrap();
        let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
        let tcp_port = server.bound_tcp_port();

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
            student_name: "HS MAY01".into(),
            mac_address: "AA:BB:CC:DD:EE:11".into(),
            agent_nonce: agent_nonce.clone(),
            proof: agent_proof(TEST_SECRET, &agent_nonce, &server_nonce, "MAY01"),
        }
        .write_to(&mut agent)
        .unwrap();
        agent.flush().unwrap();
        assert!(matches!(TeacherPacket::read_from(&mut agent).unwrap(), TeacherPacket::Welcome { accepted: true, .. }));
        let mut session = SecureSession::new(TEST_SECRET, &agent_nonce, &server_nonce, false);
        let recv_teacher = |agent: &mut TcpStream, session: &mut SecureSession| loop {
            let frame = read_frame(agent).unwrap();
            let packet = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
            if !matches!(packet, TeacherPacket::SetBubble { .. }) {
                break packet;
            }
        };
        for _ in 0..500 {
            if server.connected_stations().len() == 1 { break; }
            thread::sleep(Duration::from_millis(10));
        }

        let (http_port, http_shutdown) =
            start_http_bridge("127.0.0.1:0", server.clone(), html_path.clone(), None, None).unwrap();
        let index_resp = String::from_utf8_lossy(&http_request(
            http_port,
            format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n").as_bytes(),
        ))
        .into_owned();
        let token = index_resp
            .split("const T=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .expect("token embedded")
            .to_string();
        let enc = |p: &PathBuf| {
            p.to_string_lossy()
                .replace('%', "%25")
                .replace('\\', "%5C")
                .replace(' ', "%20")
                .replace('&', "%26")
        };

        // Mặc định: send rỗng, collect là server_data/BaiDaThu (dir/BaiDaThu).
        let resp = authed_request(http_port, &token, "GET", "/api/settings/paths", b"");
        assert!(resp.contains("\"send_dir\":\"\""), "{resp}");
        assert!(resp.contains("BaiDaThu"), "{resp}");
        let resp = authed_request(http_port, &token, "GET", "/api/send-files", b"");
        assert!(resp.contains("\"files\":[]"), "{resp}");

        // Đường dẫn tương đối bị từ chối; tuyệt đối được lưu bền vững.
        let resp = authed_request(http_port, &token, "POST", "/api/settings/paths?send_dir=tuong-doi", b"");
        assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
        let resp = authed_request(
            http_port, &token, "POST",
            &format!(
                "/api/settings/paths?send_dir={}&collect_dir={}",
                enc(&send_dir),
                enc(&collect_dir)
            ),
            b"",
        );
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        assert!(collect_dir.is_dir(), "collect_dir được tạo để kiểm chứng ghi được");
        assert!(dir.join("teacher_paths.conf").is_file());

        // Liệt kê chỉ tệp thường thẳng trong send_dir, kèm dung lượng.
        let resp = authed_request(http_port, &token, "GET", "/api/send-files", b"");
        assert!(resp.contains("\"name\":\"De_Chan.txt\",\"size\":8"), "{resp}");
        assert!(resp.contains("\"name\":\"De_Le.txt\",\"size\":5"), "{resp}");
        assert!(!resp.contains("An.txt"), "không liệt kê thư mục con: {resp}");

        // Gửi từ thư mục: PushFile đúng nội dung; traversal bị chặn.
        let resp = authed_request(
            http_port, &token, "POST",
            "/api/action/send-from-folder?filename=De_Le.txt&targets=MAY01", b"",
        );
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        match recv_teacher(&mut agent, &mut session) {
            TeacherPacket::PushFile { filename, data, dest_subdir, .. } => {
                assert_eq!(filename, "De_Le.txt");
                assert_eq!(data, b"de le");
                assert_eq!(dest_subdir, "BaiTap");
            }
            other => panic!("Expected PushFile, got {other:?}"),
        }
        for bad in ["..%2Fteacher_paths.conf", "ThuMucCon%2FAn.txt", "KhongCo.txt"] {
            let resp = authed_request(
                http_port, &token, "POST",
                &format!("/api/action/send-from-folder?filename={bad}&targets=MAY01"),
                b"",
            );
            assert!(resp.starts_with("HTTP/1.1 400"), "{bad}: {resp}");
        }

        // Khóa USB: thiếu locked/targets là 400; đúng thì SetUsbLock tới agent.
        let resp = authed_request(http_port, &token, "POST", "/api/action/usb-lock?targets=MAY01", b"");
        assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
        let resp = authed_request(http_port, &token, "POST", "/api/action/usb-lock?locked=true", b"");
        assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
        let resp = authed_request(
            http_port, &token, "POST",
            "/api/action/usb-lock?locked=true&targets=MAY01", b"",
        );
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        assert!(matches!(
            recv_teacher(&mut agent, &mut session),
            TeacherPacket::SetUsbLock { locked: true, .. }
        ));
        // Stations JSON có usb_locked/usb_lock_error.
        let stations = authed_request(http_port, &token, "GET", "/api/stations", b"");
        assert!(stations.contains("\"usb_locked\":false"), "{stations}");
        assert!(stations.contains("\"usb_lock_error\":\"\""), "{stations}");

        // Thu kiểm tra qua HTTP: exam=1 đăng ký phiên hai pha.
        let resp = authed_request(
            http_port, &token, "POST",
            "/api/action/collect?exam=1&targets=MAY01", b"",
        );
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        let collect_id = match recv_teacher(&mut agent, &mut session) {
            TeacherPacket::CollectFiles { request_id, source_dir, .. } => {
                assert_eq!(source_dir, "NopBai");
                request_id
            }
            other => panic!("Expected CollectFiles, got {other:?}"),
        };
        let send_agent = |agent: &mut TcpStream, session: &mut SecureSession, pkt: &AgentPacket| {
            let sealed = session.seal(&pkt.encode());
            write_frame(agent, &sealed).unwrap();
            agent.flush().unwrap();
        };
        send_agent(&mut agent, &mut session, &AgentPacket::FileCollected {
            request_id: collect_id,
            relative_path: "BaiLam.txt".into(),
            data: b"bai lam".to_vec(),
        });
        send_agent(&mut agent, &mut session, &AgentPacket::ActionAck {
            request_id: collect_id,
            ok: true,
            summary: "Đã thu 1 tệp (7 bytes) từ 'NopBai'".into(),
        });
        // Pha 2: gói xóa đúng tệp đã thu, bài lưu dưới collect_dir đã chọn.
        match recv_teacher(&mut agent, &mut session) {
            TeacherPacket::DeleteCollectedFiles { relative_paths, .. } => {
                assert_eq!(relative_paths, vec!["BaiLam.txt"]);
            }
            other => panic!("Expected DeleteCollectedFiles, got {other:?}"),
        }
        let mut found = false;
        for room in fs::read_dir(&collect_dir).unwrap().flatten() {
            for date in fs::read_dir(room.path()).unwrap().flatten() {
                for sess in fs::read_dir(date.path()).unwrap().flatten() {
                    if sess.path().join("BaiLam.txt").is_file() {
                        found = true;
                    }
                }
            }
        }
        assert!(found, "bài thu phải nằm dưới collect_dir/<phòng>/<ngày>/<giờ>_MAY01");

        // pick-folder: kind sai là 400; ngoài Windows lỗi rõ 501 + đủ trường.
        let resp = authed_request(http_port, &token, "POST", "/api/action/pick-folder?kind=sai", b"");
        assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
        #[cfg(not(windows))]
        {
            let resp = authed_request(http_port, &token, "POST", "/api/action/pick-folder?kind=send", b"");
            assert!(resp.starts_with("HTTP/1.1 501"), "{resp}");
            assert!(resp.contains("\"ok\":false"), "{resp}");
            assert!(resp.contains("\"path\":\"\""), "{resp}");
            assert!(resp.contains("Windows"), "{resp}");
        }

        http_shutdown.store(true, Ordering::SeqCst);
        server.shutdown();

        // Khởi động lại server cùng data_dir: lựa chọn thư mục còn nguyên.
        let server2 = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
        let settings = server2.paths_settings();
        assert_eq!(settings.send_dir, send_dir.to_string_lossy().into_owned());
        assert_eq!(settings.collect_dir, collect_dir.to_string_lossy().into_owned());
        server2.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn attendance_and_activity_log_apis_contract_auth_and_csv_export() {
        use crate::records::{ActivityEntry, LocalDateTime, RecordsStore};
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("qlpm_http_records_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let html_path = dir.join("index.html");
        fs::write(
            &html_path,
            "<!doctype html><html><head><title>QLPM</title></head><body><script>const T=\"__QLPM_TOKEN__\";</script></body></html>",
        )
        .unwrap();

        // Seed one attendance row + one activity row on disk.
        let store = RecordsStore::new(dir.clone());
        let entry = store
            .record_checkin(
                "Phòng Tin 1", "MAY01", "07", "HS07", "Nguyen Van A", "7A9",
                &LocalDateTime::new("2026-12-27", "08:58:00").unwrap(),
            )
            .unwrap();
        store
            .append_activity(&ActivityEntry {
                at: "2026-12-27T08:59:00".into(),
                room: "Phòng Tin 1".into(),
                machine_id: "MAY01".into(),
                machine_number: "07".into(),
                student_name: "Nguyen Van A (7A9)".into(),
                kind: "hand-raise".into(),
                detail: "✋ Giơ tay".into(),
            })
            .unwrap();

        let server = TeacherServer::start_with_room_name(
            "127.0.0.1", 0, 0, TEST_SECRET.into(), "Phòng Tin 1".into(), dir.clone(),
        )
        .unwrap();
        let (http_port, http_shutdown) =
            start_http_bridge("127.0.0.1:0", server.clone(), html_path, None, None).unwrap();
        let index_resp = String::from_utf8_lossy(&http_request(
            http_port,
            format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        ))
        .into_owned();
        let token = index_resp
            .split("const T=\"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .expect("token embedded in HTML")
            .to_string();

        // Token required, same as every other /api/* route.
        let resp = authed_request(http_port, "deadbeef", "GET", "/api/attendance?date=2026-12-27", b"");
        assert!(resp.starts_with("HTTP/1.1 401"), "{resp}");
        let resp = authed_request(http_port, "deadbeef", "GET", "/api/activity-log/export?date=2026-12-27", b"");
        assert!(resp.starts_with("HTTP/1.1 401"), "{resp}");

        // Attendance list: exact contract fields.
        let resp = authed_request(http_port, &token, "GET", "/api/attendance?date=2026-12-27", b"");
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        for field in [
            r#""date":"2026-12-27""#, r#""entries":["#, r#""room":"Phòng Tin 1""#,
            r#""class_name":"7A9""#, r#""period":"Tiết 3 (sáng)""#, r#""machine_id":"MAY01""#,
            r#""machine_number":"07""#, r#""user_name":"HS07""#,
            r#""student_name":"Nguyen Van A""#, r#""checked_at":"2026-12-27T08:58:00""#,
        ] {
            assert!(resp.contains(field), "missing {field} in {resp}");
        }
        assert!(resp.contains(&format!(r#""id":"{}""#, entry.id)), "{resp}");

        // Teacher fixes the mistyped name/class by id (URL-encoded UTF-8).
        let encode = |raw: &str| -> String {
            raw.bytes().map(|b| format!("%{b:02X}")).collect()
        };
        let path = format!(
            "/api/attendance/update?id={}&student_name={}&class_name=7A10",
            entry.id,
            encode("Nguyễn Văn An")
        );
        let resp = authed_request(http_port, &token, "POST", &path, b"");
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        assert!(resp.contains(r#""ok":true"#), "{resp}");
        assert!(resp.contains(r#""student_name":"Nguyễn Văn An""#), "{resp}");
        assert!(resp.contains(r#""class_name":"7A10""#), "{resp}");
        // Unknown id -> 404 with a clear error; empty name -> 400.
        let resp = authed_request(
            http_port, &token, "POST",
            "/api/attendance/update?id=khong-co&student_name=X", b"",
        );
        assert!(resp.starts_with("HTTP/1.1 404"), "{resp}");
        let path = format!("/api/attendance/update?id={}&student_name=%20", entry.id);
        let resp = authed_request(http_port, &token, "POST", &path, b"");
        assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");

        // Activity list + invalid date.
        let resp = authed_request(http_port, &token, "GET", "/api/activity-log?date=2026-12-27", b"");
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        for field in [
            r#""at":"2026-12-27T08:59:00""#, r#""kind":"hand-raise""#,
            r#""machine_number":"07""#, "Giơ tay",
        ] {
            assert!(resp.contains(field), "missing {field} in {resp}");
        }
        let resp = authed_request(http_port, &token, "GET", "/api/attendance?date=2026-02-30", b"");
        assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
        let resp = authed_request(http_port, &token, "GET", "/api/activity-log?date=..%2F..%2Fetc", b"");
        assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");

        // CSV exports: BOM, download header, corrected name, no secret.
        for (path, filename, needle) in [
            ("/api/attendance/export?date=2026-12-27", "DiemDanh_2026-12-27.csv", "Nguyễn Văn An"),
            ("/api/activity-log/export?date=2026-12-27", "NhatKyHoatDong_2026-12-27.csv", "Giơ tay"),
        ] {
            let req = format!(
                "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nX-QLPM-Token: {token}\r\nConnection: close\r\n\r\n"
            );
            let resp = http_request(http_port, req.as_bytes());
            let split = resp.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
            let head = String::from_utf8_lossy(&resp[..split]).into_owned();
            assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
            assert!(head.contains("text/csv; charset=utf-8"), "{head}");
            assert!(
                head.contains(&format!("Content-Disposition: attachment; filename=\"{filename}\"")),
                "{head}"
            );
            let body = &resp[split + 4..];
            assert_eq!(&body[..3], &[0xEF, 0xBB, 0xBF], "UTF-8 BOM for Excel");
            let text = String::from_utf8_lossy(body).into_owned();
            assert!(text.contains(needle), "{text}");
            assert!(!text.contains(TEST_SECRET), "room secret must never be exported");
        }

        http_shutdown.store(true, Ordering::SeqCst);
        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }
    #[test]
    fn scan_send_folder_limits_traversal_and_symlink_skip() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("qlpm_scan_folder_{nanos}"));
        let root = dir.join("BaiTapTin7");
        fs::create_dir_all(root.join("HinhAnh")).unwrap();
        fs::create_dir_all(root.join("Trong")).unwrap();
        fs::write(root.join("De.txt"), b"de").unwrap();
        fs::write(root.join("HinhAnh").join("Hinh1.txt"), b"hinh").unwrap();

        // Chưa chọn / rỗng: lỗi tiếng Việt rõ ràng.
        assert!(scan_send_folder("").unwrap_err().contains("Chưa chọn thư mục"));
        let empty = dir.join("Rong");
        fs::create_dir_all(&empty).unwrap();
        assert!(scan_send_folder(&empty.to_string_lossy()).unwrap_err().contains("đang trống"));

        #[cfg(unix)]
        {
            // Symlink trỏ ra ngoài bị bỏ qua, không gửi file ngoài thư mục.
            let outside = dir.join("ngoai.txt");
            fs::write(&outside, b"ngoai").unwrap();
            std::os::unix::fs::symlink(&outside, root.join("lien-ket.txt")).unwrap();
            std::os::unix::fs::symlink(&dir, root.join("lien-ket-thu-muc")).unwrap();
        }
        let scan = scan_send_folder(&root.to_string_lossy()).unwrap();
        assert_eq!(scan.root_name, "BaiTapTin7");
        assert_eq!(scan.files.len(), 2);
        assert_eq!(scan.total_bytes, 6);
        assert_eq!(scan.files[0].dest_subdir, "BaiTap/BaiTapTin7");
        assert_eq!(scan.files[0].filename, "De.txt");
        assert_eq!(scan.files[1].dest_subdir, "BaiTap/BaiTapTin7/HinhAnh");
        assert_eq!(scan.skipped_empty_dirs, 1);
        #[cfg(unix)]
        assert_eq!(scan.skipped_symlinks, 2);

        // Trùng tên không phân biệt hoa/thường (Windows ghi đè) bị chặn.
        #[cfg(not(windows))]
        {
            fs::write(root.join("de.txt"), b"trung").unwrap();
            let err = scan_send_folder(&root.to_string_lossy()).unwrap_err();
            assert!(err.contains("trùng tên"), "{err}");
            fs::remove_file(root.join("de.txt")).unwrap();
        }

        // open param: mặc định folder, giá trị lạ bị từ chối.
        assert_eq!(parse_open_param(None).unwrap(), PUSH_OPEN_FOLDER);
        assert_eq!(parse_open_param(Some("open=none")).unwrap(), PUSH_OPEN_NONE);
        assert_eq!(parse_open_param(Some("open=file")).unwrap(), PUSH_OPEN_FILE);
        assert!(parse_open_param(Some("open=chay")).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn send_open_modes_folder_and_class_log_survive_restart() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("qlpm_http_send_open_{nanos}"));
        let send_dir = dir.join("DeThi");
        fs::create_dir_all(send_dir.join("ThuMucCon")).unwrap();
        fs::write(send_dir.join("De_Chan.txt"), b"de chan!").unwrap();
        fs::write(send_dir.join("De_Le.txt"), b"de le").unwrap();
        fs::write(send_dir.join("ThuMucCon").join("An.txt"), b"an").unwrap();
        let html_path = dir.join("index.html");
        fs::write(&html_path, "<html><head></head><body><script>const T=\"__QLPM_TOKEN__\";</script></body></html>").unwrap();
        let server = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
        let tcp_port = server.bound_tcp_port();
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
            student_name: "HS MAY01".into(),
            mac_address: "AA:BB:CC:DD:EE:11".into(),
            agent_nonce: agent_nonce.clone(),
            proof: agent_proof(TEST_SECRET, &agent_nonce, &server_nonce, "MAY01"),
        }
        .write_to(&mut agent)
        .unwrap();
        agent.flush().unwrap();
        assert!(matches!(TeacherPacket::read_from(&mut agent).unwrap(), TeacherPacket::Welcome { accepted: true, .. }));
        let mut session = SecureSession::new(TEST_SECRET, &agent_nonce, &server_nonce, false);
        let recv_teacher = |agent: &mut TcpStream, session: &mut SecureSession| loop {
            let frame = read_frame(agent).unwrap();
            let packet = TeacherPacket::decode(&session.open(&frame).unwrap()).unwrap();
            if !matches!(packet, TeacherPacket::SetBubble { .. }) {
                break packet;
            }
        };
        for _ in 0..500 {
            if server.connected_stations().len() == 1 { break; }
            thread::sleep(Duration::from_millis(10));
        }
        let (http_port, http_shutdown) =
            start_http_bridge("127.0.0.1:0", server.clone(), html_path.clone(), None, None).unwrap();
        let index_resp = String::from_utf8_lossy(&http_request(
            http_port,
            format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{http_port}\r\nConnection: close\r\n\r\n").as_bytes(),
        ))
        .into_owned();
        let token = index_resp.split("const T=\"").nth(1).and_then(|r| r.split('"').next()).unwrap().to_string();
        let enc = |p: &PathBuf| p.to_string_lossy().replace('%', "%25").replace('\\', "%5C").replace(' ', "%20");
        let resp = authed_request(http_port, &token, "POST", &format!("/api/settings/paths?send_dir={}", enc(&send_dir)), b"");
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");

        // send-file: open=file / none / mặc định folder / open lạ 400.
        for (path, want) in [
            ("/api/action/send-file?filename=De.txt&targets=MAY01&open=file", PUSH_OPEN_FILE),
            ("/api/action/send-file?filename=De.txt&targets=MAY01&open=none", PUSH_OPEN_NONE),
            ("/api/action/send-file?filename=De.txt&targets=MAY01", PUSH_OPEN_FOLDER),
        ] {
            let resp = authed_request(http_port, &token, "POST", path, b"de");
            assert!(resp.starts_with("HTTP/1.1 200 OK"), "{path}: {resp}");
            match recv_teacher(&mut agent, &mut session) {
                TeacherPacket::PushFile { open_mode, open_subdir, .. } => {
                    assert_eq!(open_mode, want, "{path}");
                    assert!(open_subdir.is_empty());
                }
                other => panic!("Expected PushFile, got {other:?}"),
            }
        }
        let resp = authed_request(http_port, &token, "POST", "/api/action/send-file?filename=De.txt&targets=MAY01&open=chay", b"de");
        assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");

        // send-from-folder open=none.
        let resp = authed_request(http_port, &token, "POST", "/api/action/send-from-folder?filename=De_Le.txt&targets=MAY01&open=none", b"");
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        assert!(matches!(
            recv_teacher(&mut agent, &mut session),
            TeacherPacket::PushFile { open_mode: PUSH_OPEN_NONE, .. }
        ));

        // send-folder open=file: mở thư mục gốc một lần sau tệp cuối.
        let resp = authed_request(http_port, &token, "POST", "/api/action/send-folder?targets=MAY01&open=file", b"");
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        for field in [r#""ok":true"#, r#""files":3"#, r#""bytes":15"#, r#""sent":1"#, "open=file"] {
            assert!(resp.contains(field), "missing {field} in {resp}");
        }
        let mut folder_ids = Vec::new();
        let mut seen = Vec::new();
        for _ in 0..3 {
            match recv_teacher(&mut agent, &mut session) {
                TeacherPacket::PushFile { request_id, dest_subdir, filename, open_mode, open_subdir, .. } => {
                    folder_ids.push(request_id);
                    seen.push((dest_subdir, filename, open_mode, open_subdir));
                }
                other => panic!("Expected PushFile, got {other:?}"),
            }
        }
        assert_eq!(seen[0], ("BaiTap/DeThi".into(), "De_Chan.txt".into(), PUSH_OPEN_NONE, String::new()));
        assert_eq!(seen[1].1, "De_Le.txt");
        assert_eq!(seen[2], ("BaiTap/DeThi/ThuMucCon".into(), "An.txt".into(), PUSH_OPEN_FOLDER, "BaiTap/DeThi".into()));

        // Ack trung gian không vào nhật ký; ack cuối ghi rõ thư mục.
        let send_agent = |agent: &mut TcpStream, session: &mut SecureSession, pkt: &AgentPacket| {
            let sealed = session.seal(&pkt.encode());
            write_frame(agent, &sealed).unwrap();
            agent.flush().unwrap();
        };
        send_agent(&mut agent, &mut session, &AgentPacket::ActionAck {
            request_id: folder_ids[0], ok: true,
            summary: "Đã nhận tệp 'De_Chan.txt' (8 bytes) vào 'BaiTap/DeThi/De_Chan.txt'; chỉ lưu, không mở".into(),
        });
        send_agent(&mut agent, &mut session, &AgentPacket::ActionAck {
            request_id: folder_ids[2], ok: true,
            summary: "Đã nhận tệp 'An.txt' (2 bytes) vào 'BaiTap/DeThi/ThuMucCon/An.txt'; Đã mở thư mục 'BaiTap/DeThi'".into(),
        });

        // class-log POST + lọc nhiễu + GET gộp sự kiện server.
        let resp = authed_request(http_port, &token, "POST", "/api/class-log",
            "{\"type\":\"info\",\"text\":\"Giáo viên bắt đầu tiết Tin học 7\" }".as_bytes());
        assert!(resp.contains(r#""stored":true"#), "{resp}");
        let resp = authed_request(http_port, &token, "POST", "/api/class-log",
            "{\"type\":\"info\",\"text\":\"Đã chụp và gửi ảnh màn hình JPEG\" }".as_bytes());
        assert!(resp.contains(r#""stored":false"#), "{resp}");
        let resp = authed_request(http_port, &token, "POST", "/api/class-log", b"not json");
        assert!(resp.starts_with("HTTP/1.1 400"), "{resp}");
        // Chờ ack cuối vào nhật ký.
        let mut class_log = String::new();
        for _ in 0..100 {
            class_log = authed_request(http_port, &token, "GET", "/api/class-log", b"");
            if class_log.contains("Gửi thư mục 'DeThi' (3 tệp)") { break; }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(class_log.contains(r#""entries":["#), "{class_log}");
        assert!(class_log.contains("Giáo viên bắt đầu tiết Tin học 7"), "{class_log}");
        assert!(class_log.contains("Gửi thư mục 'DeThi' (3 tệp)"), "{class_log}");
        assert!(!class_log.contains("De_Chan.txt' (8 bytes)"), "ack trung gian phải bị lọc: {class_log}");
        assert!(!class_log.contains("chụp và gửi ảnh"), "{class_log}");
        assert!(!class_log.contains(TEST_SECRET), "{class_log}");

        http_shutdown.store(true, Ordering::SeqCst);
        server.shutdown();
        drop(agent);

        // Khởi động lại server + HTTP cùng data_dir (reload/mở lại app):
        // nhật ký lớp hôm nay còn nguyên.
        let server2 = TeacherServer::start("127.0.0.1", 0, 0, TEST_SECRET.into(), dir.clone()).unwrap();
        let (http_port2, http_shutdown2) =
            start_http_bridge("127.0.0.1:0", server2.clone(), html_path, None, None).unwrap();
        let index_resp = String::from_utf8_lossy(&http_request(
            http_port2,
            format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{http_port2}\r\nConnection: close\r\n\r\n").as_bytes(),
        ))
        .into_owned();
        let token2 = index_resp.split("const T=\"").nth(1).and_then(|r| r.split('"').next()).unwrap().to_string();
        let resp = authed_request(http_port2, &token2, "GET", "/api/class-log", b"");
        assert!(resp.contains("Giáo viên bắt đầu tiết Tin học 7"), "{resp}");
        assert!(resp.contains("Gửi thư mục 'DeThi' (3 tệp)"), "{resp}");
        http_shutdown2.store(true, Ordering::SeqCst);
        server2.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }

}
