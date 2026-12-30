//! API kiểm tra lý thuyết (chỉ máy giáo viên): ngân hàng đề, ca thi,
//! chấm tự luận, xuất điểm; đợt 2 thêm ảnh Word, sẵn sàng chi tiết,
//! tạm dừng/tiếp tục, chuyển máy, nhật ký vi phạm, sửa đáp án chấm lại,
//! thống kê câu hỏi và phiếu phúc khảo. Điện thoại LAN bị chặn ở
//! is_desktop_only_route.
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

fn stations_info(server: &TeacherServerHandle) -> Vec<crate::exam::StationInfo> {
    server
        .connected_stations()
        .iter()
        .map(|st| crate::exam::StationInfo {
            machine_id: st.machine_id.clone(),
            online: true,
            exam_cap: st.exam_supported,
            exam_v2_cap: st.exam_v2_supported,
            exam_v3_cap: st.exam_v3_supported,
            version: st.agent_version.clone(),
            locked: st.locked,
            internet_lock: st.internet_lock,
            usb_locked: st.usb_locked,
            usb_lock_error: st.usb_lock_error.clone(),
            active_app: st.active_app.clone(),
            window_title: st.window_title.clone(),
            user_name: st.user_name.clone(),
            hostname: st.hostname.clone(),
            last_seen_unix: st.last_seen_unix,
        })
        .collect()
}

/// Ảnh nhúng trích từ Word gửi kèm preview/save:
/// `images:[{id,mime,data_b64}]` (giới hạn kiểm tra ở validate_exam).
fn images_from_json(v: &Json) -> Vec<qlpm_common::exam::ExamImage> {
    match v.get("images") {
        Some(Json::Arr(items)) => items
            .iter()
            .take(64)
            .map(|item| qlpm_common::exam::ExamImage {
                id: item.s("id"),
                mime: item.s("mime"),
                data_b64: item.s("data_b64"),
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn roster_from_json(v: &Json) -> Vec<(String, String, String)> {
    let mut roster = Vec::new();
    if let Some(Json::Arr(items)) = v.get("roster") {
        for item in items {
            roster.push((item.s("student_id"), item.s("name"), item.s("machine_id")));
        }
    }
    roster
}

fn send_start_payloads(
    server: &TeacherServerHandle,
    next_req_id: &AtomicU64,
) -> (usize, Vec<String>) {
    send_start_payloads_to(server, next_req_id, None)
}

fn send_start_payloads_to(
    server: &TeacherServerHandle,
    next_req_id: &AtomicU64,
    only_machine: Option<&str>,
) -> (usize, Vec<String>) {
    let manager = server.exam_manager();
    let needs_v2 = manager.session_needs_v2();
    let needs_v3 = manager.session_needs_v3();
    let stations = server.connected_stations();
    let mut sent = 0usize;
    let mut not_ready = Vec::new();
    for (machine_id, session_id, student_name, class_name, remaining, show_score, payload) in
        manager.start_payloads()
    {
        if only_machine.map(|only| only != machine_id).unwrap_or(false) {
            continue;
        }
        // Không gửi gói kiểm tra cho máy bản cũ chưa quảng bá khả năng
        // (gói lạ làm agent cũ ngắt phiên); đề đợt 2 cũng không gửi cho
        // máy chỉ hỗ trợ đợt 1.
        let supported = stations
            .iter()
            .find(|st| st.machine_id == machine_id)
            .map(|st| {
                st.exam_supported
                    && (!needs_v2 || st.exam_v2_supported)
                    && (!needs_v3 || st.exam_v3_supported)
            })
            .unwrap_or(false);
        if !supported {
            not_ready.push(machine_id);
            continue;
        }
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
    let stations = server.connected_stations();
    let mut sent = 0usize;
    for (machine_id, session_id, remaining) in manager.control_targets() {
        if let Some(only) = only_machine {
            if only != machine_id {
                continue;
            }
        }
        // Lệnh đợt 2 (4 tạm dừng, 5 tiếp tục, 6 chuyển máy, 7 mở lại)
        // chỉ gửi máy đợt 2: agent đợt 1 hiểu mã 4 là đóng bài.
        let supported = stations
            .iter()
            .find(|st| st.machine_id == machine_id)
            .map(|st| st.exam_supported && (action <= 3 || st.exam_v2_supported))
            .unwrap_or(false);
        if !supported {
            continue;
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

/// Gửi gói dò sẵn sàng tới các máy đợt 2 rồi chờ tối đa ~2,5 giây cho
/// máy trả lời. Trả số máy đã trả lời.
fn probe_machines(
    server: &TeacherServerHandle,
    next_req_id: &AtomicU64,
    exam_id: &str,
    machines: &[String],
) -> usize {
    let manager = server.exam_manager();
    let (probe_id, targets, expected_images, expected_bytes) =
        manager.begin_probe(exam_id, machines);
    let stations = server.connected_stations();
    let mut sent_to: Vec<String> = Vec::new();
    for machine_id in &targets {
        let v2 = stations
            .iter()
            .find(|st| &st.machine_id == machine_id)
            .map(|st| st.exam_v2_supported)
            .unwrap_or(false);
        if !v2 {
            continue;
        }
        let packet = TeacherPacket::ExamProbe {
            request_id: next_req_id.fetch_add(1, Ordering::SeqCst),
            probe_id: probe_id.clone(),
            expected_images,
            expected_image_bytes: expected_bytes,
        };
        if server.send_to_station(machine_id, &packet).is_ok() {
            sent_to.push(machine_id.clone());
        }
    }
    if sent_to.is_empty() {
        return 0;
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(2500);
    loop {
        let received = manager.probe_received_count(&probe_id, &sent_to);
        if received >= sent_to.len() || std::time::Instant::now() >= deadline {
            return received;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

fn practical_from_json(
    v: &Json,
) -> Result<
    (
        qlpm_common::practical::PracticalConfig,
        Vec<qlpm_common::practical::PracticalFileData>,
    ),
    String,
> {
    use qlpm_common::practical::*;
    let Some(p) = v.get("practical") else {
        return Ok((PracticalConfig::default(), Vec::new()));
    };
    if !p.b("enabled", false) {
        return Ok((PracticalConfig::default(), Vec::new()));
    }
    let strings = |key: &str| -> Vec<String> {
        match p.get(key) {
            Some(Json::Arr(items)) => items
                .iter()
                .filter_map(|item| match item {
                    Json::Str(s) => Some(s.clone()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    };
    let mut criteria = Vec::new();
    if let Some(Json::Arr(items)) = p.get("criteria") {
        for item in items {
            criteria.push(PracticalCriterion {
                id: item.s("id"),
                label: item.s("label"),
                max_milli: item.n("max_milli") as i64,
            });
        }
    }
    let mut checks = Vec::new();
    if let Some(Json::Arr(items)) = p.get("checks") {
        for item in items {
            checks.push(PracticalCheck {
                id: item.s("id"),
                criterion_id: item.s("criterion_id"),
                kind: item.s("kind"),
                relative_path: item.s("relative_path"),
                sheet: item.s("sheet"),
                cell: item.s("cell"),
                expected: item.s("expected"),
                points_milli: item.n("points_milli") as i64,
                label: item.s("label"),
            });
        }
    }
    let mut required_files = Vec::new();
    if let Some(Json::Arr(items)) = p.get("required_files") {
        for item in items {
            match item {
                Json::Str(path) => required_files.push(RequiredFile {
                    relative_path: path.clone(),
                    min_bytes: 1,
                }),
                _ => required_files.push(RequiredFile {
                    relative_path: item.s("relative_path"),
                    min_bytes: item.n("min_bytes") as u64,
                }),
            }
        }
    }
    let mut starter_data = Vec::new();
    if let Some(Json::Arr(items)) = p.get("starter_files") {
        for item in items {
            let data = qlpm_common::exam::base64_decode(&item.s("data_b64")).ok_or_else(|| {
                format!("File dữ liệu '{}' không đọc được.", item.s("relative_path"))
            })?;
            starter_data.push(PracticalFileData {
                relative_path: item.s("relative_path"),
                data,
            });
        }
    }
    let config = PracticalConfig {
        enabled: true,
        instructions: p.s("instructions"),
        theory_points_milli: p.n("theory_points_milli") as i64,
        practical_points_milli: p.n("practical_points_milli") as i64,
        allowed_apps: strings("allowed_apps"),
        lock_internet: p.b("lock_internet", true),
        lock_usb: p.b("lock_usb", true),
        block_other_apps: p.b("block_other_apps", true),
        autosave_secs: p.n("autosave_secs") as u32,
        required_files,
        starter_files: Vec::new(),
        criteria,
        checks,
    };
    Ok((config, starter_data))
}

fn send_practical_start(
    server: &TeacherServerHandle,
    next_req_id: &AtomicU64,
    only_machine: Option<&str>,
) -> usize {
    let manager = server.exam_manager();
    let stations = server.connected_stations();
    let mut sent = 0usize;
    for (machine_id, session_id, config_text, folder_name, remaining, files) in
        manager.practical_start_payloads(only_machine)
    {
        let supported = stations
            .iter()
            .find(|st| st.machine_id == machine_id)
            .map(|st| st.exam_v3_supported)
            .unwrap_or(false);
        if !supported {
            continue;
        }
        let start = TeacherPacket::ExamPracticalStart {
            request_id: next_req_id.fetch_add(1, Ordering::SeqCst),
            session_id: session_id.clone(),
            config_text,
            folder_name,
            remaining_secs: remaining.max(0) as u32,
        };
        if server.send_to_station(&machine_id, &start).is_err() {
            continue;
        }
        let transfer_id = format!("starter-{session_id}");
        let mut ok = true;
        for file in files {
            let sha = file.sha256_hex();
            let total = file.data.len() as u64;
            let mut offset = 0usize;
            loop {
                let end = (offset + 1024 * 1024).min(file.data.len());
                let packet = TeacherPacket::ExamPracticalFileChunk {
                    request_id: next_req_id.fetch_add(1, Ordering::SeqCst),
                    session_id: session_id.clone(),
                    transfer_id: transfer_id.clone(),
                    relative_path: file.relative_path.clone(),
                    offset: offset as u64,
                    total_size: total,
                    sha256_hex: sha.clone(),
                    data: file.data[offset..end].to_vec(),
                };
                if server.send_to_station(&machine_id, &packet).is_err() {
                    ok = false;
                    break;
                }
                if end >= file.data.len() {
                    break;
                }
                offset = end;
            }
            if !ok {
                break;
            }
        }
        if ok {
            sent += 1;
        }
    }
    sent
}

fn send_practical_control(
    server: &TeacherServerHandle,
    next_req_id: &AtomicU64,
    action: u8,
    only_machine: Option<&str>,
    message: &str,
) -> usize {
    let manager = server.exam_manager();
    if !manager.session_needs_v3() {
        return 0;
    }
    let stations = server.connected_stations();
    let mut sent = 0usize;
    // Danh sách đích độc lập với gói đề để lệnh thu/mở khóa vẫn tới máy
    // khi ca đang đóng hoặc đã kết thúc.
    for (machine_id, session_id, remaining) in manager.control_targets() {
        if only_machine.map(|m| m != machine_id).unwrap_or(false) {
            continue;
        }
        let supported = stations
            .iter()
            .find(|st| st.machine_id == machine_id)
            .map(|st| st.exam_v3_supported)
            .unwrap_or(false);
        if !supported {
            continue;
        }
        let packet = TeacherPacket::ExamPracticalControl {
            request_id: next_req_id.fetch_add(1, Ordering::SeqCst),
            session_id,
            action,
            remaining_secs: remaining.max(0) as u32,
            message: message.to_string(),
            payload: String::new(),
        };
        if server.send_to_station(&machine_id, &packet).is_ok() {
            sent += 1;
        }
    }
    sent
}

fn send_practical_locks(server: &TeacherServerHandle, next_req_id: &AtomicU64, targets: &[String]) {
    let manager = server.exam_manager();
    let Some(config) = manager.practical_config() else {
        return;
    };
    if !config.enabled {
        return;
    }
    if config.lock_internet {
        let _ = server.send_rules(
            Some(targets),
            next_req_id.fetch_add(1, Ordering::SeqCst),
            Some(true),
            None,
            None,
            None,
        );
    }
    if config.lock_usb {
        for machine_id in targets {
            let packet = TeacherPacket::SetUsbLock {
                request_id: next_req_id.fetch_add(1, Ordering::SeqCst),
                locked: true,
            };
            let _ = server.send_to_station(machine_id, &packet);
        }
    }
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
                    images_from_json(&v),
                );
                respond_json(stream, "200 OK", &out);
            }
        }
        ("POST", "/api/exam/save") => {
            if let Some(v) = json_body(stream) {
                match manager.save_exam(
                    &v.s("title"),
                    &v.s("subject"),
                    &v.s("grade"),
                    &v.s("text"),
                    images_from_json(&v),
                ) {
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
                send_practical_control(
                    server,
                    next_req_id,
                    1,
                    None,
                    "Hết giờ, thu cả phần thực hành.",
                );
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
                &manager.session_json(&stations_info(server)),
            );
        }
        ("POST", "/api/exam/start") => {
            if let Some(v) = json_body(stream) {
                let roster = roster_from_json(&v);
                let lock_internet = v.b("lock_internet", true);
                let practical = match practical_from_json(&v) {
                    Ok(value) => value,
                    Err(e) => {
                        respond_err(stream, &e);
                        return true;
                    }
                };
                match manager.create_session_with_practical(
                    &v.s("exam_id"),
                    &v.s("class_name"),
                    v.n("duration_mins") as u32,
                    v.b("show_score", false),
                    lock_internet || practical.0.lock_internet,
                    roster.clone(),
                    practical.0,
                    practical.1,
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
                        let ids: Vec<String> = roster.iter().map(|r| r.2.clone()).collect();
                        send_practical_locks(server, next_req_id, &ids);
                        let (sent, not_ready) = send_start_payloads(server, next_req_id);
                        send_practical_start(server, next_req_id, None);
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
                        send_practical_control(
                            server,
                            next_req_id,
                            1,
                            if machine.is_empty() {
                                None
                            } else {
                                Some(&machine)
                            },
                            "Giáo viên thu cả phần thực hành.",
                        );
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
        ("POST", "/api/exam/finish") => {
            if let Some(v) = json_body(stream) {
                let force = v.b("force", false);
                match manager.finish(force) {
                    Ok((finished, pending)) => {
                        if finished {
                            // Chỉ mở khóa sau khi đã thu/kiểm chứng đủ,
                            // hoặc giáo viên ép kết thúc và chấp nhận giữ
                            // bản chưa thu trên máy học sinh.
                            send_practical_control(
                                server,
                                next_req_id,
                                2,
                                None,
                                "Ca kiểm tra đã kết thúc.",
                            );
                            send_control(server, next_req_id, 3, None, "Ca kiểm tra đã kết thúc.");
                            respond_json(
                                stream,
                                "200 OK",
                                &format!(
                                    r#"{{"ok":true,"finished":true,"pending":{pending},"message":"Đã kết thúc ca kiểm tra."}}"#
                                ),
                            );
                        } else {
                            send_practical_control(
                                server,
                                next_req_id,
                                1,
                                None,
                                "Kết thúc ca, thu và kiểm chứng phần thực hành.",
                            );
                            send_control(
                                server,
                                next_req_id,
                                2,
                                None,
                                "Hết giờ làm bài, hệ thống đang thu và kiểm chứng bài.",
                            );
                            respond_json(
                                stream,
                                "200 OK",
                                &format!(
                                    r#"{{"ok":true,"finished":false,"pending":{pending},"message":"Đang thu và kiểm chứng bài của {pending} học sinh; máy vẫn giữ khóa tới khi thu đủ."}}"#
                                ),
                            );
                        }
                    }
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/reopen") => {
            if let Some(v) = json_body(stream) {
                let machine = v.s("machine_id");
                match manager.reopen(&machine) {
                    Ok(()) => {
                        // Gửi lại đề + bài đã làm, rồi lệnh mở khóa nộp
                        // (máy đợt 2) để học sinh sửa và nộp lại.
                        let (sent, _) = send_start_payloads_to(server, next_req_id, Some(&machine));
                        let _ = sent;
                        send_control(
                            server,
                            next_req_id,
                            7,
                            Some(&machine),
                            "Thầy cô đã mở lại bài. Em sửa và nộp lại nhé!",
                        );
                        send_practical_start(server, next_req_id, Some(&machine));
                        send_practical_control(
                            server,
                            next_req_id,
                            5,
                            Some(&machine),
                            "Thầy cô đã mở lại phần thực hành.",
                        );
                        if manager.paused_remaining().is_some() {
                            send_control(
                                server,
                                next_req_id,
                                4,
                                Some(&machine),
                                "Ca kiểm tra đang tạm dừng. Em chờ thầy cô tiếp tục nhé.",
                            );
                        }
                        respond_ok(stream);
                    }
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/readiness") => {
            if let Some(v) = json_body(stream) {
                let roster = roster_from_json(&v);
                let machines: Vec<String> = roster.iter().map(|r| r.2.clone()).collect();
                // Dò thật từng máy đợt 2 (đồng hồ/WebView2/khóa/danh tính)
                // rồi mới kết luận sẵn sàng chi tiết.
                probe_machines(server, next_req_id, &v.s("exam_id"), &machines);
                match practical_from_json(&v) {
                    Ok((config, _)) => respond_json(
                        stream,
                        "200 OK",
                        &manager.readiness_json_with_practical(
                            &v.s("exam_id"),
                            &roster,
                            &stations_info(server),
                            if config.enabled { Some(config) } else { None },
                        ),
                    ),
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/pause") => match manager.pause() {
            Ok(remaining) => {
                send_practical_control(server, next_req_id, 3, None, "Tạm dừng phần thực hành.");
                send_control(
                    server,
                    next_req_id,
                    4,
                    None,
                    "Thầy cô tạm dừng bài kiểm tra. Em chờ hướng dẫn tiếp theo nhé.",
                );
                respond_json(
                    stream,
                    "200 OK",
                    &format!(r#"{{"ok":true,"remaining_secs":{remaining}}}"#),
                );
            }
            Err(e) => respond_err(stream, &e),
        },
        ("POST", "/api/exam/resume") => match manager.resume() {
            Ok(remaining) => {
                send_practical_control(server, next_req_id, 4, None, "Tiếp tục phần thực hành.");
                send_control(server, next_req_id, 5, None, "Tiếp tục làm bài nhé!");
                let _ = remaining;
                respond_ok(stream);
            }
            Err(e) => respond_err(stream, &e),
        },
        ("POST", "/api/exam/transfer") => {
            if let Some(v) = json_body(stream) {
                let from = v.s("from_machine_id");
                let to = v.s("to_machine_id");
                let force = v.b("force", false);
                let stations = server.connected_stations();
                let destination = stations.iter().find(|st| st.machine_id == to);
                let destination_ok = destination
                    .map(|st| {
                        st.exam_supported
                            && (!manager.session_needs_v2() || st.exam_v2_supported)
                            && (!manager.session_needs_v3() || st.exam_v3_supported)
                    })
                    .unwrap_or(false);
                if !destination_ok {
                    respond_err(
                        stream,
                        "Máy đích chưa kết nối hoặc chưa cập nhật đủ phiên bản kiểm tra; chưa chuyển bài.",
                    );
                } else {
                    let begun = manager.begin_transfer(&from, &to, &v.s("reason"));
                    match begun {
                        Err(e) => respond_err(stream, &e),
                        Ok(_student_name) => {
                            // Pha 1: máy cũ vẫn trong danh sách lớp để
                            // máy giáo viên nhận và kiểm chứng phần sửa
                            // mới nhất sau lần tự sao lưu cuối.
                            send_control(
                                server,
                                next_req_id,
                                2,
                                Some(&from),
                                "Thầy cô đang chuyển bài sang máy khác, hệ thống thu bài hiện tại.",
                            );
                            send_practical_control(
                                server,
                                next_req_id,
                                1,
                                Some(&from),
                                "Thu phần thực hành mới nhất để chuyển máy.",
                            );
                            let mut ready = manager.transfer_ready(&from);
                            if !force {
                                for _ in 0..125 {
                                    if ready {
                                        break;
                                    }
                                    std::thread::sleep(std::time::Duration::from_millis(200));
                                    ready = manager.transfer_ready(&from);
                                }
                            }
                            if !ready && !force {
                                let _ = manager.cancel_transfer(&from);
                                send_start_payloads_to(server, next_req_id, Some(&from));
                                send_control(
                                    server,
                                    next_req_id,
                                    7,
                                    Some(&from),
                                    "Chưa chuyển máy được, em làm tiếp trên máy này nhé!",
                                );
                                send_practical_start(server, next_req_id, Some(&from));
                                send_practical_control(
                                    server,
                                    next_req_id,
                                    5,
                                    Some(&from),
                                    "Chuyển máy đã hủy, em làm tiếp phần thực hành.",
                                );
                                respond_err(
                                    stream,
                                    "Chưa thu/kiểm chứng đủ bài mới nhất từ máy cũ nên chưa chuyển máy. Thầy kiểm tra kết nối/file đang mở rồi thử lại, hoặc chọn chuyển cưỡng bức để khôi phục tới lần sao lưu cuối.",
                                );
                            } else {
                                match manager.commit_transfer(
                                    &from,
                                    &to,
                                    &v.s("reason"),
                                    force && !ready,
                                ) {
                                    Err(e) => {
                                        let _ = manager.cancel_transfer(&from);
                                        respond_err(stream, &e);
                                    }
                                    Ok(student_name) => {
                                        send_practical_locks(server, next_req_id, &[to.clone()]);
                                        if manager.active_lock_internet() {
                                            let _ = server.send_rules(
                                                Some(&[to.clone()]),
                                                next_req_id.fetch_add(1, Ordering::SeqCst),
                                                Some(true),
                                                None,
                                                None,
                                                None,
                                            );
                                        }
                                        let (sent, not_ready) =
                                            send_start_payloads_to(server, next_req_id, Some(&to));
                                        let _ = sent;
                                        send_practical_start(server, next_req_id, Some(&to));
                                        if manager.paused_remaining().is_some() {
                                            send_practical_control(
                                                server,
                                                next_req_id,
                                                3,
                                                Some(&to),
                                                "Ca kiểm tra đang tạm dừng.",
                                            );
                                            send_control(
                                                server,
                                                next_req_id,
                                                4,
                                                Some(&to),
                                                "Ca kiểm tra đang tạm dừng. Em chờ thầy cô tiếp tục nhé.",
                                            );
                                        }
                                        // Pha 2 xong mới đóng/mở khóa máy cũ.
                                        if let Some((_, session_id, remaining)) = manager
                                            .control_targets()
                                            .into_iter()
                                            .find(|target| target.0 == to)
                                        {
                                            let stations = server.connected_stations();
                                            if stations
                                                .iter()
                                                .find(|st| st.machine_id == from)
                                                .map(|st| st.exam_v2_supported)
                                                .unwrap_or(false)
                                            {
                                                let packet = TeacherPacket::ExamControl {
                                                    request_id: next_req_id
                                                        .fetch_add(1, Ordering::SeqCst),
                                                    session_id: session_id.clone(),
                                                    action: 6,
                                                    remaining_secs: remaining.max(0) as u32,
                                                    message: "Bài của em đã được chuyển sang máy khác theo hướng dẫn của thầy cô.".to_string(),
                                                };
                                                let _ = server.send_to_station(&from, &packet);
                                            }
                                            if stations
                                                .iter()
                                                .find(|st| st.machine_id == from)
                                                .map(|st| st.exam_v3_supported)
                                                .unwrap_or(false)
                                            {
                                                let packet = TeacherPacket::ExamPracticalControl {
                                                    request_id: next_req_id
                                                        .fetch_add(1, Ordering::SeqCst),
                                                    session_id,
                                                    action: 2,
                                                    remaining_secs: remaining.max(0) as u32,
                                                    message:
                                                        "Bài thực hành đã chuyển sang máy khác."
                                                            .to_string(),
                                                    payload: String::new(),
                                                };
                                                let _ = server.send_to_station(&from, &packet);
                                            }
                                        }
                                        respond_json(
                                            stream,
                                            "200 OK",
                                            &format!(
                                                r#"{{"ok":true,"student_name":"{}","forced":{},"not_ready":[{}]}}"#,
                                                json_escape(&student_name),
                                                force && !ready,
                                                not_ready
                                                    .iter()
                                                    .map(|m| format!("\"{}\"", json_escape(m)))
                                                    .collect::<Vec<_>>()
                                                    .join(",")
                                            ),
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        ("GET", "/api/exam/violations") => {
            respond_json(stream, "200 OK", &manager.violations_json());
        }
        ("POST", "/api/exam/violation-handle") => {
            if let Some(v) = json_body(stream) {
                match manager.handle_violation(
                    &v.s("machine_id"),
                    &v.s("violation_id"),
                    &v.s("status"),
                    &v.s("note"),
                ) {
                    Ok(()) => respond_ok(stream),
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("GET", "/api/exam/session-questions") => {
            respond_json(stream, "200 OK", &manager.session_questions_json());
        }
        ("POST", "/api/exam/correct-answer") => {
            if let Some(v) = json_body(stream) {
                match manager.correct_answer(&v.s("qid"), &v.s("correct_text"), &v.s("reason")) {
                    Ok(summary) => respond_json(
                        stream,
                        "200 OK",
                        &format!(r#"{{"ok":true,"message":"{}"}}"#, json_escape(&summary)),
                    ),
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("GET", "/api/exam/stats") => {
            respond_json(stream, "200 OK", &manager.stats_json());
        }
        ("POST", "/api/exam/appeal") => {
            if let Some(v) = json_body(stream) {
                match manager.appeal_html(&v.s("machine_id")) {
                    Ok(html) => {
                        let _ = write_http_response(
                            stream,
                            "200 OK",
                            "text/html; charset=utf-8",
                            html.as_bytes(),
                        );
                    }
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/probe-session") => {
            // Dò lại sẵn sàng cho ca đang chạy (cập nhật checks từng máy).
            probe_machines(server, next_req_id, "", &[]);
            respond_json(
                stream,
                "200 OK",
                &manager.session_json(&stations_info(server)),
            );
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
        ("GET", "/api/exam/practical-queue") => {
            respond_json(stream, "200 OK", &manager.practical_queue_json());
        }
        ("POST", "/api/exam/practical-score") => {
            if let Some(v) = json_body(stream) {
                match manager.set_practical_score(
                    &v.s("machine_id"),
                    &v.s("criterion_id"),
                    v.n("points_milli") as i64,
                    &v.s("comment"),
                ) {
                    Ok(()) => respond_ok(stream),
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/practical-accept-auto") => {
            if let Some(v) = json_body(stream) {
                match manager.accept_practical_auto(&v.s("machine_id")) {
                    Ok(()) => respond_ok(stream),
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/practical-autosave") => {
            if let Some(v) = json_body(stream) {
                let machine = v.s("machine_id");
                let sent = send_practical_control(
                    server,
                    next_req_id,
                    7,
                    if machine.is_empty() {
                        None
                    } else {
                        Some(&machine)
                    },
                    "Giáo viên yêu cầu tự sao lưu thực hành ngay.",
                );
                respond_json(stream, "200 OK", &format!(r#"{{"ok":true,"sent":{sent}}}"#));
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
