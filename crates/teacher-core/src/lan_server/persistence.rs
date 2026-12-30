use super::*;

pub fn validate_machine_number(raw: &str) -> Result<String, String> {
    let cleaned = raw.trim().to_string();
    if cleaned.is_empty() || cleaned.chars().count() > 20 {
        return Err("Số máy phải có 1 đến 20 ký tự.".to_string());
    }
    if !cleaned
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
    {
        return Err("Số máy chỉ gồm chữ, số, khoảng trắng, '-' hoặc '_'.".to_string());
    }
    Ok(cleaned)
}

pub(super) fn machine_numbers_path(data_dir: &std::path::Path) -> PathBuf {
    data_dir.join("machine_numbers.tsv")
}

pub(super) fn escape_tsv_field(raw: &str) -> String {
    raw.replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

pub(super) fn unescape_tsv_field(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Load persisted (room, machine_id) -> machine_number assignments.
/// Missing/corrupt lines are skipped; a missing file means none assigned.
pub(super) fn load_machine_numbers(
    data_dir: &std::path::Path,
) -> BTreeMap<(String, String), String> {
    let mut map = BTreeMap::new();
    let Ok(text) = fs::read_to_string(machine_numbers_path(data_dir)) else {
        return map;
    };
    for line in text.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() != 3 {
            continue;
        }
        let room = unescape_tsv_field(fields[0]);
        let machine = unescape_tsv_field(fields[1]);
        if validate_machine_id(&machine) {
            if let Ok(number) = validate_machine_number(&unescape_tsv_field(fields[2])) {
                map.insert((room, machine), number);
            }
        }
    }
    map
}

/// Ghi bản chụp số máy (số thứ tự `seq` lấy trong khóa map) xuống đĩa
/// mà không giữ khóa nào trong lúc ghi: tệp tạm riêng theo `seq` nên
/// các lần ghi song song không giẫm nhau, và chỉ rename đè khi `seq`
/// còn mới hơn bản đã lưu — bản chụp cũ ghi chậm xong sau không ghi
/// ngược mất số máy mới (bản mới là siêu tập của bản cũ vì map chỉ
/// thêm/cập nhật). Khóa `machine_numbers_persisted_seq` chỉ giữ lúc
/// so thứ tự + rename. Trả `Ok` cả khi bản chụp đã bị bản mới hơn
/// thay thế (số máy vẫn đã lưu trong bản mới đó).
pub(super) fn persist_machine_numbers(
    shared: &ServerShared,
    map: &BTreeMap<(String, String), String>,
    seq: u64,
) -> Result<(), String> {
    let tmp = write_machine_numbers_tmp(&shared.data_dir, map, seq)?;
    commit_machine_numbers_tmp(
        &shared.data_dir,
        &tmp,
        seq,
        &shared.machine_numbers_persisted_seq,
    )
    .map(|_| ())
}

pub(super) fn write_machine_numbers_tmp(
    data_dir: &std::path::Path,
    map: &BTreeMap<(String, String), String>,
    seq: u64,
) -> Result<PathBuf, String> {
    fs::create_dir_all(data_dir).map_err(|e| format!("Không tạo được thư mục dữ liệu: {e}"))?;
    let mut text = String::new();
    for ((room, machine), number) in map {
        text.push_str(&format!(
            "{}\t{}\t{}\n",
            escape_tsv_field(room),
            escape_tsv_field(machine),
            escape_tsv_field(number)
        ));
    }
    let tmp = data_dir.join(format!("machine_numbers.tsv.tmp.{seq}"));
    if let Err(e) = fs::write(&tmp, text.as_bytes()) {
        // Ghi dở dang cũng không để lại tệp tạm rác.
        let _ = fs::remove_file(&tmp);
        return Err(format!("Không ghi được tệp số máy tạm: {e}"));
    }
    Ok(tmp)
}

/// Rename tệp tạm thành tệp số máy chính nếu `seq` mới hơn bản đã
/// lưu; bản cũ hơn bị xóa tệp tạm và coi như đã lưu xong (`false`).
pub(super) fn commit_machine_numbers_tmp(
    data_dir: &std::path::Path,
    tmp: &std::path::Path,
    seq: u64,
    persisted_seq: &Mutex<u64>,
) -> Result<bool, String> {
    let mut persisted = persisted_seq.lock().unwrap_or_else(|e| e.into_inner());
    if seq <= *persisted {
        drop(persisted);
        let _ = fs::remove_file(tmp);
        return Ok(false);
    }
    if let Err(e) = fs::rename(tmp, machine_numbers_path(data_dir)) {
        // Rename lỗi (đĩa đầy, tệp đích bị khóa...): dọn tệp tạm
        // `.tmp.{seq}` để không rác dần trong thư mục dữ liệu, và
        // KHÔNG tăng `persisted` để lần lưu sau vẫn thử lại được.
        drop(persisted);
        let _ = fs::remove_file(tmp);
        return Err(format!("Không lưu được số máy: {e}"));
    }
    *persisted = seq;
    Ok(true)
}

pub(super) fn machine_number_for(
    shared: &ServerShared,
    room_name: &str,
    machine_id: &str,
) -> String {
    shared
        .machine_numbers
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(room_name.to_string(), machine_id.to_string()))
        .cloned()
        .unwrap_or_default()
}

/// Append one entry to the classroom event log served at `/api/acks`
/// (the teacher UI renders these as log lines). `room_generation` là
/// generation của kết nối gửi gói (bản chụp phòng lúc bắt tay), không
/// phải generation đang phục vụ lúc ghi: gói phòng cũ xử lý dở qua
/// lúc chuyển phòng mang generation cũ và bị `recent_acks` lọc khỏi
/// phòng mới.

/// Tệp sơ đồ riêng của một phòng: `layouts/<phòng>-<hash8>.json`.
/// Hậu tố hash của tên phòng gốc tránh hai phòng khác nhau nhưng sau
/// khi làm sạch lại trùng tên tệp (ví dụ `Phòng/1` và `Phòng_1`), và
/// tên phòng CON/NUL... vẫn thành tên tệp thường.
pub(super) fn layout_path(data_dir: &std::path::Path, room_name: &str) -> PathBuf {
    let component: String = room_dir_name(room_name).chars().take(60).collect();
    let digest = sha256(room_name.trim().as_bytes());
    data_dir
        .join("layouts")
        .join(format!("{component}-{}.json", hex_encode(&digest[..4])))
}

/// Di chuyển sơ đồ chung cũ `room_layout.json` thành tệp riêng của
/// phòng đầu tiên mở/lưu sau nâng cấp. Đã có tệp riêng thì không đụng
/// gì; đổi tên thất bại thì sao chép rồi xóa tệp cũ. Gọi dưới
/// `layout_mutex`.
pub(super) fn migrate_legacy_layout(data_dir: &std::path::Path, dest_path: &std::path::Path) {
    if dest_path.exists() {
        return;
    }
    let legacy = data_dir.join("room_layout.json");
    if !legacy.is_file() {
        return;
    }
    if let Some(parent) = dest_path.parent() {
        if fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    if fs::rename(&legacy, dest_path).is_err() && fs::copy(&legacy, dest_path).is_ok() {
        let _ = fs::remove_file(&legacy);
    }
}

impl TeacherServerHandle {
    pub fn load_layout_json(&self) -> Option<String> {
        // layout_mutex là khóa chuyên dụng cho tệp sơ đồ: giữ trong lúc
        // migrate/đọc để hai yêu cầu không tranh nhau đổi tên tệp cũ.
        // Tên phòng lấy trong khóa để không đọc sơ đồ phòng vừa rời.
        let _guard = self
            .shared
            .layout_mutex
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dest_path = layout_path(&self.shared.data_dir, &self.room_name());
        migrate_legacy_layout(&self.shared.data_dir, &dest_path);
        fs::read_to_string(dest_path).ok()
    }

    pub fn save_layout_json(&self, body: &str) -> Result<(), String> {
        if body.len() > MAX_LAYOUT_JSON_BYTES {
            return Err("Dữ liệu sơ đồ phòng máy vượt quá giới hạn 512 KB".to_string());
        }
        let trimmed = body.trim();
        if !trimmed.starts_with('{') || !trimmed.ends_with('}') {
            return Err("Định dạng sơ đồ JSON không hợp lệ".to_string());
        }
        let _guard = self
            .shared
            .layout_mutex
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dest_path = layout_path(&self.shared.data_dir, &self.room_name());
        // Nhận tệp sơ đồ chung cũ về phòng này trước khi ghi đè, để
        // phòng khác sau này không migrate nhầm sơ đồ của phòng này.
        migrate_legacy_layout(&self.shared.data_dir, &dest_path);
        if let Some(parent) = dest_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Không tạo được thư mục sơ đồ phòng: {e}"))?;
        }
        let tmp_path = dest_path.with_extension("json.tmp");
        fs::write(&tmp_path, trimmed.as_bytes())
            .map_err(|e| format!("Không ghi được tệp tạm sơ đồ: {e}"))?;
        fs::rename(&tmp_path, &dest_path)
            .map_err(|e| format!("Không lưu được sơ đồ phòng '{}': {e}", dest_path.display()))?;
        Ok(())
    }

    /// Thư mục gửi/thu bài giáo viên đã chọn (mặc định send rỗng,
    /// collect là `server_data/BaiDaThu`).
    pub fn paths_settings(&self) -> PathsSettings {
        self.shared
            .paths_settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Cập nhật lựa chọn thư mục và lưu bền vững vào `server_data`.
    /// `None` = giữ nguyên; `send_dir=Some("")` xóa lựa chọn gửi;
    /// `collect_dir=Some("")` về mặc định `server_data/BaiDaThu`.
    /// Thư mục gửi phải tồn tại; thư mục thu được tạo ngay để kiểm chứng
    /// ghi được trước khi vào tiết kiểm tra.
    pub fn update_paths_settings(
        &self,
        send_dir: Option<String>,
        collect_dir: Option<String>,
    ) -> Result<PathsSettings, String> {
        let mut next = self.paths_settings();
        if let Some(raw) = send_dir {
            let value = validate_dir_value("Thư mục gửi bài", &raw)?;
            if !value.is_empty() && !PathBuf::from(&value).is_dir() {
                return Err(format!(
                    "Thư mục gửi bài không tồn tại hoặc không phải thư mục: '{value}'"
                ));
            }
            next.send_dir = value;
        }
        if let Some(raw) = collect_dir {
            let value = validate_dir_value("Thư mục thu bài", &raw)?;
            if value.is_empty() {
                next.collect_dir = PathsSettings::defaults(&self.shared.data_dir).collect_dir;
            } else {
                fs::create_dir_all(&value)
                    .map_err(|e| format!("Không tạo/mở được thư mục thu bài '{value}': {e}"))?;
                if !PathBuf::from(&value).is_dir() {
                    return Err(format!("Thư mục thu bài không phải thư mục: '{value}'"));
                }
                next.collect_dir = value;
            }
        }
        // Lưu file trước, thành công mới đổi trạng thái trong bộ nhớ.
        save_paths_settings(&self.shared.data_dir, &next)?;
        let mut guard = self
            .shared
            .paths_settings
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = next.clone();
        Ok(next)
    }

    /// Assign/edit the machine number of one station in the active room.
    /// Persisted per room+machine (survives restarts/reconnects) and
    /// pushed to the station immediately when it is online. Returns how
    /// many stations received the update (0 when offline; still saved).
    pub fn assign_machine_number(&self, machine_id: &str, number: &str) -> Result<usize, String> {
        if !validate_machine_id(machine_id) {
            return Err(format!("Mã máy không hợp lệ: {machine_id}"));
        }
        let number = validate_machine_number(number)?;
        let room = active_room_snapshot(&self.shared);
        // Khóa map chỉ giữ lúc cập nhật + chụp bản sao + lấy số thứ
        // tự; ghi đĩa nằm ngoài mọi khóa nên tra cứu số máy
        // (`machine_number_for`) không chờ I/O. Thứ tự lưu được giữ
        // bằng số thứ tự bản chụp, không bằng khóa giữ suốt lúc ghi.
        let (snapshot, seq) = {
            let mut numbers = self
                .shared
                .machine_numbers
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            numbers.insert((room.name.clone(), machine_id.to_string()), number.clone());
            let seq = self
                .shared
                .machine_numbers_seq
                .fetch_add(1, Ordering::SeqCst)
                + 1;
            (numbers.clone(), seq)
        };
        persist_machine_numbers(&self.shared, &snapshot, seq)?;
        let current = {
            let mut guard = self
                .shared
                .stations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            // Chỉ đẩy xuống máy thuộc đúng generation đã gán: chuyển
            // phòng giữa chừng không ghi số máy phòng cũ lên máy trùng
            // mã của phòng mới (số đã lưu theo phòng cũ, áp khi quay lại).
            guard
                .get_mut(machine_id)
                .filter(|st| st.room_generation == room.generation)
                .map(|st| {
                    st.machine_number = number.clone();
                    (
                        st.ready,
                        st.bubble_enabled,
                        st.bubble_locked,
                        st.chat_enabled,
                    )
                })
        };
        match current {
            Some((true, enabled, locked, chat_enabled)) => {
                let packet = TeacherPacket::SetBubble {
                    request_id: 0,
                    enabled,
                    locked,
                    machine_number: number,
                    chat_enabled,
                };
                match self.send_to_station(machine_id, &packet) {
                    Ok(()) => Ok(1),
                    Err(_) => Ok(0), // saved; applied on next connect
                }
            }
            _ => Ok(0),
        }
    }
}
