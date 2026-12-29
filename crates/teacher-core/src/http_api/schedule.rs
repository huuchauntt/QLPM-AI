use super::*;
use crate::room_schedule::{monday_of_week, ScheduleEntry, ScheduleOccurrence};

// --- Lịch phòng máy (Mốc 3) -------------------------------------------
// GET  /api/room-schedule?room_id=&room_name=&week_start=YYYY-MM-DD
// POST /api/room-schedule            JSON tạo chuỗi lặp học kỳ
// POST /api/room-schedule/<id>/delete-occurrence JSON {date, confirm:true}
// POST /api/room-schedule/<id>/delete            JSON {confirm:true}
// Sửa lịch là thao tác quản trị: chỉ máy giáo viên (desktop), điện
// thoại LAN chỉ xem được lịch (xem is_desktop_only_route).

fn entry_json(e: &ScheduleEntry) -> String {
    let exceptions: Vec<String> = e
        .exceptions
        .iter()
        .map(|d| format!("\"{}\"", json_escape(d)))
        .collect();
    format!(
        r#"{{"id":"{}","room_id":"{}","room_name":"{}","weekday":{},"session":"{}","period":{},"class_name":"{}","subject":"{}","teacher":"{}","note":"{}","semester_start":"{}","semester_end":"{}","exceptions":[{}]}}"#,
        json_escape(&e.id),
        json_escape(&e.room_id),
        json_escape(&e.room_name),
        e.weekday,
        json_escape(&e.session),
        e.period,
        json_escape(&e.class_name),
        json_escape(&e.subject),
        json_escape(&e.teacher),
        json_escape(&e.note),
        json_escape(&e.semester_start),
        json_escape(&e.semester_end),
        exceptions.join(",")
    )
}

fn occurrence_json(o: &ScheduleOccurrence) -> String {
    format!(
        r#"{{"entry_id":"{}","date":"{}","weekday":{},"session":"{}","period":{},"class_name":"{}","subject":"{}","teacher":"{}","note":"{}","room_id":"{}","room_name":"{}"}}"#,
        json_escape(&o.entry_id),
        json_escape(&o.date),
        o.weekday,
        json_escape(&o.session),
        o.period,
        json_escape(&o.class_name),
        json_escape(&o.subject),
        json_escape(&o.teacher),
        json_escape(&o.note),
        json_escape(&o.room_id),
        json_escape(&o.room_name)
    )
}

fn respond_schedule_error(stream: &mut TcpStream, status: &str, message: &str) {
    let body = format!(r#"{{"ok":false,"error":"{}"}}"#, json_escape(message));
    let _ = write_http_response(
        stream,
        status,
        "application/json; charset=utf-8",
        body.as_bytes(),
    );
}

fn respond_schedule_ok(stream: &mut TcpStream, extra_json: &str, message: &str) {
    let body = format!(
        r#"{{"ok":true,"message":"{}"{}}}"#,
        json_escape(message),
        extra_json
    );
    let _ = write_http_response(
        stream,
        "200 OK",
        "application/json; charset=utf-8",
        body.as_bytes(),
    );
}

/// Xác định phòng đích từ room_id/room_name gửi lên. Khi có hồ sơ
/// nhiều phòng, room_id phải khớp một hồ sơ thật và tên phòng lấy từ
/// hồ sơ (không tin tên client gửi). Không có hồ sơ (chế độ biến môi
/// trường) thì lịch gắn với phòng đang phục vụ.
fn resolve_schedule_room(
    server: &TeacherServerHandle,
    room_hooks: &Option<RoomHooks>,
    room_id: &str,
    room_name: &str,
) -> Result<(String, String), String> {
    if let Some(hooks) = room_hooks {
        let store = hooks.store.lock().unwrap_or_else(|e| e.into_inner());
        let summaries = store.summaries();
        if !room_id.trim().is_empty() {
            if let Some(found) = summaries.iter().find(|r| r.id == room_id.trim()) {
                return Ok((found.id.clone(), found.name.clone()));
            }
            return Err(
                "Phòng đã chọn không còn trong hồ sơ phòng. Thầy tải lại lịch giúp em."
                    .to_string(),
            );
        }
        if !room_name.trim().is_empty() {
            if let Some(found) = summaries
                .iter()
                .find(|r| r.name.eq_ignore_ascii_case(room_name.trim()))
            {
                return Ok((found.id.clone(), found.name.clone()));
            }
            return Err(format!(
                "Không tìm thấy phòng '{}' trong hồ sơ phòng.",
                room_name.trim()
            ));
        }
        if let Some(active) = summaries.iter().find(|r| r.active) {
            return Ok((active.id.clone(), active.name.clone()));
        }
        return Err("Chưa có hồ sơ phòng nào. Thầy tạo phòng ở nút Hồ sơ phòng trước giúp em.".to_string());
    }
    Ok((String::new(), server.room_name()))
}

pub(super) fn respond_schedule_list(
    stream: &mut TcpStream,
    server: &TeacherServerHandle,
    room_hooks: &Option<RoomHooks>,
    query: Option<&str>,
) {
    let room_id = query.and_then(|q| query_param(q, "room_id")).unwrap_or_default();
    let room_name = query
        .and_then(|q| query_param(q, "room_name"))
        .unwrap_or_default();
    let week_raw = query
        .and_then(|q| query_param(q, "week_start"))
        .unwrap_or_default();
    // Tuần xem lịch: mặc định tuần hiện tại; ngày bất kỳ trong tuần
    // được quy về thứ 2 của tuần đó.
    let week_start = if week_raw.trim().is_empty() {
        monday_of_week(&LocalDateTime::now_local().date).unwrap_or_default()
    } else {
        match monday_of_week(week_raw.trim()) {
            Some(monday) => monday,
            None => {
                respond_schedule_error(
                    stream,
                    "400 Bad Request",
                    "Ngày xem lịch không hợp lệ (cần YYYY-MM-DD).",
                );
                return;
            }
        }
    };
    // Lọc theo phòng: "all" xem mọi phòng; trống = phòng đang dùng.
    let (filter_id, filter_name, resolved_name) =
        if room_id.trim().eq_ignore_ascii_case("all") || room_name.trim().eq_ignore_ascii_case("all")
        {
            (None, None, "Tất cả các phòng".to_string())
        } else {
            match resolve_schedule_room(server, room_hooks, &room_id, &room_name) {
                Ok((id, name)) => {
                    let filter_id = if id.is_empty() { None } else { Some(id) };
                    let filter_name = if filter_id.is_none() {
                        Some(name.clone())
                    } else {
                        None
                    };
                    (filter_id, filter_name, name)
                }
                Err(err) => {
                    respond_schedule_error(stream, "400 Bad Request", &err);
                    return;
                }
            }
        };
    let entries = match server.room_schedule_list(filter_id.as_deref(), filter_name.as_deref()) {
        Ok(entries) => entries,
        Err(err) => {
            respond_schedule_error(stream, "400 Bad Request", &err);
            return;
        }
    };
    let occurrences = match server.room_schedule_week(
        filter_id.as_deref(),
        filter_name.as_deref(),
        &week_start,
    ) {
        Ok(occ) => occ,
        Err(err) => {
            respond_schedule_error(stream, "400 Bad Request", &err);
            return;
        }
    };
    // Danh sách phòng cho bộ lọc trên giao diện (id + tên, không mã).
    let rooms_json = match room_hooks {
        Some(hooks) => {
            let store = hooks.store.lock().unwrap_or_else(|e| e.into_inner());
            store
                .summaries()
                .iter()
                .map(|r| {
                    format!(
                        r#"{{"id":"{}","name":"{}","active":{}}}"#,
                        json_escape(&r.id),
                        json_escape(&r.name),
                        r.active
                    )
                })
                .collect::<Vec<_>>()
                .join(",")
        }
        None => format!(
            r#"{{"id":"","name":"{}","active":true}}"#,
            json_escape(&server.room_name())
        ),
    };
    let body = format!(
        r#"{{"ok":true,"week_start":"{}","room_id":"{}","room_name":"{}","rooms":[{}],"entries":[{}],"occurrences":[{}]}}"#,
        json_escape(&week_start),
        json_escape(filter_id.as_deref().unwrap_or("")),
        json_escape(&resolved_name),
        rooms_json,
        entries.iter().map(entry_json).collect::<Vec<_>>().join(","),
        occurrences
            .iter()
            .map(occurrence_json)
            .collect::<Vec<_>>()
            .join(",")
    );
    let _ = write_http_response(
        stream,
        "200 OK",
        "application/json; charset=utf-8",
        body.as_bytes(),
    );
}

pub(super) fn respond_schedule_create(
    stream: &mut TcpStream,
    server: &TeacherServerHandle,
    room_hooks: &Option<RoomHooks>,
    body: &[u8],
) {
    let fields = match parse_flat_json(body) {
        Ok(fields) => fields,
        Err(err) => {
            respond_schedule_error(stream, "400 Bad Request", &err);
            return;
        }
    };
    let get = |key: &str| fields.get(key).cloned().unwrap_or_default();
    let (room_id, room_name) =
        match resolve_schedule_room(server, room_hooks, &get("room_id"), &get("room_name")) {
            Ok(pair) => pair,
            Err(err) => {
                respond_schedule_error(stream, "400 Bad Request", &err);
                return;
            }
        };
    let weekday: u8 = get("weekday").trim().parse().unwrap_or(0);
    let period: u8 = get("period").trim().parse().unwrap_or(0);
    let entry = match ScheduleEntry::new(
        &room_id,
        &room_name,
        weekday,
        &get("session"),
        period,
        &get("class_name"),
        &get("subject"),
        &get("teacher"),
        &get("note"),
        &get("semester_start"),
        &get("semester_end"),
    ) {
        Ok(entry) => entry,
        Err(err) => {
            respond_schedule_error(stream, "400 Bad Request", &err);
            return;
        }
    };
    match server.room_schedule_create(entry) {
        Ok(created) => {
            let message = format!(
                "Đã xếp lịch {} cho lớp {} ở phòng '{}', lặp hằng tuần từ {} đến {}.",
                created.slot_label().to_lowercase(),
                created.class_name,
                created.room_name,
                created.semester_start,
                created.semester_end
            );
            respond_schedule_ok(
                stream,
                &format!(r#","entry":{}"#, entry_json(&created)),
                &message,
            );
        }
        Err(err) => {
            let status = if err.starts_with("Trùng lịch") {
                "409 Conflict"
            } else {
                "400 Bad Request"
            };
            respond_schedule_error(stream, status, &err);
        }
    }
}

pub(super) fn respond_schedule_delete_occurrence(
    stream: &mut TcpStream,
    server: &TeacherServerHandle,
    id: &str,
    body: &[u8],
) {
    let fields = match parse_flat_json(body) {
        Ok(fields) => fields,
        Err(err) => {
            respond_schedule_error(stream, "400 Bad Request", &err);
            return;
        }
    };
    if fields.get("confirm").map(|v| v.as_str()) != Some("true") {
        respond_schedule_error(stream, "400 Bad Request", "Chưa xác nhận xóa buổi học.");
        return;
    }
    let date = fields.get("date").cloned().unwrap_or_default();
    match server.room_schedule_delete_occurrence(id, date.trim()) {
        Ok(updated) => {
            let message = format!(
                "Đã xóa buổi ngày {} của lớp {} ({}); các tuần còn lại trong học kỳ giữ nguyên.",
                date.trim(),
                updated.class_name,
                updated.slot_label().to_lowercase()
            );
            respond_schedule_ok(
                stream,
                &format!(r#","entry":{}"#, entry_json(&updated)),
                &message,
            );
        }
        Err(err) => respond_schedule_error(stream, "400 Bad Request", &err),
    }
}

pub(super) fn respond_schedule_delete_series(
    stream: &mut TcpStream,
    server: &TeacherServerHandle,
    id: &str,
    body: &[u8],
) {
    let fields = match parse_flat_json(body) {
        Ok(fields) => fields,
        Err(err) => {
            respond_schedule_error(stream, "400 Bad Request", &err);
            return;
        }
    };
    if fields.get("confirm").map(|v| v.as_str()) != Some("true") {
        respond_schedule_error(stream, "400 Bad Request", "Chưa xác nhận xóa chuỗi lịch.");
        return;
    }
    match server.room_schedule_delete_series(id) {
        Ok(removed) => {
            let message = format!(
                "Đã xóa toàn bộ lịch {} của lớp {} ở phòng '{}' trong học kỳ.",
                removed.slot_label().to_lowercase(),
                removed.class_name,
                removed.room_name
            );
            respond_schedule_ok(stream, "", &message);
        }
        Err(err) => respond_schedule_error(stream, "400 Bad Request", &err),
    }
}
