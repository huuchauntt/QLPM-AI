use super::*;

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

pub(super) fn serialize_string_array(items: &[String]) -> String {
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
        if idx > 0 {
            out.push(',');
        }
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
pub(super) fn query_date(query: Option<&str>) -> String {
    query
        .and_then(|q| query_param(q, "date"))
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| LocalDateTime::now_local().date)
}

pub(super) fn serialize_attendance_entry_json(e: &AttendanceEntry) -> String {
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

pub fn serialize_attendance_json(
    date: &str,
    room_filter: Option<&str>,
    entries: &[AttendanceEntry],
) -> String {
    let rows: Vec<String> = entries
        .iter()
        .map(serialize_attendance_entry_json)
        .collect();
    format!(
        r#"{{"date":"{}","room_filter":"{}","entries":[{}]}}"#,
        json_escape(date),
        json_escape(room_filter.unwrap_or("all")),
        rows.join(",")
    )
}

pub fn serialize_activity_json(
    date: &str,
    room_filter: Option<&str>,
    entries: &[ActivityEntry],
) -> String {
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
        r#"{{"date":"{}","room_filter":"{}","entries":[{}]}}"#,
        json_escape(date),
        json_escape(room_filter.unwrap_or("all")),
        rows.join(",")
    )
}

pub fn serialize_station_json(st: &ConnectedStationSnapshot) -> String {
    let last_ack_json = match &st.last_ack {
        Some((req_id, ok, summary)) => format!(
            r#"{{"request_id":{req_id},"ok":{ok},"summary":"{}"}}"#,
            json_escape(summary)
        ),
        None => "null".to_string(),
    };
    format!(
        r#"{{"machine_id":"{}","hostname":"{}","student_name":"{}","user_name":"{}","mac_address":"{}","peer_addr":"{}","active_app":"{}","window_title":"{}","cpu_pct":{},"ram_pct":{},"locked":{},"running_apps":{},"has_thumb":{},"thumb_size":{},"thumb_format":"{}","thumb_seq":{},"violations_count":{},"collected_files":{},"last_ack":{},"hand":{},"help":{},"done":{},"student_message":"{}","student_event_at":"{}","checkin_pending":{},"collected_dir":"{}","last_collect_summary":"{}","machine_number":"{}","bubble_enabled":{},"bubble_locked":{},"chat_enabled":{},"internet_lock":{},"app_lock":{},"sensitive_keywords":{},"coccoc_lock":{},"usb_locked":{},"usb_lock_error":"{}","agent_version":"{}","update_supported":{},"exam_supported":{},"exam_v2_supported":{},"exam_v3_supported":{},"exam_v4_supported":{},"update_state":"{}","update_percent":{},"update_message":"{}"}}"#,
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
        json_escape(&st.agent_version),
        st.update_supported,
        st.exam_supported,
        st.exam_v2_supported,
        st.exam_v3_supported,
        st.exam_v4_supported,
        json_escape(&st.update_state),
        st.update_percent,
        json_escape(&st.update_message),
    )
}

pub fn serialize_stations_json(stations: &[ConnectedStationSnapshot]) -> String {
    let mut out = String::from("[");
    for (idx, st) in stations.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(&serialize_station_json(st));
    }
    out.push(']');
    out
}

/// Dữ liệu ca kiểm tra đang chặn lệnh/cập nhật cho giao diện: đủ để
/// hiện lớp/trạng thái/số chưa thu và nút mở đúng ca (`session_id` +
/// `open_action` + `room_name`), kể cả ca đã lưu riêng/phòng khác.
pub(super) fn serialize_exam_blocker_json(
    blocker: Option<&crate::lan_server::ExamBlockerInfo>,
) -> String {
    match blocker {
        Some(blocker) => format!(
            r#"{{"session_id":"{}","class_name":"{}","room_name":"{}","state":"{}","state_label":"{}","lobby_open":{},"active":{},"uncollected_count":{},"protected_machine_ids":{},"skipped_machine_ids":{},"current_room_name":"{}","open_action":"{}"}}"#,
            json_escape(&blocker.session_id),
            json_escape(&blocker.class_name),
            json_escape(&blocker.room_name),
            json_escape(&blocker.state),
            json_escape(&blocker.state_label),
            blocker.lobby_open,
            blocker.active,
            blocker.uncollected_count,
            serialize_string_array(&blocker.protected_machine_ids),
            serialize_string_array(&blocker.skipped_machine_ids),
            json_escape(&blocker.current_room_name),
            json_escape(&blocker.open_action),
        ),
        None => "null".to_string(),
    }
}

pub fn serialize_update_status_json(snap: &crate::lan_server::UpdateStatusSnapshot) -> String {
    let machines: Vec<String> = snap
        .machines
        .iter()
        .map(|(id, state, percent, message)| {
            format!(
                r#"{{"machine_id":"{}","state":"{}","percent":{},"message":"{}"}}"#,
                json_escape(id),
                json_escape(state),
                percent,
                json_escape(message)
            )
        })
        .collect();
    format!(
        r#"{{"active":{},"paused":{},"version":"{}","teacher_version":"{}","package_ready":{},"package_message":"{}","package_source":"{}","package_path":"{}","package_version":"{}","package_size":{},"package_sha256":"{}","data_dir":"{}","machines":[{}],"exam_blocked":{},"exam_blocker":{}}}"#,
        snap.active,
        snap.paused,
        json_escape(&snap.version),
        json_escape(&snap.teacher_version),
        snap.package_ready,
        json_escape(&snap.package_message),
        json_escape(&snap.package_source),
        json_escape(&snap.package_path),
        json_escape(&snap.package_version),
        snap.package_size,
        json_escape(&snap.package_sha256),
        json_escape(&snap.data_dir),
        machines.join(","),
        snap.exam_blocker.is_some(),
        serialize_exam_blocker_json(snap.exam_blocker.as_ref())
    )
}
