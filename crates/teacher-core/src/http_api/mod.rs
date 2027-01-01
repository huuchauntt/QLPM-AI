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
//! Lệnh nguy hiểm khi có ca kiểm tra chưa thu đủ bị máy chủ chặn theo
//! trạng thái ca (cả máy giáo viên lẫn điện thoại LAN): đích chỉ định
//! trả `409` kèm `exam_blocker` (`session_id`, `class_name`,
//! `room_name`, `state`, `state_label`, `uncollected_count`,
//! `open_action`...) để giao diện mở đúng ca; `targets=all` bỏ qua
//! máy thuộc ca và trả `sent`, `skipped_exam`, `skipped_machine_ids`,
//! `exam_blocker`, `message`. `GET /api/update/status` có thêm
//! `exam_blocked` + `exam_blocker`.
//! - `GET /api/stations` -> JSON array of live `ConnectedStationSnapshot` (incl. `thumb_format`, `thumb_seq`)
//! - `GET /api/acks` -> JSON array of recent student `ActionAck` records (newest first)
//! - `GET /api/violations` -> JSON array of recent SafeGuard / TamperAttempt violations (newest first)
//! - `GET /api/attendance?date=YYYY-MM-DD[&room=current|all|<tên phòng>]` -> `{date, room_filter, entries:[...]}` saved attendance (room defaults to the current room; date defaults to today)
//! - `POST /api/attendance/update?id=..&student_name=..&class_name=..` -> fix a mistyped name/class by row id, whichever room view it was opened from (online station display updates too)
//! - `GET /api/attendance/export?date=..[&room=..]` -> CSV download (UTF-8 BOM) of exactly the attendance view the same `room` filter shows
//! - `GET /api/activity-log?date=..[&room=..]` -> `{date, room_filter, entries:[...]}` saved per-lesson activity log (same room default; no routine screenshot/stream noise)
//! - `GET /api/activity-log/export?date=..[&room=..]` -> CSV download (UTF-8 BOM) of exactly the activity view the same filters show
//! - `GET /api/layout` -> saved layout of the active room (`server_data/layouts/<phòng>-<hash>.json`, or `{}`)
//! - `POST /api/layout` -> persist room layout JSON atomically on server
//! - `GET /api/thumb/<machine_id>` -> raw `image/jpeg` or `image/bmp` thumbnail bytes (or 404)
//! - `POST /api/action/close-all[?targets=...]` -> `TeacherPacket::CloseAllStudentApps`
//! - `POST /api/action/launch-all?program=<prog>[&maximize=true|false][&targets=...]` -> `TeacherPacket::LaunchApp`
//! - `POST /api/action/clear-desktop[?targets=...]` -> `TeacherPacket::ClearDesktop`
//! - `POST /api/action/collect[?source_dir=NopBai][&exam=1][&targets=...]` -> `TeacherPacket::CollectFiles` (exam=1: thu + kiểm chứng xong mới xóa bài trên máy HS)
//! - `POST /api/action/usb-lock?locked=true|false&targets=...` -> `TeacherPacket::SetUsbLock` (khóa USB thật; `/api/stations` có `usb_locked`, `usb_lock_error`)
//! - `GET /api/settings/paths` -> `{send_dir, collect_dir}`; `POST /api/settings/paths?send_dir=&collect_dir=` lưu bền vững trong `server_data`
//! - `GET /api/settings/teacher-password` -> `{password_set, pairing_active, pairing_expires_in_secs, pairing_attempts_left}` (không bao giờ trả hash/mã đang chờ; chỉ máy giáo viên)
//! - `POST /api/settings/teacher-password` JSON `{password, confirm_password, confirm:true}` -> đặt/đặt lại mật khẩu (chỉ lưu hash trong `server_data`, đẩy hash mới cho máy đang kết nối; chỉ máy giáo viên)
//! - `POST /api/settings/pairing-code` -> `{code, expires_in_secs, room_name}` mã ghép nối 6 số một lần ~10 phút; `POST /api/settings/pairing-code/cancel` hủy mã (chỉ máy giáo viên)
//! - `POST /api/action/pick-folder?kind=send|collect` -> `{ok,path,send_dir,collect_dir}` hộp thoại chọn thư mục native Windows, lưu lựa chọn
//! - `GET /api/send-files` -> `{send_dir, files:[{name,size}]}` tệp thường trong thư mục gửi đã chọn
//! - `POST /api/action/send-from-folder?filename=&targets=...[&open=none|folder|file]` -> gửi tệp từ `send_dir` như send-file
//! - `POST /api/action/send-folder?targets=...[&open=none|folder|file]` -> gửi cả thư mục `send_dir` đệ quy, giữ cấu trúc dưới `Desktop\BaiTap\<tên thư mục gốc>`; trả `{ok, files, bytes, sent, skipped_exam, skipped_machine_ids, exam_blocker, message}`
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
//! - `POST /api/broadcast/start` JSON `{kind,mode,profile,fps,targets,monitor|source,audio?}` -> chiếu màn hình; `audio` bool mặc định `false`, chỉ nguồn giáo viên mới kèm tiếng đầu ra máy GV
//! - `GET /api/broadcast/status` / `POST /api/broadcast/stop` -> trạng thái chiếu gồm `audio_enabled/audio_active/audio_error/audio_packets_sent/audio_packets_dropped`
//! - `POST /api/action/send-file?filename=<name>[&subdir=BaiTap][&targets=...][&open=none|folder|file]` (raw body) -> `TeacherPacket::PushFile` (open mặc định `folder`)
//! - `GET /api/rooms` -> room profiles (`id`, `name`, `active` only — never the code or derived key)
//! - `POST /api/rooms` JSON `{name, code}` -> create a room profile (does not switch)
//! - `POST /api/rooms/<id>/select` -> switch the running server to that room, no restart
//! - `POST /api/rooms/<id>/edit` JSON `{name, code?}` -> edit (renaming requires re-entering the code)
//! - `POST /api/rooms/<id>/delete` JSON `{confirm:true}` -> delete (UI confirms first)
//! - `GET /api/room-schedule?room_id=&week_start=` -> lịch phòng T2-T7 sáng/chiều 5 tiết, chuỗi lặp học kỳ + buổi trong tuần
//! - `POST /api/room-schedule` JSON -> tạo chuỗi lặp (chặn trùng lịch cùng phòng/tiết)
//! - `POST /api/room-schedule/<id>/delete-occurrence` JSON `{date,confirm:true}` -> xóa một buổi trong chuỗi
//! - `POST /api/room-schedule/<id>/delete` JSON `{confirm:true}` -> xóa cả chuỗi
//! - `GET /api/update/status` -> nguồn/phiên bản/dung lượng/SHA gói học sinh + thư mục dữ liệu giáo viên
//! - `POST /api/update/package/pick` -> hộp thoại Windows chọn MayTram.exe/ZIP ở thư mục bất kỳ, kiểm tra rồi nhớ lựa chọn (chỉ máy giáo viên)
//! - `POST /api/update/package/adjacent` -> bỏ lựa chọn riêng, dùng MayTram.exe cạnh máy giáo viên

use crate::firewall::{mobile_firewall_status, repair_mobile_firewall};
use crate::lan_server::{
    validate_machine_number, BroadcastProfile, BroadcastSource, ConnectedStationSnapshot,
    TeacherServerHandle,
};
use crate::mobile_lan::{
    is_allowed_lan_peer, MobileLanManager, PinLoginOutcome, DEFAULT_MOBILE_HTTP_PORT,
    MOBILE_DEFAULT_TTL_MINS,
};
use crate::records::{ActivityEntry, AttendanceEntry, ClassLogEntry, LocalDateTime};
use crate::rooms::{RoomStore, RoomSummary};
use crate::screen_capture::enumerate_monitors;
use qlpm_common::crypto::{ct_eq, hex_encode, random_bytes};
use qlpm_common::protocol::{
    is_safe_path_component, validate_machine_id, SafetyViolationEvent, MAX_COLLECT_BYTES,
};
use qlpm_common::wire::{
    TeacherPacket, BROADCAST_MODE_LOCKED, BROADCAST_MODE_WINDOW, MAX_REMOTE_INPUT_TEXT_CHARS,
    MAX_SHOW_MESSAGE_TEXT_CHARS, MAX_SHOW_MESSAGE_TITLE_CHARS, PUSH_OPEN_FILE, PUSH_OPEN_FOLDER,
    PUSH_OPEN_NONE, REMOTE_INPUT_BUTTON_DOWN, REMOTE_INPUT_BUTTON_UP, REMOTE_INPUT_KEY_DOWN,
    REMOTE_INPUT_KEY_UP, REMOTE_INPUT_MOVE, REMOTE_INPUT_TEXT, REMOTE_INPUT_WHEEL,
};
use qlpm_common::wol;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const MAX_HTTP_HEADER_BYTES: usize = 64 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 16 * 1024 * 1024;
/// Nhập gói ngân hàng đề/sao lưu (đợt 4, chỉ máy giáo viên): gói tối đa
/// 36 MB, base64 trong JSON ~48 MB nên trần riêng cao hơn.
const MAX_EXAM_PACKAGE_BODY_BYTES: usize = 72 * 1024 * 1024;
const MAX_HTTP_CONNECTIONS: usize = 64;
const MAX_MOBILE_HTTP_CONNECTIONS: usize = 32;
const TOKEN_PLACEHOLDER: &str = "__QLPM_TOKEN__";
const CLIENT_MODE_PLACEHOLDER: &str = "__QLPM_CLIENT_MODE__";

#[derive(Clone, Copy, PartialEq, Eq)]
enum BridgeKind {
    Desktop,
    MobileLan,
}

mod actions;
mod codec;
mod exam_api;
mod files;
mod rooms;
mod schedule;
mod serialize;
#[cfg(test)]
mod tests;

pub use self::serialize::{
    json_escape, serialize_acks_json, serialize_activity_json, serialize_attendance_json,
    serialize_class_log_json, serialize_connection_events_json, serialize_station_json,
    serialize_stations_json, serialize_violations_json,
};

use self::actions::*;
use self::codec::*;
use self::files::*;
use self::rooms::*;
use self::schedule::*;
use self::serialize::*;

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

fn strip_api_token_placeholder(html: &str) -> String {
    let quoted = format!("\"{TOKEN_PLACEHOLDER}\"");
    html.replace(&quoted, "\"\"")
}

fn inject_client_mode(html: &str, mode: &str) -> String {
    let quoted = format!("\"{CLIENT_MODE_PLACEHOLDER}\"");
    if html.contains(&quoted) {
        html.replace(&quoted, &format!("\"{mode}\""))
    } else {
        html.to_string()
    }
}

fn is_desktop_only_route(method: &str, path: &str) -> bool {
    if matches!(
        path,
        "/api/mobile/status"
            | "/api/mobile/enable"
            | "/api/mobile/disable"
            | "/api/mobile/rotate-pin"
            | "/api/mobile/firewall-repair"
            | "/api/action/firewall-repair"
            | "/api/action/pick-folder"
            | "/api/action/open-collected"
    ) {
        return true;
    }
    if method == "POST" && path == "/api/rooms" {
        return true;
    }
    // Mật khẩu giáo viên + mã ghép nối: chỉ thao tác trên máy giáo viên,
    // điện thoại LAN không đặt lại mật khẩu/tạo mã được kể cả đã đăng nhập PIN.
    if path == "/api/stations/revoke" {
        return true;
    }
    if path.starts_with("/api/exam/") {
        return true;
    }
    if path.starts_with("/api/update/") {
        // Trạng thái cập nhật chứa đường dẫn file/thư mục dữ liệu trên
        // máy giáo viên; điện thoại LAN không cần và không được xem.
        return true;
    }
    if path == "/api/settings/teacher-password" || path.starts_with("/api/settings/pairing-code") {
        return true;
    }
    // Lịch phòng: điện thoại chỉ xem, sửa lịch chỉ trên máy giáo viên.
    if method == "POST" && (path == "/api/room-schedule" || path.starts_with("/api/room-schedule/"))
    {
        return true;
    }
    if method == "POST" && path.starts_with("/api/rooms/") {
        let rest = &path["/api/rooms/".len()..];
        if let Some((_, sub)) = rest.split_once('/') {
            return sub == "edit" || sub == "delete";
        }
    }
    false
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

/// UI embedded in the exe so the served interface can never skew from
/// the server build (stale teacher-ui/index.html next to a new exe was
/// serving the old UI). Only an explicit --ui-html overrides it.
pub const EMBEDDED_UI_HTML: &str = include_str!("../../../../teacher-ui/dist/index.html");

#[derive(Clone)]
struct BridgeCtx {
    server: TeacherServerHandle,
    ui_html_path: Option<PathBuf>,
    next_req_id: Arc<AtomicU64>,
    desktop_api_token: Arc<String>,
    firewall_hooks: Option<FirewallHooks>,
    room_hooks: Option<RoomHooks>,
    mobile_lan: Arc<MobileLanManager>,
    server_shutdown: Arc<AtomicBool>,
}

/// Start the lightweight HTTP/1.1 bridge on `bind_addr` (supports port `0` for ephemeral test binding).
/// Returns `(bound_port, shutdown_flag)`.
/// Room scope for the attendance/activity endpoints. Absent, empty or
/// `room=current` means the room currently being served (the default
/// view); `room=all` means every room (`None`); any other value is an
/// exact room name. The value is only compared with stored room names,
/// never used as a filesystem path.
fn query_room_filter(query: Option<&str>, current_room: &str) -> Option<String> {
    match query
        .and_then(|q| query_param(q, "room"))
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty())
        .as_deref()
    {
        None | Some("current") => Some(current_room.to_string()),
        Some("all") => None,
        Some(room) => Some(room.to_string()),
    }
}

fn filter_activity(
    entries: Vec<crate::records::ActivityEntry>,
    query: Option<&str>,
) -> Vec<crate::records::ActivityEntry> {
    let q = query.unwrap_or("");
    let machine = query_param(q, "machine")
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let kind = query_param(q, "kind")
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let text = query_param(q, "q")
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    entries
        .into_iter()
        .filter(|e| {
            (machine.is_empty()
                || e.machine_number.to_lowercase() == machine
                || e.machine_id.to_lowercase().contains(&machine)
                || e.student_name.to_lowercase().contains(&machine))
                && (kind.is_empty() || e.kind.to_lowercase().contains(&kind))
                && (text.is_empty()
                    || e.detail.to_lowercase().contains(&text)
                    || e.kind.to_lowercase().contains(&text))
        })
        .collect()
}

pub fn start_http_bridge(
    bind_addr: &str,
    server: TeacherServerHandle,
    ui_html_path: Option<PathBuf>,
    firewall_hooks: Option<FirewallHooks>,
    room_hooks: Option<RoomHooks>,
) -> Result<(u16, Arc<AtomicBool>), String> {
    start_http_bridge_impl(
        bind_addr,
        server,
        ui_html_path,
        firewall_hooks,
        room_hooks,
        MobileLanManager::new(),
    )
}

#[cfg(test)]
pub(super) fn start_http_bridge_with_mobile_port(
    bind_addr: &str,
    server: TeacherServerHandle,
    ui_html_path: Option<PathBuf>,
    firewall_hooks: Option<FirewallHooks>,
    room_hooks: Option<RoomHooks>,
    mobile_port: u16,
) -> Result<(u16, Arc<AtomicBool>), String> {
    start_http_bridge_impl(
        bind_addr,
        server,
        ui_html_path,
        firewall_hooks,
        room_hooks,
        MobileLanManager::new_with_port_override(mobile_port),
    )
}

fn start_http_bridge_impl(
    bind_addr: &str,
    server: TeacherServerHandle,
    ui_html_path: Option<PathBuf>,
    firewall_hooks: Option<FirewallHooks>,
    room_hooks: Option<RoomHooks>,
    mobile_lan: MobileLanManager,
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
    let ctx = BridgeCtx {
        server,
        ui_html_path,
        next_req_id: Arc::new(AtomicU64::new(1)),
        // Fresh per-run API token, embedded into the served desktop HTML only.
        desktop_api_token: Arc::new(hex_encode(&random_bytes(32))),
        firewall_hooks,
        room_hooks,
        mobile_lan: Arc::new(mobile_lan),
        server_shutdown: Arc::clone(&shutdown),
    };
    let shutdown_clone = Arc::clone(&shutdown);
    let active_connections = Arc::new(AtomicUsize::new(0));

    thread::Builder::new()
        .name("qlpm-http-bridge".to_string())
        .spawn(move || {
            while !shutdown_clone.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, peer)) => {
                        if active_connections.fetch_add(1, Ordering::SeqCst) >= MAX_HTTP_CONNECTIONS
                        {
                            active_connections.fetch_sub(1, Ordering::SeqCst);
                            let _ = stream.shutdown(std::net::Shutdown::Both);
                            continue;
                        }
                        let conn_ctx = ctx.clone();
                        let active = Arc::clone(&active_connections);
                        let peer_ip = peer.ip();
                        let spawned = thread::Builder::new()
                            .name("qlpm-http-conn".to_string())
                            .spawn(move || {
                                handle_http_connection(
                                    stream,
                                    &conn_ctx,
                                    bound_port,
                                    BridgeKind::Desktop,
                                    peer_ip,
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
            ctx.mobile_lan.disable();
        })
        .map_err(|e| format!("Không khởi chạy được luồng HTTP bridge: {e}"))?;

    Ok((bound_port, shutdown))
}

fn spawn_mobile_lan_listener(
    listener: TcpListener,
    bound_port: u16,
    stop_flag: Arc<AtomicBool>,
    ctx: BridgeCtx,
) -> Result<(), String> {
    let active_connections = Arc::new(AtomicUsize::new(0));
    thread::Builder::new()
        .name("qlpm-mobile-http".to_string())
        .spawn(move || {
            while !stop_flag.load(Ordering::SeqCst)
                && !ctx.server_shutdown.load(Ordering::SeqCst)
                && !ctx.mobile_lan.is_expired_or_disabled()
            {
                match listener.accept() {
                    Ok((stream, peer)) => {
                        let peer_ip = peer.ip();
                        if !is_allowed_lan_peer(peer_ip) {
                            let _ = stream.shutdown(std::net::Shutdown::Both);
                            continue;
                        }
                        if active_connections.fetch_add(1, Ordering::SeqCst)
                            >= MAX_MOBILE_HTTP_CONNECTIONS
                        {
                            active_connections.fetch_sub(1, Ordering::SeqCst);
                            let _ = stream.shutdown(std::net::Shutdown::Both);
                            continue;
                        }
                        let conn_ctx = ctx.clone();
                        let active = Arc::clone(&active_connections);
                        let spawned = thread::Builder::new()
                            .name("qlpm-mobile-conn".to_string())
                            .spawn(move || {
                                handle_http_connection(
                                    stream,
                                    &conn_ctx,
                                    bound_port,
                                    BridgeKind::MobileLan,
                                    peer_ip,
                                );
                                active.fetch_sub(1, Ordering::SeqCst);
                            });
                        if spawned.is_err() {
                            active_connections.fetch_sub(1, Ordering::SeqCst);
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(25));
                    }
                    Err(_) => {
                        if stop_flag.load(Ordering::SeqCst)
                            || ctx.server_shutdown.load(Ordering::SeqCst)
                        {
                            break;
                        }
                        thread::sleep(Duration::from_millis(50));
                    }
                }
            }
        })
        .map(|_| ())
        .map_err(|e| format!("Không khởi chạy được luồng HTTP Điện thoại LAN: {e}"))
}

fn format_host_for_ip(ip: IpAddr, port: u16) -> String {
    match ip {
        IpAddr::V4(v4) => format!("{v4}:{port}"),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                format!("{mapped}:{port}")
            } else {
                format!("[{v6}]:{port}")
            }
        }
    }
}

fn handle_http_connection(
    mut stream: TcpStream,
    ctx: &BridgeCtx,
    bound_port: u16,
    kind: BridgeKind,
    peer_ip: IpAddr,
) {
    let server = &ctx.server;
    let ui_html_path = &ctx.ui_html_path;
    let next_req_id = &ctx.next_req_id;
    let api_token = &ctx.desktop_api_token;
    let firewall_hooks = &ctx.firewall_hooks;
    let room_hooks = &ctx.room_hooks;
    let mobile_lan = &ctx.mobile_lan;

    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    if kind == BridgeKind::MobileLan && !is_allowed_lan_peer(peer_ip) {
        let _ = write_http_response(
            &mut stream,
            "403 Forbidden",
            "application/json; charset=utf-8",
            br#"{"ok":false,"error":"LAN peer not allowed"}"#,
        );
        return;
    }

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

    // Host must match the exact interface this bridge accepted on (blocks DNS
    // rebinding); Origin, when present, must match. No CORS headers are emitted.
    let allowed_hosts: Vec<String> = match kind {
        BridgeKind::Desktop => vec![
            format!("127.0.0.1:{bound_port}"),
            format!("localhost:{bound_port}"),
        ],
        BridgeKind::MobileLan => match stream.local_addr().ok().map(|a| a.ip()) {
            Some(local_ip) => vec![format_host_for_ip(local_ip, bound_port)],
            None => Vec::new(),
        },
    };
    let host_ok = header_value(&request_head, "host")
        .map(|h| {
            allowed_hosts
                .iter()
                .any(|a| a.eq_ignore_ascii_case(h.trim()))
        })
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

    // Token isolation: Mobile LAN never accepts the desktop localhost token and
    // only allows unauthenticated access to POST /api/mobile/login (PIN + lockout).
    if path.starts_with("/api/") {
        if kind == BridgeKind::MobileLan && is_desktop_only_route(method, path) {
            let _ = write_http_response(
                &mut stream,
                "403 Forbidden",
                "application/json; charset=utf-8",
                r#"{"ok":false,"error":"Chức năng này chỉ thao tác trên máy giáo viên."}"#
                    .as_bytes(),
            );
            return;
        }
        let is_mobile_login =
            kind == BridgeKind::MobileLan && method == "POST" && path == "/api/mobile/login";
        if !is_mobile_login {
            let token_hdr = header_value(&request_head, "x-qlpm-token").unwrap_or("");
            let token_ok = match kind {
                BridgeKind::Desktop => ct_eq(token_hdr.trim().as_bytes(), api_token.as_bytes()),
                BridgeKind::MobileLan => mobile_lan.verify_session_token(token_hdr),
            };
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
    }

    if exam_api::handle_exam_api(&mut stream, server, next_req_id, method, path, &body) {
        return;
    }

    match (method, path) {
        ("GET", "/") => match ui_html_path
            .as_ref()
            .map(|p| fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()))
            .unwrap_or_else(|| Ok(EMBEDDED_UI_HTML.to_string()))
        {
            Ok(html) => {
                let html = match kind {
                    BridgeKind::Desktop => {
                        inject_client_mode(&inject_api_token(&html, api_token), "desktop")
                    }
                    BridgeKind::MobileLan => {
                        inject_client_mode(&strip_api_token_placeholder(&html), "mobile")
                    }
                };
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
                    ui_html_path
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default()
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
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
        }
        ("GET", "/api/info") => {
            let online_count = server.connected_stations().len();
            let (fw_state, fw_message) = firewall_hooks
                .as_ref()
                .map(|h| (h.status)())
                .unwrap_or_else(|| {
                    (
                        "unknown".to_string(),
                        "Chưa kiểm chứng được tường lửa.".to_string(),
                    )
                });
            let exe_path = std::env::current_exe()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            let client_mode = match kind {
                BridgeKind::Desktop => "desktop",
                BridgeKind::MobileLan => "mobile",
            };
            let bc = server.broadcast_status();
            let json = format!(
                r#"{{"name":"QLPM-AI","version":"{}","room_name":"{}","tcp_port":{},"online_count":{},"firewall_state":"{}","firewall_message":"{}","exe_path":"{}","client_mode":"{}","mobile_lan_enabled":{},"broadcast_active":{},"broadcast_label":"{}"}}"#,
                env!("CARGO_PKG_VERSION"),
                json_escape(&server.room_name()),
                server.bound_tcp_port(),
                online_count,
                json_escape(&fw_state),
                json_escape(&fw_message),
                json_escape(&exe_path),
                client_mode,
                mobile_lan.is_enabled(),
                bc.active,
                json_escape(&bc.label)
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
        ("GET", p) if p.starts_with("/api/station/") => {
            let raw_id = &p["/api/station/".len()..];
            let machine_id = url_decode(raw_id, false);
            if machine_id.is_empty() || !validate_machine_id(&machine_id) {
                let _ = write_http_response(
                    &mut stream,
                    "404 Not Found",
                    "application/json; charset=utf-8",
                    br#"{"error":"station_not_found"}"#,
                );
            } else {
                match server.station_snapshot(&machine_id) {
                    Some(st) => {
                        let json = serialize_station_json(&st);
                        let _ = write_http_response(
                            &mut stream,
                            "200 OK",
                            "application/json; charset=utf-8",
                            json.as_bytes(),
                        );
                    }
                    None => {
                        let _ = write_http_response(
                            &mut stream,
                            "404 Not Found",
                            "application/json; charset=utf-8",
                            br#"{"error":"station_not_found"}"#,
                        );
                    }
                }
            }
        }
        ("POST", "/api/stations/revoke") => {
            let machine_id = parse_flat_json(&body)
                .ok()
                .and_then(|f| f.get("machine_id").cloned())
                .unwrap_or_default();
            if machine_id.is_empty() || !validate_machine_id(&machine_id) {
                let _ = write_http_response(
                    &mut stream,
                    "400 Bad Request",
                    "application/json; charset=utf-8",
                    r#"{"ok":false,"error":"Thiếu mã máy cần xóa."}"#.as_bytes(),
                );
            } else {
                match server.revoke_station(&machine_id) {
                    Ok(revoked) => {
                        let json = format!(r#"{{"ok":true,"revoked":{revoked}}}"#);
                        let _ = write_http_response(
                            &mut stream,
                            "200 OK",
                            "application/json; charset=utf-8",
                            json.as_bytes(),
                        );
                    }
                    Err(e) => {
                        let json = format!(r#"{{"ok":false,"error":"{}"}}"#, json_escape(&e));
                        let _ = write_http_response(
                            &mut stream,
                            "400 Bad Request",
                            "application/json; charset=utf-8",
                            json.as_bytes(),
                        );
                    }
                }
            }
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
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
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
            let room = query_room_filter(query, &server.room_name());
            match server.attendance_entries(&date, room.as_deref()) {
                Ok(entries) => {
                    let json = serialize_attendance_json(&date, room.as_deref(), &entries);
                    let _ = write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/json; charset=utf-8",
                        json.as_bytes(),
                    );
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
                    let _ = write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/json; charset=utf-8",
                        json.as_bytes(),
                    );
                }
                Err(err) => {
                    let status = if err.starts_with("Không tìm thấy") {
                        "404 Not Found"
                    } else {
                        "400 Bad Request"
                    };
                    let body = format!(r#"{{"ok":false,"error":"{}"}}"#, json_escape(&err));
                    let _ = write_http_response(
                        &mut stream,
                        status,
                        "application/json; charset=utf-8",
                        body.as_bytes(),
                    );
                }
            }
        }
        ("GET", "/api/attendance/export") => {
            let date = query_date(query);
            let room = query_room_filter(query, &server.room_name());
            match server.attendance_csv(&date, room.as_deref()) {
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
            let room = query_room_filter(query, &server.room_name());
            match server
                .activity_entries(&date, room.as_deref())
                .map(|e| filter_activity(e, query))
            {
                Ok(entries) => {
                    let json = serialize_activity_json(&date, room.as_deref(), &entries);
                    let _ = write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/json; charset=utf-8",
                        json.as_bytes(),
                    );
                }
                Err(err) => respond_bad_request(&mut stream, &err),
            }
        }
        ("GET", "/api/activity-log/export") => {
            let date = query_date(query);
            let room = query_room_filter(query, &server.room_name());
            match server
                .activity_entries(&date, room.as_deref())
                .map(|e| crate::records::activity_csv_bytes(&filter_activity(e, query)))
            {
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
                    let _ = write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/json; charset=utf-8",
                        json.as_bytes(),
                    );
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
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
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
                    let _ = write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/json; charset=utf-8",
                        json.as_bytes(),
                    );
                }
                Err(message) => respond_bad_request(&mut stream, &message),
            }
        }
        ("GET", "/api/settings/teacher-password") => {
            let status = server.teacher_password_status();
            let json = format!(
                r#"{{"ok":true,"password_set":{},"pairing_active":{},"pairing_expires_in_secs":{},"pairing_attempts_left":{}}}"#,
                status.password_set,
                status.pairing_active,
                status.pairing_expires_in_secs,
                status.pairing_attempts_left
            );
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
        }
        ("POST", "/api/settings/teacher-password") => {
            // Mật khẩu chỉ đi trong body JSON qua API localhost có token,
            // không bao giờ nằm trên URL/nhật ký. Bắt buộc confirm:true
            // (giao diện hỏi xác nhận trước, nhất là khi đặt lại) và hai
            // ô mật khẩu khớp nhau; server kiểm tra lại cả hai.
            match parse_flat_json(&body) {
                Ok(fields) => {
                    let password = fields.get("password").cloned().unwrap_or_default();
                    let confirm_password =
                        fields.get("confirm_password").cloned().unwrap_or_default();
                    let confirmed = fields.get("confirm").map(|v| v == "true").unwrap_or(false);
                    if !confirmed {
                        respond_bad_request(
                            &mut stream,
                            "Thầy xác nhận đặt lại mật khẩu trong hộp thoại trước giúp em.",
                        );
                        return;
                    }
                    match server.set_teacher_password(&password, &confirm_password) {
                        Ok(outcome) => {
                            let json = format!(
                                r#"{{"ok":true,"password_set":true,"pushed":{},"skipped_old_agent":{},"push_failed":{},"online":{},"message":"{}"}}"#,
                                outcome.pushed,
                                outcome.skipped_old_agent,
                                outcome.push_failed,
                                outcome.online,
                                json_escape(&format!(
                                    "Đã lưu mật khẩu giáo viên (chỉ lưu bản băm). Đã đẩy mật khẩu mới cho {}/{} máy đang kết nối. Máy đang tắt hoặc agent cũ vẫn giữ mật khẩu cũ cho tới khi ghép nối/cài lại bằng mã ghép nối mới.",
                                    outcome.pushed, outcome.online
                                ))
                            );
                            let _ = write_http_response(
                                &mut stream,
                                "200 OK",
                                "application/json; charset=utf-8",
                                json.as_bytes(),
                            );
                        }
                        Err(message) => respond_bad_request(&mut stream, &message),
                    }
                }
                Err(message) => respond_bad_request(&mut stream, &message),
            }
        }
        ("POST", "/api/settings/pairing-code") => match server.generate_pairing_code() {
            Ok(info) => {
                let json = format!(
                    r#"{{"ok":true,"code":"{}","expires_in_secs":{},"room_name":"{}"}}"#,
                    json_escape(&info.code),
                    info.expires_in_secs,
                    json_escape(&info.room_name)
                );
                let _ = write_http_response(
                    &mut stream,
                    "200 OK",
                    "application/json; charset=utf-8",
                    json.as_bytes(),
                );
            }
            Err(message) => respond_bad_request(&mut stream, &message),
        },
        ("POST", "/api/settings/pairing-code/cancel") => {
            let cancelled = server.cancel_pairing_code();
            let json = format!(r#"{{"ok":true,"cancelled":{cancelled}}}"#);
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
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
                ("Chọn thư mục lưu bài đã thu", current.collect_dir.clone())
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
                            let _ = write_http_response(
                                &mut stream,
                                "200 OK",
                                "application/json; charset=utf-8",
                                json.as_bytes(),
                            );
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
                            let _ = write_http_response(
                                &mut stream,
                                "400 Bad Request",
                                "application/json; charset=utf-8",
                                json.as_bytes(),
                            );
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
                    let _ = write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/json; charset=utf-8",
                        json.as_bytes(),
                    );
                }
                Err(message) => {
                    let json = format!(
                        r#"{{"ok":false,"path":"","send_dir":"{}","collect_dir":"{}","error":"{}"}}"#,
                        json_escape(&current.send_dir),
                        json_escape(&current.collect_dir),
                        json_escape(&message)
                    );
                    let _ = write_http_response(
                        &mut stream,
                        "501 Not Implemented",
                        "application/json; charset=utf-8",
                        json.as_bytes(),
                    );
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
                            format!(r#"{{"name":"{}","size":{}}}"#, json_escape(name), size)
                        })
                        .collect();
                    let json = format!(
                        r#"{{"send_dir":"{}","files":[{}]}}"#,
                        json_escape(&settings.send_dir),
                        rows.join(",")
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
                        r#"{{"ok":false,"send_dir":"{}","files":[],"error":"{}"}}"#,
                        json_escape(&settings.send_dir),
                        json_escape(&message)
                    );
                    let _ = write_http_response(
                        &mut stream,
                        "400 Bad Request",
                        "application/json; charset=utf-8",
                        json.as_bytes(),
                    );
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
            let dest_subdir =
                match validate_dest_subdir(query.and_then(|q| query_param(q, "subdir")).as_deref())
                {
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
                    let _ = write_http_response(
                        &mut stream,
                        err.status,
                        "application/json; charset=utf-8",
                        body.as_bytes(),
                    );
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
                    match server.send_folder_packets_report(
                        targets.as_option(),
                        &packets,
                        &scan.root_name,
                        scan.total_bytes,
                    ) {
                        Ok(report) => {
                            let sent = report.sent;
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
                            if !report.message.is_empty() {
                                message.push(' ');
                                message.push_str(&report.message);
                            }
                            if sent == 0 && report.skipped_exam_machine_ids.is_empty() {
                                message.push_str(" Chưa có máy học sinh nào đang kết nối để nhận.");
                            }
                            let ids: Vec<String> =
                                request_ids.iter().map(|id| id.to_string()).collect();
                            let json = format!(
                                r#"{{"ok":true,"files":{},"bytes":{},"sent":{},"skipped_exam":{},"skipped_machine_ids":{},"exam_blocker":{},"request_id":{},"request_ids":[{}],"message":"{}"}}"#,
                                total_files,
                                scan.total_bytes,
                                sent,
                                report.skipped_exam_machine_ids.len(),
                                serialize_string_array(&report.skipped_exam_machine_ids),
                                serialize_exam_blocker_json(report.exam_blocker.as_ref()),
                                request_ids.first().copied().unwrap_or(0),
                                ids.join(","),
                                json_escape(&message)
                            );
                            let _ = write_http_response(
                                &mut stream,
                                "200 OK",
                                "application/json; charset=utf-8",
                                json.as_bytes(),
                            );
                        }
                        Err(err) => {
                            let body = format!(
                                r#"{{"ok":false,"files":{},"bytes":{},"sent":0,"skipped_exam":{},"skipped_machine_ids":{},"exam_blocker":{},"message":"{}","error":"{}"}}"#,
                                total_files,
                                scan.total_bytes,
                                err.skipped_exam_machine_ids.len(),
                                serialize_string_array(&err.skipped_exam_machine_ids),
                                serialize_exam_blocker_json(err.exam_blocker.as_ref()),
                                json_escape(&err.message),
                                json_escape(&err.message)
                            );
                            let _ = write_http_response(
                                &mut stream,
                                if err.exam_blocker.is_some() {
                                    "409 Conflict"
                                } else {
                                    "500 Internal Server Error"
                                },
                                "application/json; charset=utf-8",
                                body.as_bytes(),
                            );
                        }
                    }
                }
                Err(message) => {
                    let body = format!(
                        r#"{{"ok":false,"files":0,"bytes":0,"sent":0,"message":"{}"}}"#,
                        json_escape(&message)
                    );
                    let _ = write_http_response(
                        &mut stream,
                        "400 Bad Request",
                        "application/json; charset=utf-8",
                        body.as_bytes(),
                    );
                }
            }
        }
        ("POST", "/api/action/usb-lock") => match parse_bool_param(query, "locked") {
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
        },
        ("GET", p) if p.starts_with("/api/thumb/") => {
            let raw_id = &p["/api/thumb/".len()..];
            let machine_id = url_decode(raw_id, false);
            match server.latest_thumb_shared(&machine_id) {
                Some(entry) if !entry.1.is_empty() => {
                    let fmt = &entry.0;
                    let content_type =
                        if fmt.eq_ignore_ascii_case("jpeg") || fmt.eq_ignore_ascii_case("jpg") {
                            "image/jpeg"
                        } else {
                            "image/bmp"
                        };
                    let _ = write_http_response(&mut stream, "200 OK", content_type, &entry.1);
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
            respond_rooms(
                &mut stream,
                &server,
                &room_hooks,
                RoomsAction::Create(&body),
            );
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
                    respond_rooms(
                        &mut stream,
                        &server,
                        &room_hooks,
                        RoomsAction::Edit(&id, &body),
                    );
                }
                Some((id, "delete")) => {
                    let id = url_decode(id, false);
                    respond_rooms(
                        &mut stream,
                        &server,
                        &room_hooks,
                        RoomsAction::Delete(&id, &body),
                    );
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
        ("GET", "/api/room-schedule") => {
            respond_schedule_list(&mut stream, &server, &room_hooks, query);
        }
        ("POST", "/api/room-schedule") => {
            respond_schedule_create(&mut stream, &server, &room_hooks, &body);
        }
        ("POST", p) if p.starts_with("/api/room-schedule/") => {
            let rest = &p["/api/room-schedule/".len()..];
            match rest.split_once('/') {
                Some((id, "delete-occurrence")) => {
                    let id = url_decode(id, false);
                    respond_schedule_delete_occurrence(&mut stream, &server, &id, &body);
                }
                Some((id, "delete")) => {
                    let id = url_decode(id, false);
                    respond_schedule_delete_series(&mut stream, &server, &id, &body);
                }
                _ => {
                    let _ = write_http_response(
                        &mut stream,
                        "404 Not Found",
                        "application/json; charset=utf-8",
                        br#"{"ok":false,"error":"Unknown room-schedule endpoint"}"#,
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
                None => (
                    false,
                    "Bản chương trình này chưa hỗ trợ sửa tường lửa từ giao diện.".to_string(),
                ),
            };
            let (fw_state, fw_message) = firewall_hooks
                .as_ref()
                .map(|h| (h.status)())
                .unwrap_or_else(|| ("unknown".to_string(), String::new()));
            let json = format!(
                r#"{{"ok":{},"message":"{}","firewall_state":"{}","firewall_message":"{}"}}"#,
                ok,
                json_escape(&message),
                json_escape(&fw_state),
                json_escape(&fw_message)
            );
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
        }
        ("POST", "/api/action/close-all") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::CloseAllStudentApps {
                request_id: req_id,
                extra_preserve: Vec::new(),
                force: true,
            };
            respond_action_result(
                &mut stream,
                req_id,
                dispatch_packet(&server, query, &packet),
            );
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
            respond_action_result(
                &mut stream,
                req_id,
                dispatch_packet(&server, query, &packet),
            );
        }
        ("POST", "/api/action/clear-desktop") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::ClearDesktop {
                request_id: req_id,
                archive_first: true,
                preserve_shortcuts: true,
            };
            respond_action_result(
                &mut stream,
                req_id,
                dispatch_packet(&server, query, &packet),
            );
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
                    .send_collect_report(targets.as_option(), &packet, exam)
                    .map_err(ActionError::from_dispatch),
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
            respond_action_result(
                &mut stream,
                req_id,
                dispatch_packet(&server, query, &packet),
            );
        }
        ("POST", "/api/action/unlock") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::SetScreenLock {
                request_id: req_id,
                locked: false,
                message: "Giáo viên đã mở khóa màn hình.".to_string(),
            };
            respond_action_result(
                &mut stream,
                req_id,
                dispatch_packet(&server, query, &packet),
            );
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
            respond_action_result(
                &mut stream,
                req_id,
                dispatch_packet(&server, query, &packet),
            );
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
                query.and_then(|q| query_param(q, "subnet")).as_deref(),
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
            respond_action_result(
                &mut stream,
                req_id,
                dispatch_packet(&server, query, &packet),
            );
        }
        ("POST", "/api/action/refresh-thumb") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::RequestThumb { request_id: req_id };
            respond_action_result(
                &mut stream,
                req_id,
                dispatch_packet(&server, query, &packet),
            );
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
                    width: 480,
                    height: 270,
                    interval_ms: 2500,
                    quality: 70,
                }
            };
            respond_action_result(
                &mut stream,
                req_id,
                dispatch_packet(&server, query, &packet),
            );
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
            // Đích chỉ định có máy thuộc ca: chặn hẳn, báo lỗi để
            // hoãn điểm danh. Đích cả lớp: bỏ qua máy thuộc ca, trả
            // kèm máy bỏ qua + ca chặn cho giao diện báo rõ.
            let res = parse_targets(query).and_then(|targets| {
                server
                    .send_checkin_report(targets.as_option(), &packet)
                    .map_err(ActionError::from_dispatch)
            });
            respond_checkin_result(&mut stream, req_id, res);
        }
        ("POST", "/api/action/checkin-cancel") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let packet = TeacherPacket::CancelCheckIn { request_id: req_id };
            // dispatch -> lan_server clears checkin_pending for stations reached.
            respond_action_result(
                &mut stream,
                req_id,
                dispatch_packet(&server, query, &packet),
            );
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
                        .map(crate::lan_server::DispatchReport::sent_only)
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
                    match validate_machine_number(&number).and_then(|n| {
                        server
                            .assign_machine_number(&machine_id, &n)
                            .map(|sent| (n, sent))
                    }) {
                        Ok((number, sent)) => {
                            let json = format!(
                                r#"{{"ok":true,"request_id":{req_id},"sent":{sent},"machine_id":"{}","machine_number":"{}","saved":true}}"#,
                                json_escape(&machine_id),
                                json_escape(&number)
                            );
                            let _ = write_http_response(
                                &mut stream,
                                "200 OK",
                                "application/json; charset=utf-8",
                                json.as_bytes(),
                            );
                        }
                        Err(message) => respond_bad_request(&mut stream, &message),
                    }
                }
                (Some(_), Ok(_)) => respond_bad_request(
                    &mut stream,
                    "machine-number requires exactly one machine in targets (not targets=all)",
                ),
                (None, _) => {
                    respond_bad_request(&mut stream, "Missing required query parameter: number")
                }
                (_, Err(err)) => respond_action_result(&mut stream, req_id, Err(err)),
            }
        }
        ("POST", "/api/action/hand-clear") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            match parse_targets(query) {
                Ok(targets) => {
                    let res = server
                        .clear_hand_and_notify(targets.as_option(), req_id)
                        .map(crate::lan_server::DispatchReport::sent_only)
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
                        .send_rules_report(
                            targets.as_option(),
                            req_id,
                            params.internet_lock,
                            params.app_lock,
                            params.sensitive_keywords,
                            params.coccoc_lock,
                        )
                        .map_err(ActionError::from_dispatch);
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
                    respond_action_result(
                        &mut stream,
                        req_id,
                        dispatch_packet(&server, query, &packet),
                    );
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
                query.and_then(|q| query_param(q, "broadcast")).as_deref(),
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
                Ok(crate::lan_server::DispatchReport::sent_only(sent))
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
            let dest_subdir =
                match validate_dest_subdir(query.and_then(|q| query_param(q, "subdir")).as_deref())
                {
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
            respond_action_result(
                &mut stream,
                req_id,
                dispatch_packet(&server, query, &packet),
            );
        }
        ("GET", "/api/mobile/status") => {
            let json = mobile_lan.status().to_json();
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
        }
        ("POST", "/api/mobile/enable") => {
            let ttl_minutes = if body.is_empty() {
                MOBILE_DEFAULT_TTL_MINS
            } else {
                parse_flat_json(&body)
                    .ok()
                    .and_then(|f| f.get("ttl_minutes").and_then(|v| v.parse::<u64>().ok()))
                    .unwrap_or(MOBILE_DEFAULT_TTL_MINS)
            };
            let spawn_ctx = ctx.clone();
            match mobile_lan.enable(ttl_minutes, move |listener, port, stop_flag| {
                spawn_mobile_lan_listener(listener, port, stop_flag, spawn_ctx)
            }) {
                Ok(snap) => {
                    let mins = (snap.remaining_secs + 59) / 60;
                    let _ = server.append_class_log(
                        "info",
                        &format!(
                            "Đã bật điều khiển qua Điện thoại LAN (cổng {}, hiệu lực {} phút)",
                            snap.port, mins
                        ),
                    );
                    let json = snap.to_json();
                    let _ = write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/json; charset=utf-8",
                        json.as_bytes(),
                    );
                }
                Err(message) => {
                    let body = format!(r#"{{"ok":false,"error":"{}"}}"#, json_escape(&message));
                    let _ = write_http_response(
                        &mut stream,
                        "500 Internal Server Error",
                        "application/json; charset=utf-8",
                        body.as_bytes(),
                    );
                }
            }
        }
        ("POST", "/api/mobile/disable") => {
            let was_enabled = mobile_lan.disable();
            if was_enabled {
                let _ = server.append_class_log("info", "Đã tắt điều khiển qua Điện thoại LAN");
            }
            let json = mobile_lan.status().to_json();
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
        }
        ("POST", "/api/mobile/rotate-pin") => match mobile_lan.rotate_pin() {
            Ok(snap) => {
                let _ = server.append_class_log(
                    "info",
                    "Đã đổi mã PIN Điện thoại LAN mới và ngắt các phiên cũ",
                );
                let json = snap.to_json();
                let _ = write_http_response(
                    &mut stream,
                    "200 OK",
                    "application/json; charset=utf-8",
                    json.as_bytes(),
                );
            }
            Err(message) => {
                let body = format!(r#"{{"ok":false,"error":"{}"}}"#, json_escape(&message));
                let _ = write_http_response(
                    &mut stream,
                    "400 Bad Request",
                    "application/json; charset=utf-8",
                    body.as_bytes(),
                );
            }
        },
        ("POST", "/api/mobile/firewall-repair") => {
            let port = mobile_lan.active_port().unwrap_or(DEFAULT_MOBILE_HTTP_PORT);
            let (ok, message) = match repair_mobile_firewall(port) {
                Ok(m) => (true, m),
                Err(e) => (false, e),
            };
            let fw = mobile_firewall_status(port);
            let json = format!(
                r#"{{"ok":{},"message":"{}","firewall_state":"{}","firewall_message":"{}"}}"#,
                ok,
                json_escape(&message),
                json_escape(fw.state),
                json_escape(&fw.message)
            );
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
        }
        ("POST", "/api/mobile/login") => {
            if kind != BridgeKind::MobileLan {
                let _ = write_http_response(
                    &mut stream,
                    "403 Forbidden",
                    "application/json; charset=utf-8",
                    r#"{"ok":false,"error":"Chỉ dùng khi đăng nhập từ Điện thoại LAN."}"#
                        .as_bytes(),
                );
                return;
            }
            let pin = match parse_flat_json(&body) {
                Ok(fields) => fields.get("pin").cloned().unwrap_or_default(),
                Err(_) => {
                    respond_bad_request(&mut stream, "Cần gửi JSON {\"pin\":\"123456\"}.");
                    return;
                }
            };
            match mobile_lan.verify_pin_and_login(peer_ip, &pin) {
                PinLoginOutcome::Ok {
                    token,
                    remaining_secs,
                } => {
                    let _ = server.append_class_log(
                        "info",
                        &format!("Điện thoại LAN {peer_ip} đã đăng nhập điều khiển phòng máy"),
                    );
                    let json = format!(
                        r#"{{"ok":true,"token":"{}","expires_in_secs":{},"room_name":"{}"}}"#,
                        json_escape(&token),
                        remaining_secs,
                        json_escape(&server.room_name())
                    );
                    let _ = write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/json; charset=utf-8",
                        json.as_bytes(),
                    );
                }
                PinLoginOutcome::InvalidPin { attempts_left } => {
                    let msg = format!(
                        "Mã PIN chưa đúng. Còn {attempts_left} lần thử trước khi tạm khóa 5 phút."
                    );
                    let json = format!(
                        r#"{{"ok":false,"attempts_left":{attempts_left},"error":"{}"}}"#,
                        json_escape(&msg)
                    );
                    let _ = write_http_response(
                        &mut stream,
                        "401 Unauthorized",
                        "application/json; charset=utf-8",
                        json.as_bytes(),
                    );
                }
                PinLoginOutcome::LockedOut { retry_after_secs } => {
                    let mins = (retry_after_secs + 59) / 60;
                    let msg = format!(
                        "Nhập sai mã PIN quá nhiều lần. Vui lòng thử lại sau khoảng {mins} phút."
                    );
                    let json = format!(
                        r#"{{"ok":false,"locked":true,"retry_after_secs":{retry_after_secs},"error":"{}"}}"#,
                        json_escape(&msg)
                    );
                    let _ = write_http_response(
                        &mut stream,
                        "429 Too Many Requests",
                        "application/json; charset=utf-8",
                        json.as_bytes(),
                    );
                }
                PinLoginOutcome::Disabled => {
                    let _ = write_http_response(
                        &mut stream,
                        "403 Forbidden",
                        "application/json; charset=utf-8",
                        r#"{"ok":false,"error":"Kết nối Điện thoại LAN đã tắt hoặc hết hạn."}"#
                            .as_bytes(),
                    );
                }
            }
        }
        ("POST", "/api/mobile/logout") => {
            if kind == BridgeKind::MobileLan {
                if let Some(tok) = header_value(&request_head, "x-qlpm-token") {
                    mobile_lan.logout_session(tok);
                }
            }
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                br#"{"ok":true}"#,
            );
        }
        ("GET", "/api/monitors") => {
            let monitors = enumerate_monitors();
            let mut items = Vec::with_capacity(monitors.len());
            for m in monitors {
                items.push(format!(
                    r#"{{"index":{},"name":"{}","width":{},"height":{},"primary":{}}}"#,
                    m.index,
                    json_escape(&m.name),
                    m.width,
                    m.height,
                    m.primary
                ));
            }
            let json = format!(r#"{{"monitors":[{}]}}"#, items.join(","));
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
        }

        ("GET", "/api/update/status") => {
            let json = serialize_update_status_json(&server.update_status());
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
        }
        ("POST", "/api/update/package/pick") => match server.pick_update_package() {
            Ok(Some(_)) => {
                let json = serialize_update_status_json(&server.update_status());
                let _ = write_http_response(
                    &mut stream,
                    "200 OK",
                    "application/json; charset=utf-8",
                    json.as_bytes(),
                );
            }
            Ok(None) => {
                let json = format!(
                    r#"{{"ok":true,"cancelled":true,"status":{}}}"#,
                    serialize_update_status_json(&server.update_status())
                );
                let _ = write_http_response(
                    &mut stream,
                    "200 OK",
                    "application/json; charset=utf-8",
                    json.as_bytes(),
                );
            }
            Err(e) => respond_bad_request(&mut stream, &e),
        },
        ("POST", "/api/update/package/adjacent") => match server.use_adjacent_update_package() {
            Ok(_) => {
                let json = serialize_update_status_json(&server.update_status());
                let _ = write_http_response(
                    &mut stream,
                    "200 OK",
                    "application/json; charset=utf-8",
                    json.as_bytes(),
                );
            }
            Err(e) => respond_bad_request(&mut stream, &e),
        },
        ("POST", "/api/update/start") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let mode = match query
                .and_then(|q| query_param(q, "mode"))
                .unwrap_or_else(|| "now".into())
                .as_str()
            {
                "now" | "1" => qlpm_common::update::UPDATE_MODE_NOW,
                "after-lesson" | "2" => qlpm_common::update::UPDATE_MODE_AFTER_LESSON,
                "on-restart" | "3" => qlpm_common::update::UPDATE_MODE_ON_RESTART,
                _ => {
                    respond_bad_request(
                        &mut stream,
                        "Chế độ cập nhật phải là now, after-lesson hoặc on-restart.",
                    );
                    return;
                }
            };
            let delay: u64 = query
                .and_then(|q| query_param(q, "delay_minutes"))
                .and_then(|v| v.parse().ok())
                .unwrap_or(45);
            match parse_targets(query) {
                Ok(targets) => {
                    let res = server
                        .start_update_report(req_id, targets.as_option(), mode, delay)
                        .map(crate::lan_server::DispatchReport::sent_only)
                        .map_err(|err| {
                            if err.exam_blocker.is_some()
                                || err.message.contains("Đang trình chiếu")
                                || err.message.contains("đang thu bài")
                                || err.message.contains("đang điểm danh")
                            {
                                ActionError::from_dispatch(err)
                            } else {
                                ActionError::bad_request(err.message)
                            }
                        });
                    respond_action_result(&mut stream, req_id, res);
                }
                Err(e) => respond_action_result(&mut stream, req_id, Err(e)),
            }
        }
        ("POST", "/api/update/pause") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            respond_action_result(
                &mut stream,
                req_id,
                server
                    .pause_update(true)
                    .map(|_| crate::lan_server::DispatchReport::sent_only(1))
                    .map_err(ActionError::bad_request),
            );
        }
        ("POST", "/api/update/resume") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            respond_action_result(
                &mut stream,
                req_id,
                server
                    .pause_update(false)
                    .map(|_| crate::lan_server::DispatchReport::sent_only(1))
                    .map_err(ActionError::bad_request),
            );
        }
        ("POST", "/api/update/cancel") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            respond_action_result(
                &mut stream,
                req_id,
                server
                    .cancel_update()
                    .map(|_| crate::lan_server::DispatchReport::sent_only(1))
                    .map_err(ActionError::bad_request),
            );
        }
        ("POST", "/api/update/retry") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            respond_action_result(
                &mut stream,
                req_id,
                server
                    .retry_update_report(req_id)
                    .map(crate::lan_server::DispatchReport::sent_only)
                    .map_err(|err| {
                        if err.exam_blocker.is_some() {
                            ActionError::from_dispatch(err)
                        } else {
                            ActionError::bad_request(err.message)
                        }
                    }),
            );
        }
        ("GET", "/api/broadcast/status") => {
            let json = server.broadcast_status().to_json();
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
        }
        ("POST", "/api/broadcast/start") => {
            let body_fields = if body.iter().any(|b| !b.is_ascii_whitespace()) {
                match parse_flat_json(&body) {
                    Ok(map) => map,
                    Err(e) => {
                        respond_bad_request(&mut stream, &format!("JSON không hợp lệ: {e}"));
                        return;
                    }
                }
            } else {
                std::collections::BTreeMap::new()
            };
            let param = |key: &str| -> Option<String> {
                body_fields
                    .get(key)
                    .cloned()
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| {
                        query
                            .and_then(|q| query_param(q, key))
                            .filter(|s| !s.trim().is_empty())
                    })
            };
            let kind_str = param("kind").unwrap_or_else(|| "teacher".to_string());
            let source = match kind_str.trim().to_ascii_lowercase().as_str() {
                "teacher" | "gv" => {
                    let monitor_index = param("monitor")
                        .and_then(|s| s.parse::<usize>().ok())
                        .unwrap_or(0);
                    BroadcastSource::Teacher { monitor_index }
                }
                "student" | "hs" => {
                    let Some(machine_id) = param("source") else {
                        respond_bad_request(&mut stream, "Thiếu mã máy học sinh nguồn (source).");
                        return;
                    };
                    let machine_id = machine_id.trim().to_string();
                    if !validate_machine_id(&machine_id) {
                        respond_bad_request(&mut stream, "Mã máy học sinh nguồn không hợp lệ.");
                        return;
                    }
                    BroadcastSource::Student { machine_id }
                }
                _ => {
                    respond_bad_request(
                        &mut stream,
                        "Tham số kind phải là 'teacher' hoặc 'student'.",
                    );
                    return;
                }
            };
            let mode = match param("mode")
                .unwrap_or_else(|| "locked".to_string())
                .trim()
                .to_ascii_lowercase()
                .as_str()
            {
                "locked" | "1" => BROADCAST_MODE_LOCKED,
                "window" | "2" => BROADCAST_MODE_WINDOW,
                _ => {
                    respond_bad_request(
                        &mut stream,
                        "Tham số mode phải là 'locked' (1) hoặc 'window' (2).",
                    );
                    return;
                }
            };
            let profile = match param("profile") {
                None => BroadcastProfile::Slide,
                Some(raw) => match BroadcastProfile::parse(&raw) {
                    Some(p) => p,
                    None => {
                        respond_bad_request(
                            &mut stream,
                            "Tham số profile phải là 'slide', 'video' hoặc 'h264'.",
                        );
                        return;
                    }
                },
            };
            let fps = profile.clamp_fps(
                param("fps")
                    .and_then(|s| s.parse::<u8>().ok())
                    .unwrap_or_else(|| profile.default_fps()),
            );
            let targets_raw = param("targets").unwrap_or_else(|| "all".to_string());
            let targets_vec: Option<Vec<String>> = if targets_raw.trim().eq_ignore_ascii_case("all")
            {
                None
            } else {
                let mut list = Vec::new();
                for part in targets_raw.split(',') {
                    let id = part.trim();
                    if id.is_empty() {
                        continue;
                    }
                    if !validate_machine_id(id) {
                        respond_bad_request(
                            &mut stream,
                            &format!("Mã máy đích không hợp lệ: '{id}'."),
                        );
                        return;
                    }
                    list.push(id.to_string());
                }
                if list.is_empty() {
                    respond_bad_request(&mut stream, "Danh sách máy đích trống.");
                    return;
                }
                Some(list)
            };
            let custom_label = param("label");
            // audio mặc định tắt khi client không gửi trường này.
            let audio = match parse_broadcast_audio(param("audio").as_deref()) {
                Ok(v) => v,
                Err(msg) => {
                    respond_bad_request(&mut stream, &msg);
                    return;
                }
            };
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            match server.start_broadcast_report(
                req_id,
                source,
                mode,
                fps,
                profile,
                targets_vec.as_deref(),
                audio,
                custom_label.as_deref(),
            ) {
                Ok(snap) => {
                    let mode_txt = if mode == BROADCAST_MODE_LOCKED {
                        "khóa phím/chuột"
                    } else {
                        "cửa sổ thu phóng"
                    };
                    let _ = server.append_class_log(
                        "info",
                        &format!(
                            "Bắt đầu chiếu: {} ({mode_txt}, hồ sơ {}, {fps} fps, {}/{} máy tương thích{})",
                            snap.label,
                            profile.as_str(),
                            snap.compatible_count,
                            snap.target_count,
                            if snap.audio_enabled {
                                ", kèm âm thanh máy giáo viên"
                            } else if audio {
                                ", yêu cầu âm thanh đã bỏ qua (chỉ chiếu màn hình GV mới có tiếng)"
                            } else {
                                ""
                            }
                        ),
                    );
                    let json = snap.to_json();
                    let _ = write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/json; charset=utf-8",
                        json.as_bytes(),
                    );
                }
                Err(err) => {
                    if err.exam_blocker.is_some() {
                        respond_action_result(
                            &mut stream,
                            req_id,
                            Err(ActionError::from_dispatch(err)),
                        );
                    } else {
                        respond_bad_request(&mut stream, &err.message);
                    }
                }
            }
        }
        ("POST", "/api/broadcast/stop") => {
            let req_id = next_req_id.fetch_add(1, Ordering::SeqCst);
            let was_active = server.broadcast_status().active;
            let snap = server.stop_broadcast(req_id);
            if was_active {
                let _ = server.append_class_log("info", "Đã dừng chiếu màn hình");
            }
            let json = snap.to_json();
            let _ = write_http_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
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
