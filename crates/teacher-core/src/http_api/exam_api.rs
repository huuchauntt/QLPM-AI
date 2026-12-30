//! API kiểm tra lý thuyết (chỉ máy giáo viên): ngân hàng đề, ca thi,
//! chấm tự luận, xuất điểm. Điện thoại LAN bị chặn ở is_desktop_only_route.
use super::*;

#[derive(Debug, Clone)]
enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}
impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn s(&self, key: &str) -> String {
        match self.get(key) {
            Some(Json::Str(v)) => v.clone(),
            Some(Json::Num(n)) => format!("{n}"),
            _ => String::new(),
        }
    }
    fn b(&self, key: &str, default: bool) -> bool {
        match self.get(key) {
            Some(Json::Bool(v)) => *v,
            _ => default,
        }
    }
    fn n(&self, key: &str) -> f64 {
        match self.get(key) {
            Some(Json::Num(v)) => *v,
            Some(Json::Str(v)) => v.parse().unwrap_or(0.0),
            _ => 0.0,
        }
    }
}

fn parse_json(body: &[u8]) -> Result<Json, String> {
    let text = std::str::from_utf8(body).map_err(|_| "Dữ liệu không phải UTF-8".to_string())?;
    let chars: Vec<char> = text.chars().collect();
    let mut pos = 0usize;
    fn ws(c: &[char], p: &mut usize) {
        while *p < c.len() && c[*p].is_whitespace() {
            *p += 1;
        }
    }
    fn value(c: &[char], p: &mut usize) -> Result<Json, String> {
        ws(c, p);
        match c.get(*p) {
            Some('{') => {
                *p += 1;
                let mut out = Vec::new();
                ws(c, p);
                if c.get(*p) == Some(&'}') {
                    *p += 1;
                    return Ok(Json::Obj(out));
                }
                loop {
                    let k = match value(c, p)? {
                        Json::Str(s) => s,
                        _ => return Err("Khóa JSON không hợp lệ".into()),
                    };
                    ws(c, p);
                    if c.get(*p) != Some(&':') {
                        return Err("Thiếu dấu : trong JSON".into());
                    }
                    *p += 1;
                    let v = value(c, p)?;
                    out.push((k, v));
                    ws(c, p);
                    match c.get(*p) {
                        Some(',') => *p += 1,
                        Some('}') => {
                            *p += 1;
                            return Ok(Json::Obj(out));
                        }
                        _ => return Err("JSON đối tượng không hợp lệ".into()),
                    }
                }
            }
            Some('[') => {
                *p += 1;
                let mut out = Vec::new();
                ws(c, p);
                if c.get(*p) == Some(&']') {
                    *p += 1;
                    return Ok(Json::Arr(out));
                }
                loop {
                    out.push(value(c, p)?);
                    ws(c, p);
                    match c.get(*p) {
                        Some(',') => *p += 1,
                        Some(']') => {
                            *p += 1;
                            return Ok(Json::Arr(out));
                        }
                        _ => return Err("JSON mảng không hợp lệ".into()),
                    }
                }
            }
            Some('"') => {
                *p += 1;
                let mut s = String::new();
                loop {
                    match c.get(*p) {
                        None => return Err("Chuỗi JSON chưa đóng".into()),
                        Some('"') => {
                            *p += 1;
                            return Ok(Json::Str(s));
                        }
                        Some('\\') => {
                            *p += 1;
                            match c.get(*p) {
                                Some('n') => s.push('\n'),
                                Some('t') => s.push('\t'),
                                Some('r') => s.push('\r'),
                                Some('b') => s.push('\u{8}'),
                                Some('f') => s.push('\u{c}'),
                                Some('/') => s.push('/'),
                                Some('\\') => s.push('\\'),
                                Some('"') => s.push('"'),
                                Some('u') => {
                                    let hex: String = c.iter().skip(*p + 1).take(4).collect();
                                    let mut code = u32::from_str_radix(&hex, 16)
                                        .map_err(|_| "Mã \\u không hợp lệ".to_string())?;
                                    *p += 4;
                                    // Cặp surrogate cho ký tự ngoài BMP.
                                    if (0xD800..0xDC00).contains(&code)
                                        && c.get(*p + 1) == Some(&'\\')
                                        && c.get(*p + 2) == Some(&'u')
                                    {
                                        let hex2: String = c.iter().skip(*p + 3).take(4).collect();
                                        if let Ok(lo) = u32::from_str_radix(&hex2, 16) {
                                            if (0xDC00..0xE000).contains(&lo) {
                                                code = 0x10000
                                                    + ((code - 0xD800) << 10)
                                                    + (lo - 0xDC00);
                                                *p += 6;
                                            }
                                        }
                                    }
                                    s.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                                }
                                _ => return Err("Thoát chuỗi JSON không hợp lệ".into()),
                            }
                            *p += 1;
                        }
                        Some(ch) => {
                            s.push(*ch);
                            *p += 1;
                        }
                    }
                }
            }
            Some(_) => {
                let start = *p;
                while *p < c.len() && !matches!(c[*p], ',' | '}' | ']' | ' ' | '\n' | '\r' | '\t') {
                    *p += 1;
                }
                let tok: String = c[start..*p].iter().collect();
                match tok.as_str() {
                    "true" => Ok(Json::Bool(true)),
                    "false" => Ok(Json::Bool(false)),
                    "null" => Ok(Json::Null),
                    _ => tok
                        .parse::<f64>()
                        .map(Json::Num)
                        .map_err(|_| format!("Giá trị JSON không hợp lệ: {tok}")),
                }
            }
            None => Err("JSON rỗng".into()),
        }
    }
    let v = value(&chars, &mut pos)?;
    ws(&chars, &mut pos);
    if pos != chars.len() {
        return Err("JSON có dữ liệu thừa ở cuối".into());
    }
    Ok(v)
}

fn respond_json(stream: &mut TcpStream, status: &str, body: &str) {
    let _ = write_http_response(
        stream,
        status,
        "application/json; charset=utf-8",
        body.as_bytes(),
    );
}
fn respond_err(stream: &mut TcpStream, message: &str) {
    respond_json(
        stream,
        "400 Bad Request",
        &format!(r#"{{"ok":false,"error":"{}"}}"#, json_escape(message)),
    );
}
fn respond_ok(stream: &mut TcpStream) {
    respond_json(stream, "200 OK", r#"{"ok":true}"#);
}

fn stations_tuples(server: &TeacherServerHandle) -> Vec<(String, bool, bool, String)> {
    server
        .connected_stations()
        .iter()
        .map(|st| {
            (
                st.machine_id.clone(),
                true,
                st.exam_supported,
                st.agent_version.clone(),
            )
        })
        .collect()
}

fn send_start_payloads(
    server: &TeacherServerHandle,
    next_req_id: &AtomicU64,
) -> (usize, Vec<String>) {
    let manager = server.exam_manager();
    let mut sent = 0usize;
    let mut not_ready = Vec::new();
    for (machine_id, session_id, student_name, class_name, remaining, show_score, payload) in
        manager.start_payloads()
    {
        let packet = TeacherPacket::ExamStart {
            request_id: next_req_id.fetch_add(1, Ordering::SeqCst),
            session_id,
            student_name,
            class_name,
            remaining_secs: remaining.max(0) as u32,
            show_score,
            payload,
        };
        match server.send_to_station(&machine_id, &packet) {
            Ok(()) => sent += 1,
            Err(_) => not_ready.push(machine_id),
        }
    }
    (sent, not_ready)
}

fn send_control(
    server: &TeacherServerHandle,
    next_req_id: &AtomicU64,
    action: u8,
    only_machine: Option<&str>,
    message: &str,
) -> usize {
    let manager = server.exam_manager();
    let mut sent = 0usize;
    for (machine_id, session_id, _, _, remaining, _, _) in manager.start_payloads() {
        if let Some(only) = only_machine {
            if only != machine_id {
                continue;
            }
        }
        let packet = TeacherPacket::ExamControl {
            request_id: next_req_id.fetch_add(1, Ordering::SeqCst),
            session_id,
            action,
            remaining_secs: remaining.max(0) as u32,
            message: message.to_string(),
        };
        if server.send_to_station(&machine_id, &packet).is_ok() {
            sent += 1;
        }
    }
    sent
}

pub(super) fn handle_exam_api(
    stream: &mut TcpStream,
    server: &TeacherServerHandle,
    next_req_id: &AtomicU64,
    method: &str,
    path: &str,
    body: &[u8],
) -> bool {
    if !path.starts_with("/api/exam/") {
        return false;
    }
    let manager = server.exam_manager();
    let json_body = |stream: &mut TcpStream| -> Option<Json> {
        if body.is_empty() {
            return Some(Json::Obj(Vec::new()));
        }
        match parse_json(body) {
            Ok(v) => Some(v),
            Err(e) => {
                respond_err(stream, &e);
                None
            }
        }
    };
    match (method, path) {
        ("GET", "/api/exam/list") => {
            respond_json(stream, "200 OK", &manager.list_exams_json());
        }
        ("POST", "/api/exam/preview") => {
            if let Some(v) = json_body(stream) {
                let out = manager.parse_preview_json(
                    &v.s("title"),
                    &v.s("subject"),
                    &v.s("grade"),
                    &v.s("text"),
                );
                respond_json(stream, "200 OK", &out);
            }
        }
        ("POST", "/api/exam/save") => {
            if let Some(v) = json_body(stream) {
                match manager.save_exam(&v.s("title"), &v.s("subject"), &v.s("grade"), &v.s("text"))
                {
                    Ok(id) => respond_json(
                        stream,
                        "200 OK",
                        &format!(r#"{{"ok":true,"id":"{}"}}"#, json_escape(&id)),
                    ),
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/delete") => {
            if let Some(v) = json_body(stream) {
                match manager.delete_exam(&v.s("id")) {
                    Ok(()) => respond_ok(stream),
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("GET", "/api/exam/status") => {
            let expired = manager.expire_if_needed();
            if expired {
                send_control(
                    server,
                    next_req_id,
                    2,
                    None,
                    "Hết giờ, bài đã được thu tự động.",
                );
            }
            respond_json(
                stream,
                "200 OK",
                &manager.session_json(&stations_tuples(server)),
            );
        }
        ("POST", "/api/exam/start") => {
            if let Some(v) = json_body(stream) {
                let mut roster = Vec::new();
                if let Some(Json::Arr(items)) = v.get("roster") {
                    for item in items {
                        roster.push((item.s("student_id"), item.s("name"), item.s("machine_id")));
                    }
                }
                let lock_internet = v.b("lock_internet", true);
                match manager.create_session(
                    &v.s("exam_id"),
                    &v.s("class_name"),
                    v.n("duration_mins") as u32,
                    v.b("show_score", false),
                    lock_internet,
                    roster.clone(),
                ) {
                    Ok(session_id) => {
                        if lock_internet {
                            let ids: Vec<String> = roster.iter().map(|r| r.2.clone()).collect();
                            let _ = server.send_rules(
                                Some(&ids),
                                next_req_id.fetch_add(1, Ordering::SeqCst),
                                Some(true),
                                None,
                                None,
                                None,
                            );
                        }
                        let (sent, not_ready) = send_start_payloads(server, next_req_id);
                        let not_ready_json = not_ready
                            .iter()
                            .map(|m| format!("\"{}\"", json_escape(m)))
                            .collect::<Vec<_>>()
                            .join(",");
                        respond_json(
                            stream,
                            "200 OK",
                            &format!(
                                r#"{{"ok":true,"session_id":"{}","sent":{},"not_ready":[{}]}}"#,
                                json_escape(&session_id),
                                sent,
                                not_ready_json
                            ),
                        );
                    }
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/extend") => {
            if let Some(v) = json_body(stream) {
                match manager.extend(v.n("mins") as u32) {
                    Ok(()) => {
                        send_control(
                            server,
                            next_req_id,
                            1,
                            None,
                            "Giáo viên đã gia hạn thời gian.",
                        );
                        respond_ok(stream);
                    }
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/collect") => {
            if let Some(v) = json_body(stream) {
                let machine = v.s("machine_id");
                let result = if machine.is_empty() {
                    manager.collect_all()
                } else {
                    manager.collect_one(&machine)
                };
                match result {
                    Ok(()) => {
                        send_control(
                            server,
                            next_req_id,
                            2,
                            if machine.is_empty() {
                                None
                            } else {
                                Some(&machine)
                            },
                            "Giáo viên thu bài.",
                        );
                        respond_ok(stream);
                    }
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/finish") => match manager.finish() {
            Ok(()) => {
                send_control(server, next_req_id, 3, None, "Ca kiểm tra đã kết thúc.");
                respond_ok(stream);
            }
            Err(e) => respond_err(stream, &e),
        },
        ("POST", "/api/exam/reopen") => {
            if let Some(v) = json_body(stream) {
                let machine = v.s("machine_id");
                match manager.reopen(&machine) {
                    Ok(()) => {
                        // Gửi lại đề + bài đã làm để học sinh làm tiếp.
                        let (sent, _) = send_start_payloads(server, next_req_id);
                        let _ = sent;
                        respond_ok(stream);
                    }
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("GET", "/api/exam/essay-queue") => {
            respond_json(stream, "200 OK", &manager.essay_queue_json());
        }
        ("POST", "/api/exam/essay-score") => {
            if let Some(v) = json_body(stream) {
                match manager.set_essay_score(
                    &v.s("machine_id"),
                    &v.s("qid"),
                    v.n("points_milli") as i64,
                    &v.s("comment"),
                ) {
                    Ok(()) => respond_ok(stream),
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("GET", "/api/exam/export.csv") => {
            let _ = write_http_response(
                stream,
                "200 OK",
                "text/csv; charset=utf-8",
                manager.export_csv().as_bytes(),
            );
        }
        ("GET", "/api/exam/export.xlsx") => {
            let _ = write_http_response(
                stream,
                "200 OK",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                &manager.export_xlsx(),
            );
        }
        _ => respond_err(stream, "Đường dẫn kiểm tra không tồn tại."),
    }
    true
}
