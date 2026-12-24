//! Zero-dependency HTTP/1.1 bridge exposing the QLPM-AI v1.0 Teacher LAN server to the Teacher UI.
//!
//! Endpoints:
//! - `GET /` -> serves the Teacher dashboard HTML file (`text/html; charset=utf-8`)
//! - `GET /api/info` -> JSON metadata (`name`, `version`, `room_key`, `tcp_port`, `online_count`)
//! - `GET /api/stations` -> JSON array of live `ConnectedStationSnapshot`
//! - `GET /api/acks` -> JSON array of recent student `ActionAck` records (newest first)
//! - `GET /api/thumb/<machine_id>` -> raw `image/bmp` thumbnail bytes (or 404)
//! - `POST /api/action/close-all[?targets=...]` -> `TeacherPacket::CloseAllStudentApps`
//! - `POST /api/action/launch-all?program=<prog>[&maximize=true|false][&targets=...]` -> `TeacherPacket::LaunchApp`
//! - `POST /api/action/clear-desktop[?targets=...]` -> `TeacherPacket::ClearDesktop`
//! - `POST /api/action/collect[?source_dir=NopBai][&targets=...]` -> `TeacherPacket::CollectFiles`
//! - `POST /api/action/lock[?message=...][&targets=...]` -> `TeacherPacket::SetScreenLock { locked: true, .. }`
//! - `POST /api/action/unlock[?targets=...]` -> `TeacherPacket::SetScreenLock { locked: false, .. }`
//! - `POST /api/action/power?mode=shutdown|restart|cancel[&delay=10][&targets=...]` -> `TeacherPacket::Power`
//! - `POST /api/action/internet-lock?enabled=true|false[&subnet=...][&targets=...]` -> `TeacherPacket::SetHardInternetLock`
//! - `POST /api/action/refresh-thumb[?targets=...]` -> `TeacherPacket::RequestThumb`
//! - `POST /api/action/wol?macs=AA:BB:CC:DD:EE:FF,...[&broadcast=255.255.255.255]` -> UDP Wake-on-LAN
//! - `POST /api/action/send-file?filename=<name>[&subdir=BaiTap][&targets=...]` (raw body) -> `TeacherPacket::PushFile`

use crate::lan_server::{ConnectedStationSnapshot, TeacherServerHandle};
use qlpm_common::protocol::MAX_COLLECT_BYTES;
use qlpm_common::wire::TeacherPacket;
use qlpm_common::wol;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

const MAX_HTTP_HEADER_BYTES: usize = 64 * 1024;
const MAX_HTTP_BODY_BYTES: usize = 16 * 1024 * 1024;

/// Start the lightweight HTTP/1.1 bridge on `bind_addr` (supports port `0` for ephemeral test binding).
/// Returns `(bound_port, shutdown_flag)`.
pub fn start_http_bridge(
    bind_addr: &str,
    server: TeacherServerHandle,
    ui_html_path: PathBuf,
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

    thread::Builder::new()
        .name("qlpm-http-bridge".to_string())
        .spawn(move || {
            while !shutdown_clone.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _peer)) => {
                        let srv = server.clone();
                        let html_path = ui_html_path.clone();
                        let req_counter = Arc::clone(&next_req_id);
                        let _ = thread::Builder::new()
                            .name("qlpm-http-conn".to_string())
                            .spawn(move || {
                                handle_http_connection(stream, srv, html_path, req_counter)
                            });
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
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let (request_head, body) = match read_http_request(&mut stream) {
        Ok(req) => req,
        Err(_) => return,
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

    if method == "OPTIONS" {
        let _ = write_http_response(&mut stream, "204 No Content", "text/plain; charset=utf-8", b"");
        return;
    }

    let (path, query) = match raw_target.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (raw_target, None),
    };

    match (method, path) {
        ("GET", "/") => match fs::read(&ui_html_path) {
            Ok(bytes) => {
                let _ = write_http_response(&mut stream, "200 OK", "text/html; charset=utf-8", &bytes);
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
        ("GET", "/api/info") => {
            let online_count = server.connected_stations().len();
            let json = format!(
                r#"{{"name":"QLPM-AI","version":"v1.0","room_key":"{}","tcp_port":{},"online_count":{}}}"#,
                json_escape(server.room_key()),
                server.bound_tcp_port(),
                online_count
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
        ("GET", p) if p.starts_with("/api/thumb/") => {
            let raw_id = &p["/api/thumb/".len()..];
            let machine_id = url_decode(raw_id, false);
            match server.latest_thumb(&machine_id) {
                Some(bmp_bytes) if !bmp_bytes.is_empty() => {
                    let _ = write_http_response(&mut stream, "200 OK", "image/bmp", &bmp_bytes);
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
            let mode_str = query
                .and_then(|q| query_param(q, "mode"))
                .unwrap_or_else(|| "shutdown".to_string())
                .to_ascii_lowercase();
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
            let enabled = query
                .and_then(|q| query_param(q, "enabled"))
                .map(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"))
                .unwrap_or(true);
            let subnet = query
                .and_then(|q| query_param(q, "subnet"))
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "192.168.1.0/24".to_string());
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
                Err(errors.join("; "))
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

fn dispatch_packet(
    server: &TeacherServerHandle,
    query: Option<&str>,
    packet: &TeacherPacket,
) -> Result<usize, String> {
    let raw_targets = query
        .and_then(|q| query_param(q, "targets").or_else(|| query_param(q, "target")))
        .unwrap_or_default();

    let targets: Vec<String> = raw_targets
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect();

    if targets.is_empty() {
        return server.send_to_all(packet);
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
        Err(errors.join("; "))
    } else {
        Ok(sent)
    }
}

fn respond_action_result(stream: &mut TcpStream, req_id: u64, res: Result<usize, String>) {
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
                json_escape(&err)
            );
            let _ = write_http_response(
                stream,
                "500 Internal Server Error",
                "application/json; charset=utf-8",
                body.as_bytes(),
            );
        }
    }
}

fn read_http_request(stream: &mut TcpStream) -> Result<(String, Vec<u8>), String> {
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
            return Err("HTTP header vượt quá giới hạn".to_string());
        }
        let n = stream
            .read(&mut chunk)
            .map_err(|e| format!("Lỗi đọc HTTP request: {e}"))?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }

    let Some((head_len, sep_len)) = header_end else {
        return Ok((String::from_utf8_lossy(&buf).into_owned(), Vec::new()));
    };

    let head = String::from_utf8_lossy(&buf[..head_len]).into_owned();
    let content_length = parse_content_length(&head).min(MAX_HTTP_BODY_BYTES);
    let mut body = buf[head_len + sep_len..].to_vec();

    while body.len() < content_length {
        let remaining = content_length - body.len();
        let to_read = remaining.min(chunk.len());
        let n = stream
            .read(&mut chunk[..to_read])
            .map_err(|e| format!("Lỗi đọc HTTP body: {e}"))?;
        if n == 0 {
            break;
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
    let header = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
         Access-Control-Allow-Headers: Content-Type\r\n\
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
    for (idx, (machine_id, req_id, ok, summary)) in acks.iter().rev().take(30).enumerate() {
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
            r#"{{"machine_id":"{}","hostname":"{}","student_name":"{}","mac_address":"{}","peer_addr":"{}","active_app":"{}","window_title":"{}","cpu_pct":{},"ram_pct":{},"locked":{},"running_apps":{},"has_thumb":{},"thumb_size":{},"violations_count":{},"collected_files":{},"last_ack":{}}}"#,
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
    use qlpm_common::wire::AgentPacket;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn http_request(port: u16, raw_req: &[u8]) -> Vec<u8> {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(raw_req).unwrap();
        stream.flush().unwrap();
        let mut resp = Vec::new();
        stream.read_to_end(&mut resp).unwrap();
        resp
    }

    #[test]
    fn http_bridge_serves_info_stations_thumb_acks_and_actions_over_loopback() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("qlpm_http_test_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let html_path = dir.join("index.html");
        fs::write(&html_path, "<!doctype html><html><body>QLPM-AI v1.0 OK</body></html>").unwrap();

        let server = TeacherServer::start("127.0.0.1", 0, 0, "phongmay".into(), dir.clone()).unwrap();
        let tcp_port = server.bound_tcp_port();

        // Connect 1 simulated student station
        let mut agent = TcpStream::connect(("127.0.0.1", tcp_port)).unwrap();
        AgentPacket::Hello {
            room_key: "phongmay".into(),
            machine_id: "MAY01".into(),
            hostname: "LAB-01".into(),
            student_name: "Lê Minh \"An\"".into(),
            mac_address: "AA:BB:CC:DD:EE:11".into(),
        }
        .write_to(&mut agent)
        .unwrap();
        let _ = TeacherPacket::read_from(&mut agent).unwrap();

        let bmp = vec![0x42, 0x4D, 0x10, 0x20, 0x30];
        AgentPacket::ScreenThumb {
            width: 160,
            height: 90,
            format: "bmp".into(),
            image_bytes: bmp.clone(),
        }
        .write_to(&mut agent)
        .unwrap();
        AgentPacket::ActionAck {
            request_id: 99,
            ok: true,
            summary: "Sẵn sàng".into(),
        }
        .write_to(&mut agent)
        .unwrap();
        agent.flush().unwrap();

        // Wait until station, thumb, and ack are registered
        for _ in 0..100 {
            if server.latest_thumb("MAY01").is_some() && !server.recent_acks().is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }

        let (http_port, http_shutdown) =
            start_http_bridge("127.0.0.1:0", server.clone(), html_path).unwrap();
        assert!(http_port > 0);

        // 0. GET /api/info -> QLPM-AI v1.0 metadata
        let info_resp = http_request(
            http_port,
            b"GET /api/info HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        );
        let info_text = String::from_utf8(info_resp).unwrap();
        assert!(info_text.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(info_text.contains(r#""name":"QLPM-AI""#));
        assert!(info_text.contains(r#""version":"v1.0""#));
        assert!(info_text.contains(r#""room_key":"phongmay""#));

        // 1. GET /api/stations -> 200 OK + escaped JSON body
        let raw_resp = http_request(
            http_port,
            b"GET /api/stations HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        );
        let resp_text = String::from_utf8(raw_resp).unwrap();
        assert!(resp_text.starts_with("HTTP/1.1 200 OK\r\n"), "resp={resp_text}");
        let (_, body) = resp_text.split_once("\r\n\r\n").unwrap();
        assert!(body.starts_with('[') && body.ends_with(']'), "body={body}");
        assert!(body.contains(r#""machine_id":"MAY01""#));
        assert!(body.contains(r#""student_name":"Lê Minh \"An\"""#));
        assert!(body.contains(r#""has_thumb":true"#));

        // 1b. GET /api/acks -> recent acks
        let acks_resp = http_request(
            http_port,
            b"GET /api/acks HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        );
        let acks_text = String::from_utf8(acks_resp).unwrap();
        assert!(acks_text.contains(r#""machine_id":"MAY01""#));
        assert!(acks_text.contains(r#""request_id":99"#));

        // 2. GET /api/thumb/MAY01 -> 200 OK + exact BMP bytes
        let thumb_resp = http_request(
            http_port,
            b"GET /api/thumb/MAY01?t=123 HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        );
        let split_pos = thumb_resp
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .unwrap();
        let thumb_head = String::from_utf8_lossy(&thumb_resp[..split_pos]);
        assert!(thumb_head.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(thumb_head.contains("Content-Type: image/bmp"));
        assert_eq!(&thumb_resp[split_pos + 4..], bmp.as_slice());

        // 3. GET /api/thumb/UNKNOWN -> 404 Not Found
        let missing_thumb = http_request(
            http_port,
            b"GET /api/thumb/UNKNOWN HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        );
        let missing_text = String::from_utf8(missing_thumb).unwrap();
        assert!(missing_text.starts_with("HTTP/1.1 404 Not Found\r\n"));

        // 4. POST /api/action/launch-all?program=notepad.exe&targets=MAY01 -> delivered to agent
        let action_resp = http_request(
            http_port,
            b"POST /api/action/launch-all?program=notepad.exe&targets=MAY01 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n",
        );
        let action_text = String::from_utf8(action_resp).unwrap();
        assert!(action_text.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(action_text.contains(r#""sent":1"#));
        match TeacherPacket::read_from(&mut agent).unwrap() {
            TeacherPacket::LaunchApp { program, .. } => assert_eq!(program, "notepad.exe"),
            other => panic!("Expected LaunchApp, got {other:?}"),
        }

        // 5. POST /api/action/launch-all without program -> 400 Bad Request
        let bad_launch = http_request(
            http_port,
            b"POST /api/action/launch-all HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n",
        );
        assert!(String::from_utf8(bad_launch)
            .unwrap()
            .starts_with("HTTP/1.1 400 Bad Request\r\n"));

        // 6. Remaining POST action endpoints: close-all, clear-desktop, collect, lock, unlock, power, internet-lock, refresh-thumb, send-file
        let close_resp = http_request(
            http_port,
            b"POST /api/action/close-all HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n",
        );
        assert!(String::from_utf8(close_resp)
            .unwrap()
            .starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(matches!(
            TeacherPacket::read_from(&mut agent).unwrap(),
            TeacherPacket::CloseAllStudentApps { .. }
        ));

        let clear_resp = http_request(
            http_port,
            b"POST /api/action/clear-desktop HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n",
        );
        assert!(String::from_utf8(clear_resp)
            .unwrap()
            .starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(matches!(
            TeacherPacket::read_from(&mut agent).unwrap(),
            TeacherPacket::ClearDesktop { .. }
        ));

        let collect_resp = http_request(
            http_port,
            b"POST /api/action/collect HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n",
        );
        assert!(String::from_utf8(collect_resp)
            .unwrap()
            .starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(matches!(
            TeacherPacket::read_from(&mut agent).unwrap(),
            TeacherPacket::CollectFiles { .. }
        ));

        let lock_resp = http_request(
            http_port,
            b"POST /api/action/lock HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n",
        );
        assert!(String::from_utf8(lock_resp)
            .unwrap()
            .starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(matches!(
            TeacherPacket::read_from(&mut agent).unwrap(),
            TeacherPacket::SetScreenLock { locked: true, .. }
        ));

        let unlock_resp = http_request(
            http_port,
            b"POST /api/action/unlock HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n",
        );
        assert!(String::from_utf8(unlock_resp)
            .unwrap()
            .starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(matches!(
            TeacherPacket::read_from(&mut agent).unwrap(),
            TeacherPacket::SetScreenLock { locked: false, .. }
        ));

        let power_resp = http_request(
            http_port,
            b"POST /api/action/power?mode=shutdown&delay=10&targets=MAY01 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n",
        );
        assert!(String::from_utf8(power_resp)
            .unwrap()
            .starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(matches!(
            TeacherPacket::read_from(&mut agent).unwrap(),
            TeacherPacket::Power { mode: 1, delay_secs: 10, .. }
        ));

        let net_resp = http_request(
            http_port,
            b"POST /api/action/internet-lock?enabled=true HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n",
        );
        assert!(String::from_utf8(net_resp)
            .unwrap()
            .starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(matches!(
            TeacherPacket::read_from(&mut agent).unwrap(),
            TeacherPacket::SetHardInternetLock { enabled: true, .. }
        ));

        let thumb_req_resp = http_request(
            http_port,
            b"POST /api/action/refresh-thumb?targets=MAY01 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n",
        );
        assert!(String::from_utf8(thumb_req_resp)
            .unwrap()
            .starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(matches!(
            TeacherPacket::read_from(&mut agent).unwrap(),
            TeacherPacket::RequestThumb { .. }
        ));

        let payload = b"De thi Tin hoc 7 - QLPM-AI v1.0";
        let mut send_file_req = format!(
            "POST /api/action/send-file?filename=DeThi.txt&subdir=BaiTap&targets=MAY01 HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n",
            payload.len()
        )
        .into_bytes();
        send_file_req.extend_from_slice(payload);
        let send_file_resp = http_request(http_port, &send_file_req);
        assert!(String::from_utf8(send_file_resp)
            .unwrap()
            .starts_with("HTTP/1.1 200 OK\r\n"));
        match TeacherPacket::read_from(&mut agent).unwrap() {
            TeacherPacket::PushFile {
                dest_subdir,
                filename,
                data,
                ..
            } => {
                assert_eq!(dest_subdir, "BaiTap");
                assert_eq!(filename, "DeThi.txt");
                assert_eq!(data, payload);
            }
            other => panic!("Expected PushFile, got {other:?}"),
        }

        // 7. GET / -> serves UI HTML
        let ui_resp = http_request(
            http_port,
            b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        );
        let ui_text = String::from_utf8(ui_resp).unwrap();
        assert!(ui_text.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(ui_text.contains("QLPM-AI v1.0 OK"));

        http_shutdown.store(true, Ordering::SeqCst);
        server.shutdown();
        let _ = fs::remove_dir_all(&dir);
    }
}
