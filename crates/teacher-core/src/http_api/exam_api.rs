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
    fn arr_str(&self, key: &str) -> Vec<String> {
        match self.get(key) {
            Some(Json::Arr(items)) => items
                .iter()
                .filter_map(|item| match item {
                    Json::Str(v) => Some(v.clone()),
                    _ => None,
                })
                .collect(),
            Some(Json::Str(v)) if !v.trim().is_empty() => vec![v.clone()],
            _ => Vec::new(),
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

/// Thông tin máy cho trạng thái ca: ca thuộc phòng khác thì không
/// mượn trạng thái kết nối của máy trùng mã ở phòng đang phục vụ.
fn session_stations_info(server: &TeacherServerHandle) -> Vec<crate::exam::StationInfo> {
    let manager = server.exam_manager();
    if manager.session_room_name().is_some() && !manager.session_matches_room(&server.room_name()) {
        return Vec::new();
    }
    stations_info(server)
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
            exam_v4_cap: st.exam_v4_supported,
            machine_number: st.machine_number.clone(),
            checkin_name: if st.student_name.contains('(') {
                st.student_name.clone()
            } else {
                String::new()
            },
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
    roster_with_attendance_from_json(v)
        .into_iter()
        .filter(|r| r.3 == "present")
        .map(|r| (r.0, r.1, r.2))
        .collect()
}
fn roster_with_attendance_from_json(v: &Json) -> Vec<(String, String, String, String)> {
    let mut roster = Vec::new();
    if let Some(Json::Arr(items)) = v.get("roster") {
        for item in items {
            let attendance = item.s("attendance_status");
            roster.push((
                item.s("student_id"),
                item.s("name"),
                item.s("machine_id"),
                if attendance.is_empty() {
                    "present".into()
                } else {
                    attendance
                },
            ));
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
    // Chỉ phát đề khi ca thuộc đúng phòng đang phục vụ: máy phòng
    // khác trùng mã không nhận đề của ca này.
    let room = server.room_name();
    for (machine_id, session_id, student_name, class_name, remaining, show_score, payload) in
        manager.start_payloads_for_room(Some(&room))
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
    for (machine_id, session_id, remaining) in
        manager.control_targets_for_room(Some(&server.room_name()))
    {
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
    // Ca chưa kết thúc ở phòng khác: không dò máy trùng mã ở phòng
    // này thành máy của ca đó. Trước khi phát ca mới (chưa có ca/ca
    // cũ đã kết thúc) vẫn dò bình thường cho ca sắp phát ở phòng này.
    if manager.has_unfinished_session() && !manager.session_matches_room(&server.room_name()) {
        return 0;
    }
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

/// Số nguyên bắt buộc trong cấu hình thực hành gửi từ giao diện/API.
/// Trước đây giá trị thiếu/không phải số (kể cả NaN phía giao diện bị
/// JSON hóa thành null) lặng lẽ thành 0 rồi phát đề với điểm/cấu hình
/// sai; nay chặn ngay lúc phát đề với thông báo rõ trường nào sai.
fn practical_json_i64(v: &Json, key: &str, label: &str) -> Result<i64, String> {
    match v.get(key) {
        Some(Json::Num(n)) if n.is_finite() && n.fract() == 0.0 && n.abs() <= 1.0e12 => {
            Ok(*n as i64)
        }
        Some(Json::Str(text)) => text
            .trim()
            .parse::<i64>()
            .map_err(|_| format!("{label} phải là số nguyên, hiện là '{}'.", text.trim())),
        _ => Err(format!("{label} chưa nhập hoặc không phải số nguyên.")),
    }
}

fn practical_json_u64(v: &Json, key: &str, label: &str) -> Result<u64, String> {
    let value = practical_json_i64(v, key, label)?;
    if value < 0 {
        return Err(format!("{label} không được âm, hiện là {value}."));
    }
    Ok(value as u64)
}

fn practical_json_bool(v: &Json, key: &str, default: bool, label: &str) -> Result<bool, String> {
    match v.get(key) {
        None => Ok(default),
        Some(Json::Bool(value)) => Ok(*value),
        _ => Err(format!("{label} phải là true hoặc false.")),
    }
}

fn practical_json_array(v: &Json, key: &str, label: &str) -> Result<Vec<Json>, String> {
    match v.get(key) {
        None => Ok(Vec::new()),
        Some(Json::Arr(items)) => Ok(items.clone()),
        _ => Err(format!("{label} phải là một danh sách.")),
    }
}

/// Chuỗi trong cấu hình thực hành: thiếu thì để trống cho validate báo
/// đúng chỗ; sai kiểu (số/bool/danh sách) thì chặn ngay thay vì lặng
/// lẽ thành chuỗi rỗng. Riêng nội dung kỳ vọng chấp nhận số (ví dụ 30).
fn practical_json_string(
    v: &Json,
    key: &str,
    label: &str,
    allow_number: bool,
) -> Result<String, String> {
    match v.get(key) {
        None => Ok(String::new()),
        Some(Json::Str(text)) => Ok(text.clone()),
        Some(Json::Num(n)) if allow_number && n.is_finite() => {
            if n.fract() == 0.0 && n.abs() <= 1.0e15 {
                Ok(format!("{}", *n as i64))
            } else {
                Ok(format!("{n}"))
            }
        }
        _ => Err(format!("{label} phải là văn bản.")),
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
    if matches!(p, Json::Null) {
        return Ok((PracticalConfig::default(), Vec::new()));
    }
    if !matches!(p, Json::Obj(_)) {
        return Err("Cấu hình thực hành không hợp lệ.".into());
    }
    // enabled sai kiểu không được lặng lẽ tắt phần thực hành.
    if !practical_json_bool(p, "enabled", false, "Bật phần thực hành")? {
        return Ok((PracticalConfig::default(), Vec::new()));
    }
    let mut allowed_apps = Vec::new();
    for item in practical_json_array(p, "allowed_apps", "Danh sách ứng dụng được phép")? {
        match item {
            Json::Str(app) => allowed_apps.push(app),
            _ => return Err("Danh sách ứng dụng được phép chứa mục không phải văn bản.".into()),
        }
    }
    let mut criteria = Vec::new();
    for item in practical_json_array(p, "criteria", "Danh sách tiêu chí chấm")? {
        if !matches!(item, Json::Obj(_)) {
            return Err("Danh sách tiêu chí chấm chứa mục không hợp lệ.".into());
        }
        criteria.push(PracticalCriterion {
            id: practical_json_string(&item, "id", "Mã tiêu chí", false)?,
            label: practical_json_string(&item, "label", "Tên tiêu chí", false)?,
            max_milli: practical_json_i64(&item, "max_milli", "Điểm tối đa của tiêu chí")?,
            ..Default::default()
        });
    }
    let mut checks = Vec::new();
    for item in practical_json_array(p, "checks", "Danh sách kiểm tra tự động")? {
        if !matches!(item, Json::Obj(_)) {
            return Err("Danh sách kiểm tra tự động chứa mục không hợp lệ.".into());
        }
        checks.push(PracticalCheck {
            id: practical_json_string(&item, "id", "Mã kiểm tra tự động", false)?,
            criterion_id: practical_json_string(
                &item,
                "criterion_id",
                "Tiêu chí của kiểm tra tự động",
                false,
            )?,
            kind: practical_json_string(&item, "kind", "Loại kiểm tra tự động", false)?,
            relative_path: practical_json_string(
                &item,
                "relative_path",
                "File của kiểm tra tự động",
                false,
            )?,
            sheet: practical_json_string(&item, "sheet", "Trang tính của kiểm tra tự động", false)?,
            cell: practical_json_string(&item, "cell", "Ô của kiểm tra tự động", false)?,
            expected: practical_json_string(
                &item,
                "expected",
                "Nội dung kỳ vọng của kiểm tra tự động",
                true,
            )?,
            points_milli: practical_json_i64(&item, "points_milli", "Điểm của kiểm tra tự động")?,
            label: practical_json_string(&item, "label", "Tên kiểm tra tự động", false)?,
            ..Default::default()
        });
    }
    let mut required_files = Vec::new();
    for item in practical_json_array(p, "required_files", "Danh sách file bắt buộc")? {
        match &item {
            Json::Str(path) => required_files.push(RequiredFile {
                relative_path: path.clone(),
                min_bytes: 1,
                ..Default::default()
            }),
            Json::Obj(_) => required_files.push(RequiredFile {
                relative_path: practical_json_string(
                    &item,
                    "relative_path",
                    "Tên file bắt buộc",
                    false,
                )?,
                min_bytes: match item.get("min_bytes") {
                    None => 1,
                    _ => practical_json_u64(
                        &item,
                        "min_bytes",
                        "Dung lượng tối thiểu của file bắt buộc",
                    )?,
                },
                ..Default::default()
            }),
            _ => return Err("Danh sách file bắt buộc chứa mục không hợp lệ.".into()),
        }
    }
    let mut starter_data = Vec::new();
    for item in practical_json_array(p, "starter_files", "Danh sách file dữ liệu ban đầu")?
    {
        if !matches!(item, Json::Obj(_)) {
            return Err("Danh sách file dữ liệu ban đầu chứa mục không hợp lệ.".into());
        }
        let relative_path =
            practical_json_string(&item, "relative_path", "Tên file dữ liệu ban đầu", false)?;
        let data_b64 =
            practical_json_string(&item, "data_b64", "Nội dung file dữ liệu ban đầu", false)?;
        let data = qlpm_common::exam::base64_decode(&data_b64)
            .filter(|data| !data.is_empty())
            .ok_or_else(|| {
                format!("File dữ liệu '{relative_path}' không đọc được hoặc đang trống.")
            })?;
        starter_data.push(PracticalFileData {
            relative_path,
            data,
        });
    }
    let autosave_secs = practical_json_u64(p, "autosave_secs", "Chu kỳ tự sao lưu")?;
    let config = PracticalConfig {
        enabled: true,
        instructions: practical_json_string(p, "instructions", "Hướng dẫn thực hành", false)?,
        theory_points_milli: practical_json_i64(
            p,
            "theory_points_milli",
            "Điểm phần lý thuyết quy đổi",
        )?,
        practical_points_milli: practical_json_i64(
            p,
            "practical_points_milli",
            "Điểm phần thực hành",
        )?,
        allowed_apps,
        lock_internet: practical_json_bool(p, "lock_internet", true, "Khóa Internet")?,
        lock_usb: practical_json_bool(p, "lock_usb", true, "Khóa USB")?,
        block_other_apps: practical_json_bool(
            p,
            "block_other_apps",
            true,
            "Chặn ứng dụng ngoài danh sách",
        )?,
        autosave_secs: u32::try_from(autosave_secs)
            .map_err(|_| "Chu kỳ tự sao lưu quá lớn.".to_string())?,
        required_files,
        starter_files: Vec::new(),
        criteria,
        checks,
        ..Default::default()
    };
    // Chặn cấu hình sai ngay lúc phát đề/kiểm tra sẵn sàng: nội dung
    // kỳ vọng rỗng, số lượng không phải số nguyên dương, ô/sheet sai
    // định dạng, tên file bắt buộc rỗng/trùng/file khóa, điểm âm/tổng
    // lệch đều không được gửi xuống máy học sinh.
    let starter_paths: Vec<String> = starter_data
        .iter()
        .map(|file| file.relative_path.clone())
        .collect();
    let errors = qlpm_common::exam::validate_practical_config_strict(&config, &starter_paths);
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }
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
        manager.practical_start_payloads_for_room(Some(&server.room_name()), only_machine)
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
    for (machine_id, session_id, remaining) in
        manager.control_targets_for_room(Some(&server.room_name()))
    {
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

/// Phần khóa ca thi áp dụng `(Internet, USB, ứng dụng)` theo cấu hình
/// ca đang chạy. Ca lý thuyết không thực hành vẫn khóa Internet (nếu
/// giáo viên chọn) + khóa ứng dụng; ca thực hành theo đúng cấu hình
/// thực hành, không khóa thừa phần giáo viên đã tắt.
fn exam_applied_locks(
    server: &TeacherServerHandle,
    theory_lock_internet: Option<bool>,
) -> (bool, bool, bool) {
    let manager = server.exam_manager();
    let practical = manager.practical_config();
    let practical_enabled = practical.as_ref().map(|c| c.enabled).unwrap_or(false);
    let internet = theory_lock_internet.unwrap_or_else(|| manager.active_lock_internet())
        || practical
            .as_ref()
            .map(|c| c.enabled && c.lock_internet)
            .unwrap_or(false);
    let usb = practical
        .as_ref()
        .map(|c| c.enabled && c.lock_usb)
        .unwrap_or(false);
    let app = if practical_enabled {
        practical.map(|c| c.block_other_apps).unwrap_or(false)
    } else {
        true
    };
    (internet, usb, app)
}

/// Chụp lease trạng thái khóa trước ca rồi mới gửi lệnh khóa ca thi
/// xuống các máy. Thứ tự này là bắt buộc: chụp sau khi khóa sẽ ghi
/// trạng thái đang khóa thành "trước ca" và kết thúc ca không mở được,
/// hoặc ngược lại mở khóa giáo viên đã khóa tay từ trước.
/// Phòng của ca hiện tại (ca cũ rỗng phòng = phòng đang phục vụ).
fn exam_session_room(server: &TeacherServerHandle) -> String {
    server
        .exam_manager()
        .session_room_name()
        .filter(|room| !room.is_empty())
        .unwrap_or_else(|| server.room_name())
}

fn capture_and_apply_exam_locks(
    server: &TeacherServerHandle,
    next_req_id: &AtomicU64,
    targets: &[String],
    session_id: &str,
    applied: (bool, bool, bool),
) {
    // Chụp/áp khóa theo đúng phòng của ca; đang phục vụ phòng khác
    // thì không chạm máy trùng mã ở phòng đó (lease cũng không chụp
    // từ trạng thái của máy phòng khác).
    let room = exam_session_room(server);
    if room != server.room_name() {
        return;
    }
    server.capture_exam_lock_leases_in_room(&room, targets, session_id, applied);
    server.apply_exam_locks_in_room(&room, targets, applied, next_req_id);
}

/// Hoàn nguyên lease khóa cho các máy khi ca kết thúc/chuyển máy:
/// giáo viên gửi lệnh, chỉ phần ca thi đã áp dụng mới về trạng thái
/// trước ca; máy ngoại tuyến giữ lease tới khi kết nối lại.
fn restore_exam_locks(server: &TeacherServerHandle, next_req_id: &AtomicU64, targets: &[String]) {
    // Hoàn nguyên lease của đúng phòng của ca; đang phục vụ phòng
    // khác thì lease giữ nguyên, không hoàn nguyên lên máy trùng mã.
    let room = exam_session_room(server);
    server.restore_exam_lock_leases_in_room(&room, targets, next_req_id);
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
                let save_result = if v.s("id").trim().is_empty() {
                    manager.save_exam_with_meta(
                        &v.s("title"),
                        &v.s("subject"),
                        &v.s("grade"),
                        &v.s("level"),
                        &v.arr_str("tags"),
                        &v.s("text"),
                        images_from_json(&v),
                    )
                } else {
                    manager.update_exam_with_meta(
                        &v.s("id"),
                        &v.s("title"),
                        &v.s("subject"),
                        &v.s("grade"),
                        &v.s("level"),
                        &v.arr_str("tags"),
                        &v.s("text"),
                        images_from_json(&v),
                    )
                };
                match save_result {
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
        ("GET", "/api/exam/sessions") => {
            respond_json(stream, "200 OK", &manager.sessions_json());
        }
        ("POST", "/api/exam/session-select") => {
            if let Some(v) = json_body(stream) {
                let start_waiting = v.b("start_waiting", false);
                let created = {
                    let _room_change = server.lock_room_change();
                    manager.select_session(&v.s("session_id"), start_waiting, &server.room_name())
                };
                match created {
                    Ok(started) => {
                        let mut sent = 0;
                        let mut not_ready: Vec<String> = Vec::new();
                        if started {
                            let ids = manager.selected_present_machines();
                            let applied = exam_applied_locks(server, None);
                            // session id for lease
                            capture_and_apply_exam_locks(
                                server,
                                next_req_id,
                                &ids,
                                &v.s("session_id"),
                                applied,
                            );
                            let result = send_start_payloads(server, next_req_id);
                            sent = result.0;
                            not_ready = result.1;
                            send_practical_start(server, next_req_id, None);
                        }
                        let not_ready_json = not_ready
                            .iter()
                            .map(|m| format!("\"{}\"", json_escape(m)))
                            .collect::<Vec<_>>()
                            .join(",");
                        respond_json(
                            stream,
                            "200 OK",
                            &format!(
                                r#"{{"ok":true,"started":{started},"sent":{sent},"not_ready":[{not_ready_json}]}}"#
                            ),
                        );
                    }
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/session-delete") => {
            if let Some(v) = json_body(stream) {
                match manager.delete_session(&v.s("session_id")) {
                    Ok(()) => respond_ok(stream),
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("GET", "/api/exam/template.docx") => {
            let _ = write_http_response(
                stream,
                "200 OK",
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                &crate::exam::exam_template_docx(),
            );
        }
        ("GET", "/api/exam/status") => {
            // Lệnh thu bài hết giờ do luồng nền phía máy giáo viên
            // phát theo cờ chờ phát, độc lập panel này: đóng panel
            // (tắt poll) vẫn thu đúng giờ, và poll ở đây không phát
            // trùng với luồng nền. `session_json` tự chuyển hết giờ
            // và đặt cờ chờ phát nếu đây là nơi đầu tiên chạm mốc.
            respond_json(
                stream,
                "200 OK",
                &manager.session_json(&session_stations_info(server)),
            );
        }
        ("POST", "/api/exam/start") => {
            if let Some(v) = json_body(stream) {
                let roster = roster_with_attendance_from_json(&v);
                let waiting = v.b("waiting", false);
                let lock_internet = v.b("lock_internet", true);
                let practical = match practical_from_json(&v) {
                    Ok(value) => value,
                    Err(e) => {
                        respond_err(stream, &e);
                        return true;
                    }
                };
                // Tạo ca gắn phòng đang phục vụ, tuần tự hóa với
                // chuyển phòng để ca không gắn phòng cũ trong lúc máy
                // chủ đang chuyển phòng. Thả khóa ngay sau khi tạo:
                // từ đó ca chưa kết thúc tự chặn chuyển phòng.
                let created = {
                    let _room_change = server.lock_room_change();
                    manager.create_session_with_attendance_in_room(
                        &server.room_name(),
                        &v.s("exam_id"),
                        &v.s("class_name"),
                        v.n("duration_mins") as u32,
                        v.b("show_score", false),
                        lock_internet || (practical.0.enabled && practical.0.lock_internet),
                        roster.clone(),
                        practical.0,
                        practical.1,
                        waiting,
                    )
                };
                match created {
                    Ok(session_id) if waiting => {
                        respond_json(
                            stream,
                            "200 OK",
                            &format!(
                                r#"{{"ok":true,"session_id":"{}","waiting":true,"sent":0,"not_ready":[]}}"#,
                                json_escape(&session_id)
                            ),
                        );
                    }
                    Ok(session_id) => {
                        // Chụp lease khóa trước ca TRƯỚC mọi lệnh khóa,
                        // rồi khóa đúng phần ca áp dụng (kể cả ca lý
                        // thuyết không thực hành).
                        let ids: Vec<String> = roster
                            .iter()
                            .filter(|r| r.3 == "present")
                            .map(|r| r.2.clone())
                            .collect();
                        let applied = exam_applied_locks(server, Some(lock_internet));
                        capture_and_apply_exam_locks(
                            server,
                            next_req_id,
                            &ids,
                            &session_id,
                            applied,
                        );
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
        ("POST", "/api/exam/lobby-open") => {
            // Phòng chờ kiểu B: mở màn chọn tên trên mọi máy V4 đang
            // kết nối của phòng; máy bản cũ được báo riêng để thầy
            // cập nhật hoặc gán + xác nhận thay.
            match manager.open_lobby(&server.room_name()) {
                Ok(session_id) => {
                    let (sent, unsupported) =
                        server.broadcast_exam_lobby(qlpm_common::wire::EXAM_LOBBY_OPEN, "");
                    let unsupported_json = unsupported
                        .iter()
                        .map(|m| format!("\"{}\"", json_escape(m)))
                        .collect::<Vec<_>>()
                        .join(",");
                    respond_json(
                        stream,
                        "200 OK",
                        &format!(
                            r#"{{"ok":true,"session_id":"{}","sent":{sent},"unsupported":[{unsupported_json}]}}"#,
                            json_escape(&session_id)
                        ),
                    );
                }
                Err(e) => respond_err(stream, &e),
            }
        }
        ("POST", "/api/exam/lobby-close") => match manager.close_lobby() {
            Ok(session_id) => {
                let sent = server.close_exam_lobby_screens(&session_id);
                respond_json(stream, "200 OK", &format!(r#"{{"ok":true,"sent":{sent}}}"#));
            }
            Err(e) => respond_err(stream, &e),
        },
        ("POST", "/api/exam/lobby-assign") => {
            if let Some(v) = json_body(stream) {
                match manager.teacher_assign_identity(
                    &v.s("student_id"),
                    &v.s("machine_id"),
                    v.b("confirm", false),
                ) {
                    Ok(_) => {
                        let (sent, _) =
                            server.broadcast_exam_lobby(qlpm_common::wire::EXAM_LOBBY_OPEN, "");
                        respond_json(stream, "200 OK", &format!(r#"{{"ok":true,"sent":{sent}}}"#));
                    }
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/lobby-unlock") => {
            if let Some(v) = json_body(stream) {
                match manager.unlock_identity(&v.s("student_id")) {
                    Ok(old_machine) => {
                        // Máy vừa gỡ nhận thông báo chọn lại; mọi máy
                        // khác chỉ cập nhật danh sách (tên vừa mở khóa
                        // chọn được trở lại).
                        if let Some(old_machine) = &old_machine {
                            if let Some((session_id, true)) = manager.lobby_state() {
                                if let Some(payload) = manager.lobby_payload_for(
                                    &server.room_name(),
                                    old_machine,
                                    &stations_info(server),
                                ) {
                                    let packet = TeacherPacket::ExamLobby {
                                        request_id: next_req_id
                                            .fetch_add(1, Ordering::SeqCst),
                                        session_id,
                                        action: qlpm_common::wire::EXAM_LOBBY_REJECTED,
                                        payload,
                                        message: "Giáo viên đã mở khóa chọn nhầm. Em chọn lại đúng tên của mình nhé.".to_string(),
                                    };
                                    let _ = server.send_to_station(old_machine, &packet);
                                }
                            }
                        }
                        let (sent, _) = server.broadcast_exam_lobby_except(
                            qlpm_common::wire::EXAM_LOBBY_OPEN,
                            "",
                            old_machine.as_deref(),
                        );
                        respond_json(stream, "200 OK", &format!(r#"{{"ok":true,"sent":{sent}}}"#));
                    }
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/lobby-attendance") => {
            if let Some(v) = json_body(stream) {
                match manager.set_lobby_attendance(&v.s("student_id"), &v.s("attendance_status")) {
                    Ok(_) => {
                        let (sent, _) =
                            server.broadcast_exam_lobby(qlpm_common::wire::EXAM_LOBBY_OPEN, "");
                        respond_json(stream, "200 OK", &format!(r#"{{"ok":true,"sent":{sent}}}"#));
                    }
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/lobby-start") => {
            // Bắt đầu đồng loạt: mọi máy đã xác nhận phải đang trực
            // tuyến và đủ khả năng nhận đề; máy hỏng/ngoại tuyến thì
            // chặn và nêu rõ để thầy chuyển máy/mở khóa/đánh dấu vắng
            // trước, không bắt đầu thiếu máy lặng lẽ.
            let confirmed = manager.lobby_confirmed_machines();
            let stations = server.connected_stations();
            let needs_v2 = manager.session_needs_v2();
            let needs_v3 = manager.session_needs_v3();
            let blockers: Vec<String> = confirmed
                .iter()
                .filter(|machine_id| {
                    !stations.iter().any(|st| {
                        &st.machine_id == *machine_id
                            && st.exam_supported
                            && (!needs_v2 || st.exam_v2_supported)
                            && (!needs_v3 || st.exam_v3_supported)
                    })
                })
                .cloned()
                .collect();
            if !blockers.is_empty() {
                respond_err(
                    stream,
                    &format!(
                        "Chưa bắt đầu ca được: máy {} đã xác nhận danh tính nhưng đang ngoại tuyến hoặc bản cũ chưa đủ khả năng nhận đề. Thầy chờ máy kết nối lại, chuyển học sinh sang máy tốt khác, hoặc mở khóa/đánh dấu Vắng rồi bắt đầu lại.",
                        blockers.join(", ")
                    ),
                );
            } else {
                match manager.start_lobby(&server.room_name()) {
                    Ok((session_id, ids)) => {
                        let applied = exam_applied_locks(server, None);
                        capture_and_apply_exam_locks(
                            server,
                            next_req_id,
                            &ids,
                            &session_id,
                            applied,
                        );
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
                                r#"{{"ok":true,"session_id":"{}","sent":{sent},"not_ready":[{not_ready_json}]}}"#,
                                json_escape(&session_id)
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
                            "Giáo viên thu cả phần thực hành. Em lưu file và đóng Word/Excel/PowerPoint/LibreOffice ngay nhé; file chính chỉ bị xóa sau khi ứng dụng đã đóng và máy giáo viên kiểm chứng đủ.",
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
                            // Giáo viên gửi lệnh hoàn nguyên lease khóa
                            // (Internet/USB/ứng dụng) về trạng thái
                            // trước ca, kể cả ca lý thuyết không thực
                            // hành; khóa có từ trước ca được giữ nguyên.
                            let ids: Vec<String> = manager
                                .control_targets_for_room(Some(&exam_session_room(server)))
                                .into_iter()
                                .map(|target| target.0)
                                .collect();
                            restore_exam_locks(server, next_req_id, &ids);
                            // Đợt cập nhật máy học sinh bị dừng vì ca
                            // tự chạy lại ngay khi ca kết thúc, thầy
                            // không phải bấm tiếp tục.
                            server.resume_update_after_exam();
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
                                "Kết thúc ca, thu và kiểm chứng phần thực hành. Em lưu file và đóng Word/Excel/PowerPoint/LibreOffice ngay nhé.",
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
                        // Mở lại bài (kể cả sau khi ca đã kết thúc và
                        // lease đã hoàn nguyên): chụp lease nếu chưa có
                        // rồi khóa lại đúng phần ca áp dụng, trước khi
                        // phát lại đề.
                        if let Some((_, session_id, _)) = manager
                            .control_targets_for_room(Some(&server.room_name()))
                            .into_iter()
                            .find(|target| target.0 == machine)
                        {
                            let applied = exam_applied_locks(server, None);
                            capture_and_apply_exam_locks(
                                server,
                                next_req_id,
                                std::slice::from_ref(&machine),
                                &session_id,
                                applied,
                            );
                        }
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
                            // Mở lại trong lúc tạm dừng: thực hành vẫn
                            // đóng băng, không chỉ khóa nhập liệu lý thuyết.
                            send_practical_control(
                                server,
                                next_req_id,
                                3,
                                Some(&machine),
                                "Ca kiểm tra đang tạm dừng.",
                            );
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
                                "Thu phần thực hành mới nhất để chuyển máy. Em lưu file và đóng Word/Excel/PowerPoint/LibreOffice ngay nhé để không mất phần chưa lưu.",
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
                                if manager.paused_remaining().is_some() {
                                    send_practical_control(
                                        server,
                                        next_req_id,
                                        3,
                                        Some(&from),
                                        "Ca kiểm tra đang tạm dừng.",
                                    );
                                    send_control(
                                        server,
                                        next_req_id,
                                        4,
                                        Some(&from),
                                        "Ca kiểm tra đang tạm dừng. Em chờ thầy cô tiếp tục nhé.",
                                    );
                                }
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
                                        // Máy đích: chụp lease trước ca của
                                        // chính máy đích rồi mới khóa.
                                        if let Some((_, session_id, _)) = manager
                                            .control_targets_for_room(Some(&server.room_name()))
                                            .into_iter()
                                            .find(|target| target.0 == to)
                                        {
                                            let applied = exam_applied_locks(server, None);
                                            capture_and_apply_exam_locks(
                                                server,
                                                next_req_id,
                                                std::slice::from_ref(&to),
                                                &session_id,
                                                applied,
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
                                            .control_targets_for_room(Some(&server.room_name()))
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
                                        // Máy cũ hoàn nguyên lease khóa về
                                        // trạng thái trước ca của máy cũ.
                                        restore_exam_locks(
                                            server,
                                            next_req_id,
                                            std::slice::from_ref(&from),
                                        );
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
                &manager.session_json(&session_stations_info(server)),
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
        // ---------- Ngân hàng đề đợt 4 ----------
        ("POST", "/api/exam/bank-meta") => {
            if let Some(v) = json_body(stream) {
                match manager.set_exam_meta(&v.s("id"), &v.s("level"), &v.arr_str("tags")) {
                    Ok(()) => respond_ok(stream),
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/bank-clone") => {
            if let Some(v) = json_body(stream) {
                match manager.clone_exam(
                    &v.s("id"),
                    &v.s("title"),
                    &v.s("subject"),
                    &v.s("grade"),
                    &v.s("level"),
                    &v.arr_str("tags"),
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
        ("POST", "/api/exam/bank-search") => {
            if let Some(v) = json_body(stream) {
                respond_json(
                    stream,
                    "200 OK",
                    &manager.bank_search_json(
                        &v.s("query"),
                        &v.s("subject"),
                        &v.s("grade"),
                        &v.s("level"),
                        &v.s("tag"),
                        &v.s("kind"),
                    ),
                );
            }
        }
        ("POST", "/api/exam/bank-history") => {
            if let Some(v) = json_body(stream) {
                respond_json(
                    stream,
                    "200 OK",
                    &manager.bank_history_json(&v.s("exam_id")),
                );
            }
        }
        ("POST", "/api/exam/bank-exam-text") => {
            if let Some(v) = json_body(stream) {
                match manager.bank_exam_text_json(&v.s("id"), v.b("include_answers", false)) {
                    Ok(out) => respond_json(stream, "200 OK", &out),
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/bank-export") => {
            if let Some(v) = json_body(stream) {
                match manager.export_share_package(
                    &v.arr_str("ids"),
                    v.b("include_answers", true),
                    &v.s("password"),
                ) {
                    Ok(bytes) => {
                        let _ = write_http_response(
                            stream,
                            "200 OK",
                            "application/octet-stream",
                            &bytes,
                        );
                    }
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/bank-backup") => {
            if let Some(v) = json_body(stream) {
                match manager.export_backup_package(&v.s("password")) {
                    Ok(bytes) => {
                        let _ = write_http_response(
                            stream,
                            "200 OK",
                            "application/octet-stream",
                            &bytes,
                        );
                    }
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/bank-import-preview") => {
            if let Some(v) = json_body(stream) {
                match qlpm_common::exam::base64_decode(&v.s("package_b64")) {
                    Some(bytes) => {
                        match manager.import_package_preview_json(
                            &bytes,
                            &v.s("password"),
                            &server.room_name(),
                        ) {
                            Ok(out) => respond_json(stream, "200 OK", &out),
                            Err(e) => respond_err(stream, &e),
                        }
                    }
                    None => respond_err(stream, "File gói không đọc được (dữ liệu hỏng)."),
                }
            }
        }
        ("POST", "/api/exam/bank-import") => {
            if let Some(v) = json_body(stream) {
                match qlpm_common::exam::base64_decode(&v.s("package_b64")) {
                    Some(bytes) => match manager.import_package(
                        &bytes,
                        &v.s("password"),
                        &v.s("mode"),
                        v.b("import_duplicates", false),
                        &server.room_name(),
                        // "current" | "keep" | "" (chưa chọn): ca phòng
                        // lạ chưa chọn sẽ bị từ chối, không tự đổi phòng.
                        &v.s("session_room_choice"),
                    ) {
                        Ok(message) => respond_json(
                            stream,
                            "200 OK",
                            &format!(r#"{{"ok":true,"message":"{}"}}"#, json_escape(&message)),
                        ),
                        Err(e) => respond_err(stream, &e),
                    },
                    None => respond_err(stream, "File gói không đọc được (dữ liệu hỏng)."),
                }
            }
        }
        ("GET", "/api/exam/grading-sheet.xlsx") => match manager.grading_sheet_xlsx() {
            Ok(bytes) => {
                let _ = write_http_response(
                    stream,
                    "200 OK",
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                    &bytes,
                );
            }
            Err(e) => respond_err(stream, &e),
        },
        ("GET", "/api/exam/appeal-all.zip") => match manager.appeal_all_zip() {
            Ok(bytes) => {
                let _ = write_http_response(stream, "200 OK", "application/zip", &bytes);
            }
            Err(e) => respond_err(stream, &e),
        },
        ("GET", "/api/exam/submissions.zip") => match manager.submissions_zip() {
            Ok(bytes) => {
                let _ = write_http_response(stream, "200 OK", "application/zip", &bytes);
            }
            Err(e) => respond_err(stream, &e),
        },
        ("POST", "/api/exam/grading-import-preview") => {
            if let Some(v) = json_body(stream) {
                match qlpm_common::exam::base64_decode(&v.s("file_b64")) {
                    Some(bytes) => match manager.preview_grading_import_json(&bytes) {
                        Ok(out) => respond_json(stream, "200 OK", &out),
                        Err(e) => respond_err(stream, &e),
                    },
                    None => respond_err(stream, "File phiếu chấm không đọc được (dữ liệu hỏng)."),
                }
            }
        }
        ("POST", "/api/exam/grading-import") => {
            if let Some(v) = json_body(stream) {
                match qlpm_common::exam::base64_decode(&v.s("file_b64")) {
                    Some(bytes) => match manager
                        .apply_grading_import_json(&bytes, v.b("confirm_clear", false))
                    {
                        Ok(out) => respond_json(stream, "200 OK", &out),
                        Err(e) => respond_err(stream, &e),
                    },
                    None => respond_err(stream, "File phiếu chấm không đọc được (dữ liệu hỏng)."),
                }
            }
        }
        ("POST", "/api/exam/practical-file-download") => {
            if let Some(v) = json_body(stream) {
                match manager.practical_file_download(&v.s("machine_id"), &v.s("relative_path")) {
                    Ok((filename, bytes)) => {
                        let disposition =
                            format!("attachment; filename=\"{}\"", filename.replace('"', "_"));
                        let _ = write_http_response_with_headers(
                            stream,
                            "200 OK",
                            "application/octet-stream",
                            &bytes,
                            &[("Content-Disposition", &disposition)],
                        );
                    }
                    Err(e) => respond_err(stream, &e),
                }
            }
        }
        ("POST", "/api/exam/essay-scores-bulk") => {
            if let Some(v) = json_body(stream) {
                let items: Vec<(String, String, i64, String)> = match v.get("items") {
                    Some(Json::Arr(rows)) => rows
                        .iter()
                        .map(|row| {
                            (
                                row.s("machine_id"),
                                row.s("qid"),
                                row.n("points_milli") as i64,
                                row.s("comment"),
                            )
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                match manager.set_essay_scores_bulk(&items) {
                    Ok(count) => respond_json(
                        stream,
                        "200 OK",
                        &format!("{{\"ok\":true,\"count\":{count}}}"),
                    ),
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

#[cfg(test)]
mod practical_config_tests {
    use super::*;

    fn body(practical: &str) -> Json {
        parse_json(format!("{{\"practical\":{practical}}}").as_bytes()).unwrap()
    }

    fn valid_practical() -> String {
        r#"{
            "enabled": true,
            "instructions": "Làm BaiLam.docx và BangDiem.xlsx",
            "theory_points_milli": 5000,
            "practical_points_milli": 5000,
            "allowed_apps": ["word", "excel"],
            "lock_internet": true,
            "lock_usb": true,
            "block_other_apps": true,
            "autosave_secs": 60,
            "required_files": [
                {"relative_path": "BaiLam.docx", "min_bytes": 1},
                {"relative_path": "BangDiem.xlsx", "min_bytes": 1}
            ],
            "starter_files": [],
            "criteria": [
                {"id": "c1", "label": "Word", "max_milli": 2500},
                {"id": "c2", "label": "Excel", "max_milli": 2500}
            ],
            "checks": [
                {"id": "k1", "criterion_id": "c1", "kind": "doc_table_count",
                 "relative_path": "BaiLam.docx", "sheet": "", "cell": "",
                 "expected": "1", "points_milli": 500, "label": "Có bảng"},
                {"id": "k2", "criterion_id": "c2", "kind": "cell_value",
                 "relative_path": "BangDiem.xlsx", "sheet": "Diem", "cell": "D2",
                 "expected": "30", "points_milli": 1000, "label": "Ô D2 bằng 30"}
            ]
        }"#
        .to_string()
    }

    #[test]
    fn practical_from_json_accepts_valid_config() {
        let (config, starter) = practical_from_json(&body(&valid_practical())).unwrap();
        assert!(config.enabled);
        assert_eq!(config.required_files.len(), 2);
        assert!(starter.is_empty());
    }

    #[test]
    fn practical_from_json_blocks_invalid_config_at_start() {
        let cases: Vec<(String, &str)> = vec![
            // Nội dung kỳ vọng rỗng.
            (
                valid_practical().replace("\"expected\": \"30\"", "\"expected\": \"\""),
                "nội dung kỳ vọng",
            ),
            // Số lượng không phải số / âm.
            (
                valid_practical().replace("\"expected\": \"1\"", "\"expected\": \"abc\""),
                "số nguyên dương",
            ),
            (
                valid_practical().replace("\"expected\": \"1\"", "\"expected\": \"-2\""),
                "số nguyên dương",
            ),
            // Ô / sheet sai định dạng.
            (
                valid_practical().replace("\"cell\": \"D2\"", "\"cell\": \"$D$2\""),
                "địa chỉ ô",
            ),
            (
                valid_practical().replace("\"sheet\": \"Diem\"", "\"sheet\": \"\""),
                "trang tính",
            ),
            // Tên file bắt buộc rỗng / trùng / là file khóa.
            (
                valid_practical().replace(
                    "\"relative_path\": \"BaiLam.docx\", \"min_bytes\"",
                    "\"relative_path\": \"\", \"min_bytes\"",
                ),
                "chưa nhập tên file",
            ),
            (
                valid_practical().replace(
                    "\"relative_path\": \"BangDiem.xlsx\", \"min_bytes\"",
                    "\"relative_path\": \"bailam.DOCX\", \"min_bytes\"",
                ),
                "trùng",
            ),
            (
                valid_practical().replace(
                    "\"relative_path\": \"BaiLam.docx\", \"min_bytes\"",
                    "\"relative_path\": \"~$iLam.docx\", \"min_bytes\"",
                ),
                "file khóa",
            ),
            // Dung lượng tối thiểu âm / không phải số.
            (
                valid_practical().replace("\"min_bytes\": 1", "\"min_bytes\": -5"),
                "không được âm",
            ),
            (
                valid_practical().replace("\"min_bytes\": 1", "\"min_bytes\": \"abc\""),
                "số nguyên",
            ),
            // Điểm null (NaN từ giao diện), âm, tổng lệch.
            (
                valid_practical().replace(
                    "\"theory_points_milli\": 5000",
                    "\"theory_points_milli\": null",
                ),
                "số nguyên",
            ),
            (
                valid_practical().replace(
                    "\"practical_points_milli\": 5000",
                    "\"practical_points_milli\": -5000",
                ),
                "lớn hơn 0",
            ),
            (
                valid_practical().replace(
                    "\"practical_points_milli\": 5000",
                    "\"practical_points_milli\": 6000",
                ),
                "Tổng điểm tiêu chí",
            ),
            (
                valid_practical().replace("\"points_milli\": 500", "\"points_milli\": -500"),
                "lớn hơn 0",
            ),
            // enabled sai kiểu không được lặng lẽ tắt thực hành.
            (
                valid_practical().replace("\"enabled\": true", "\"enabled\": \"yes\""),
                "true hoặc false",
            ),
        ];
        for (json, needle) in cases {
            let err = practical_from_json(&body(&json)).unwrap_err();
            assert!(err.contains(needle), "thiếu '{needle}' trong lỗi: {err}");
        }
    }
}
