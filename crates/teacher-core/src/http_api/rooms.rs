use super::*;

// --- Multi-room profiles -------------------------------------------------
// Every route here sits behind the same per-run X-QLPM-Token check as the
// rest of /api/*. Responses carry id/name/active only: the room code and
// the derived key are never returned, and request bodies (which contain
// the code on create/edit) are never logged.

pub(super) enum RoomsAction<'a> {
    List,
    Create(&'a [u8]),
    Select(&'a str),
    Edit(&'a str, &'a [u8]),
    Delete(&'a str, &'a [u8]),
}

pub(super) fn rooms_json(summaries: &[RoomSummary], active_id: &str) -> String {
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

pub(super) fn respond_rooms_error(stream: &mut TcpStream, status: &str, message: &str) {
    let body = format!(r#"{{"ok":false,"error":"{}"}}"#, json_escape(message));
    let _ = write_http_response(
        stream,
        status,
        "application/json; charset=utf-8",
        body.as_bytes(),
    );
}

pub(super) fn respond_rooms(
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

    let result: Result<(), String> = (|| match action {
        RoomsAction::List => Ok(()),
        RoomsAction::Create(body) => {
            let fields = parse_flat_json(body)?;
            let name = fields.get("name").cloned().unwrap_or_default();
            let code = fields.get("code").cloned().unwrap_or_default();
            if code.is_empty() {
                return Err(
                    "Thầy nhập mã phòng 4 ký tự cho phòng mới giúp em (ví dụ: A1B2).".to_string(),
                );
            }
            let created = store.create(&name, &code)?;
            message = format!(
                    "Đã tạo phòng '{}'. Thầy bấm vào tên phòng trong danh sách để chuyển sang phòng đó.",
                    created.name
                );
            Ok(())
        }
        RoomsAction::Select(id) => {
            // Kiểm tra ca thi TRƯỚC khi đổi hồ sơ phòng đang chọn:
            // chuyển phòng bị chặn giữa ca thì hồ sơ cũng không đổi,
            // không lệch với phòng máy chủ đang phục vụ.
            if id != store.active_id() {
                if let Some(target) = store.summaries().into_iter().find(|r| r.id == id) {
                    server.ensure_room_switch_allowed(&target.name)?;
                }
            }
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
            // Sửa tên/mã phòng đang dùng là đổi phòng đang phục vụ:
            // chặn trước khi sửa hồ sơ nếu còn ca chưa kết thúc.
            if id == store.active_id() && !name.trim().is_empty() {
                let current_name = store
                    .summaries()
                    .into_iter()
                    .find(|r| r.active)
                    .map(|r| r.name)
                    .unwrap_or_default();
                let code_changed = code.map(|c| !c.trim().is_empty()).unwrap_or(false);
                if name.trim() != current_name || code_changed {
                    server.ensure_room_switch_allowed(name.trim())?;
                }
            }
            let (summary, active_changed) = store.edit(id, &name, code)?;
            if active_changed {
                let profile = store
                    .active()
                    .cloned()
                    .ok_or("Không còn phòng đang chọn.")?;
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
            let summaries = store.summaries();
            let deleted_name = summaries
                .iter()
                .find(|r| r.id == id)
                .map(|r| r.name.clone())
                .unwrap_or_default();
            // Xóa phòng đang dùng sẽ chuyển sang phòng còn lại đầu
            // tiên: chặn trước khi xóa hồ sơ nếu còn ca chưa kết thúc.
            if id == store.active_id() {
                if let Some(new_active) = summaries.iter().find(|r| r.id != id) {
                    server.ensure_room_switch_allowed(&new_active.name)?;
                }
            }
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
            let _ = write_http_response(
                stream,
                "200 OK",
                "application/json; charset=utf-8",
                json.as_bytes(),
            );
        }
        Err(err) => respond_rooms_error(stream, "400 Bad Request", &err),
    }
}
