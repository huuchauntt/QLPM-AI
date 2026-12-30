use super::*;

pub(super) fn register_collect_sessions(
    shared: &ServerShared,
    machine_ids: &[String],
    packet: &TeacherPacket,
) -> HashSet<String> {
    let TeacherPacket::CollectFiles {
        request_id,
        source_dir,
        ..
    } = packet
    else {
        return HashSet::new();
    };
    let mut newly = HashSet::new();
    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
    for id in machine_ids {
        if let Some(st) = guard.get_mut(id) {
            if !st.collect_sessions.contains_key(request_id) {
                st.collect_sessions
                    .insert(*request_id, CollectSession::new(false, source_dir.clone()));
                newly.insert(id.clone());
            }
        }
    }
    newly
}

/// Gỡ phiên thu vừa đăng ký khi lệnh thu không gửi được tới máy.
pub(super) fn unregister_collect_sessions(
    shared: &ServerShared,
    machine_ids: &HashSet<String>,
    packet: &TeacherPacket,
) {
    let TeacherPacket::CollectFiles { request_id, .. } = packet else {
        return;
    };
    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
    for id in machine_ids {
        if let Some(st) = guard.get_mut(id) {
            st.collect_sessions.remove(request_id);
        }
    }
}

/// Station-state side effects of a packet that was actually written to the
/// given stations: check-in pending flag and homework-collection session
/// registration. Applied only to stations the packet reached, so a failed
/// send never leaves a station stuck in "waiting for check-in".
pub(super) fn apply_sent_packet_side_effects(
    shared: &ServerShared,
    machine_ids: &[String],
    packet: &TeacherPacket,
) {
    match packet {
        TeacherPacket::RequestCheckIn { .. } => {
            set_checkin_pending(shared, machine_ids, true);
        }
        TeacherPacket::CancelCheckIn { .. } => {
            set_checkin_pending(shared, machine_ids, false);
        }
        TeacherPacket::CollectFiles {
            request_id,
            source_dir,
            ..
        } => {
            let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            for id in machine_ids {
                if let Some(st) = guard.get_mut(id) {
                    // send_collect đã đăng ký phiên kèm cờ kiểm tra trước
                    // khi gửi; or_insert ở đây chỉ cho đường gửi trực tiếp
                    // cũ (không kiểm tra, không xóa bài).
                    st.collect_sessions
                        .entry(*request_id)
                        .or_insert_with(|| CollectSession::new(false, source_dir.clone()));
                }
            }
        }
        TeacherPacket::SetBubble {
            enabled,
            locked,
            machine_number,
            chat_enabled,
            ..
        } => {
            let room_name = active_room_snapshot(shared).name;
            let mut numbers_changed = false;
            // Chat open/close transitions for the activity log. Only a
            // real change is recorded, so the on-connect bubble push and
            // machine-number updates (chat state unchanged) stay out.
            let mut chat_transitions: Vec<(String, String, String, bool)> = Vec::new();
            {
                let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                for id in machine_ids {
                    if let Some(st) = guard.get_mut(id) {
                        let was_chat_enabled = st.chat_enabled;
                        st.bubble_enabled = *enabled;
                        st.bubble_locked = *locked;
                        // Mirror agent: disabling the bubble closes chat.
                        st.chat_enabled = *enabled && *chat_enabled;
                        if st.chat_enabled != was_chat_enabled {
                            chat_transitions.push((
                                id.clone(),
                                st.machine_number.clone(),
                                st.student_name.clone(),
                                st.chat_enabled,
                            ));
                        }
                        if !machine_number.trim().is_empty() {
                            st.machine_number = machine_number.trim().to_string();
                        }
                    }
                }
            }
            for (id, number, student_name, opened) in chat_transitions {
                log_activity(
                    shared,
                    &room_name,
                    &id,
                    &number,
                    &student_name,
                    if opened { "chat-open" } else { "chat-close" },
                    if opened {
                        "Giáo viên mở giao tiếp (học sinh nhắn tin được)".to_string()
                    } else {
                        "Giáo viên đóng giao tiếp (học sinh chỉ giơ tay được)".to_string()
                    },
                );
            }
            if !machine_number.trim().is_empty() {
                // Như assign_machine_number: khóa map chỉ lúc cập nhật
                // + chụp + lấy số thứ tự, ghi đĩa ngoài mọi khóa.
                let snapshot = {
                    let mut numbers = shared
                        .machine_numbers
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    for id in machine_ids {
                        let key = (room_name.clone(), id.clone());
                        if numbers.get(&key).map(|v| v.as_str()) != Some(machine_number.trim()) {
                            numbers.insert(key, machine_number.trim().to_string());
                            numbers_changed = true;
                        }
                    }
                    numbers_changed.then(|| {
                        let seq = shared.machine_numbers_seq.fetch_add(1, Ordering::SeqCst) + 1;
                        (numbers.clone(), seq)
                    })
                };
                if let Some((snapshot, seq)) = snapshot {
                    let _ = persist_machine_numbers(shared, &snapshot, seq);
                }
            }
        }
        TeacherPacket::SetHardInternetLock { enabled, .. } => {
            let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            for id in machine_ids {
                if let Some(st) = guard.get_mut(id) {
                    st.internet_lock = *enabled;
                }
            }
        }
        TeacherPacket::SetRules {
            internet_lock,
            app_lock,
            sensitive_keywords,
            coccoc_lock,
            ..
        } => {
            let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            for id in machine_ids {
                if let Some(st) = guard.get_mut(id) {
                    st.internet_lock = *internet_lock;
                    st.app_lock = *app_lock;
                    st.sensitive_keywords = *sensitive_keywords;
                    st.coccoc_lock = *coccoc_lock;
                }
            }
        }
        _ => {}
    }
}

pub(super) fn set_checkin_pending(shared: &ServerShared, machine_ids: &[String], pending: bool) {
    let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
    for id in machine_ids {
        if let Some(st) = guard.get_mut(id) {
            st.checkin_pending = pending;
        }
    }
}

/// Validate a teacher-assigned machine number (bubble label): 1..=20
/// chars of letters/digits/space/`-`/`_`, trimmed. Returns the cleaned
/// value. (20 matches the wire limit MAX_MACHINE_NUMBER_CHARS.)

pub(super) fn packet_for_agent_capabilities(
    packet: &TeacherPacket,
    agent_capabilities: u32,
) -> std::borrow::Cow<'_, TeacherPacket> {
    match packet {
        TeacherPacket::DeleteCollectedFiles {
            request_id,
            source_dir,
            relative_paths,
            checks,
        } if !checks.is_empty() && agent_capabilities & AGENT_CAP_DELETE_COLLECTED_CHECKS == 0 => {
            std::borrow::Cow::Owned(TeacherPacket::DeleteCollectedFiles {
                request_id: *request_id,
                source_dir: source_dir.clone(),
                relative_paths: relative_paths.clone(),
                checks: Vec::new(),
            })
        }
        _ => std::borrow::Cow::Borrowed(packet),
    }
}

pub(super) fn write_teacher_packet(
    writer: &Arc<Mutex<StationWriter>>,
    packet: &TeacherPacket,
) -> Result<(), String> {
    let mut guard = writer
        .lock()
        .map_err(|_| "Khóa luồng ghi TCP bị lỗi (poisoned)".to_string())?;
    let plaintext = packet.encode();
    // Kiểm tra kích thước TRƯỚC khi seal: seal() tăng counter AEAD, nên
    // nếu seal xong mới phát hiện khung vượt MAX_FRAME_BYTES và không
    // gửi, counter phía teacher lệch một nhịp so với agent và mọi khung
    // sau đều không xác thực được (ngắt phiên). Khung trên dây là
    // ciphertext + thẻ AEAD 16 byte.
    if plaintext.len().saturating_add(AEAD_TAG_BYTES) > MAX_FRAME_BYTES {
        return Err(format!(
            "Khung dữ liệu vượt quá giới hạn {} bytes ({} bytes sau mã hóa); chưa gửi gói nào, phiên vẫn nguyên",
            MAX_FRAME_BYTES,
            plaintext.len().saturating_add(AEAD_TAG_BYTES)
        ));
    }
    let sealed = guard.session.seal(&plaintext);
    if let Err(e) = write_frame(&mut guard.stream, &sealed) {
        // Đã seal nhưng ghi lỗi/dở: bộ đếm AEAD và luồng TCP lệch nhau, phiên không
        // còn dùng được. Đóng hẳn để trạm tự kết nối lại thay vì gửi tiếp khung sai.
        let _ = guard.stream.shutdown(std::net::Shutdown::Both);
        return Err(e);
    }
    guard
        .stream
        .flush()
        .map_err(|e| format!("Lỗi flush gói tin TCP: {e}"))?;
    Ok(())
}

const MAX_DISPATCH_WORKERS: usize = 16;

/// Execute `f` across `items` using up to `max_workers` scoped OS threads, preserving input order.
/// Runs inline on the caller thread when `items.len() <= 1`.
pub(super) fn parallel_map_bounded<T, R, F>(items: Vec<T>, max_workers: usize, f: F) -> Vec<R>
where
    T: Send + Sync,
    R: Send,
    F: Fn(&T) -> R + Sync,
{
    let len = items.len();
    if len == 0 {
        return Vec::new();
    }
    if len == 1 || max_workers <= 1 {
        return items.iter().map(f).collect();
    }

    let worker_count = max_workers.min(len);
    let next_idx = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<R>>> = Mutex::new((0..len).map(|_| None).collect());

    thread::scope(|scope| {
        for _ in 0..worker_count {
            let next_idx = &next_idx;
            let items = &items;
            let results = &results;
            let f = &f;
            scope.spawn(move || loop {
                let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                if idx >= len {
                    break;
                }
                let val = f(&items[idx]);
                if let Ok(mut guard) = results.lock() {
                    guard[idx] = Some(val);
                }
            });
        }
    });

    results
        .into_inner()
        .unwrap_or_else(|e| e.into_inner())
        .into_iter()
        .flatten()
        .collect()
}

fn dispatch_ready_targets(
    shared: &ServerShared,
    targets: Vec<(String, Arc<Mutex<StationWriter>>, u32)>,
    packet: &TeacherPacket,
) -> Result<usize, String> {
    if targets.is_empty() {
        return Ok(0);
    }

    let target_ids: Vec<String> = targets.iter().map(|(id, _, _)| id.clone()).collect();
    let newly_registered = register_collect_sessions(shared, &target_ids, packet);
    let outcomes = parallel_map_bounded(targets, MAX_DISPATCH_WORKERS, |(id, writer, caps)| {
        let adapted = packet_for_agent_capabilities(packet, *caps);
        let res = write_teacher_packet(writer, &adapted);
        (id.clone(), res)
    });

    let mut sent_ids = Vec::new();
    let mut failed_collect = HashSet::new();
    let mut errors = Vec::new();
    for (id, res) in outcomes {
        match res {
            Ok(()) => sent_ids.push(id),
            Err(err) => {
                if newly_registered.contains(&id) {
                    failed_collect.insert(id.clone());
                }
                errors.push(format!("{id}: {err}"));
            }
        }
    }
    if !failed_collect.is_empty() {
        unregister_collect_sessions(shared, &failed_collect, packet);
    }

    if sent_ids.is_empty() && !errors.is_empty() {
        Err(format!(
            "Không gửi được gói tin tới máy nào: {}",
            errors.join("; ")
        ))
    } else {
        let sent = sent_ids.len();
        apply_sent_packet_side_effects(shared, &sent_ids, packet);
        log_teacher_command(shared, &sent_ids, packet);
        Ok(sent)
    }
}

impl TeacherServerHandle {
    pub fn send_to_station(&self, machine_id: &str, packet: &TeacherPacket) -> Result<(), String> {
        let (writer, agent_capabilities) = {
            let generation = active_room_snapshot(&self.shared).generation;
            let guard = self
                .shared
                .stations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            guard
                .get(machine_id)
                .filter(|st| st.ready && st.room_generation == generation)
                .map(|st| (Arc::clone(&st.writer), st.agent_capabilities))
                .ok_or_else(|| format!("Máy trạm '{machine_id}' không đang kết nối"))?
        };
        let packet = &packet_for_agent_capabilities(packet, agent_capabilities);
        // Lệnh thu gửi trực tiếp: đăng ký phiên chờ TRƯỚC khi ghi
        // socket, nếu không máy học sinh trả tệp rất nhanh có thể tới
        // trước lúc đăng ký và bị từ chối oan như tệp không được yêu cầu.
        let newly_registered =
            register_collect_sessions(&self.shared, &[machine_id.to_string()], packet);
        if let Err(err) = write_teacher_packet(&writer, packet) {
            unregister_collect_sessions(&self.shared, &newly_registered, packet);
            return Err(err);
        }
        apply_sent_packet_side_effects(&self.shared, &[machine_id.to_string()], packet);
        log_teacher_command(&self.shared, &[machine_id.to_string()], packet);
        Ok(())
    }

    /// Gửi song song một gói tin tới danh sách máy chỉ định (loại trùng, chỉ lấy máy
    /// sẵn sàng trong generation phòng hiện tại).
    pub fn send_to_targets(
        &self,
        machine_ids: &[String],
        packet: &TeacherPacket,
    ) -> Result<usize, String> {
        let mut seen = HashSet::new();
        let generation = active_room_snapshot(&self.shared).generation;
        let (targets, missing): (Vec<(String, Arc<Mutex<StationWriter>>, u32)>, Vec<String>) = {
            let guard = self
                .shared
                .stations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut ready = Vec::new();
            let mut missing = Vec::new();
            for id in machine_ids {
                if !seen.insert(id.clone()) {
                    continue;
                }
                match guard
                    .get(id)
                    .filter(|st| st.ready && st.room_generation == generation)
                {
                    Some(st) => {
                        ready.push((id.clone(), Arc::clone(&st.writer), st.agent_capabilities))
                    }
                    None => missing.push(id.clone()),
                }
            }
            (ready, missing)
        };
        if targets.is_empty() && !missing.is_empty() {
            return Err(format!(
                "Máy trạm '{}' không đang kết nối",
                missing.join(", ")
            ));
        }
        dispatch_ready_targets(&self.shared, targets, packet)
    }

    /// Gửi lệnh thu bài, đăng ký phiên thu kèm cờ chế độ kiểm tra trước
    /// khi gói tới máy học sinh. Pha xóa bài (nếu kiểm tra) chỉ chạy sau
    /// khi ack thu về và máy giáo viên kiểm chứng đủ tệp/dung lượng đã
    /// lưu — xem `exam_delete_decision`. Máy gửi lỗi bị gỡ phiên ngay để
    /// không còn phiên kiểm tra treo.
    pub fn send_collect(
        &self,
        machine_ids: Option<&[String]>,
        packet: &TeacherPacket,
        exam: bool,
    ) -> Result<usize, String> {
        let (request_id, source_dir) = match packet {
            TeacherPacket::CollectFiles {
                request_id,
                source_dir,
                ..
            } => (*request_id, source_dir.clone()),
            _ => return Err("send_collect chỉ nhận gói CollectFiles".to_string()),
        };
        if super::update::update_running(&self.shared) {
            return Err("Đang cập nhật máy học sinh, chưa thu bài được. Thầy chờ cập nhật xong hoặc hủy đợt cập nhật.".into());
        }
        let room = active_room_snapshot(&self.shared);
        let (targets, missing): (Vec<(String, Arc<Mutex<StationWriter>>, u32)>, Vec<String>) = {
            let mut guard = self
                .shared
                .stations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let ids: Vec<String> = match machine_ids {
                Some(ids) => {
                    let mut seen = HashSet::new();
                    ids.iter()
                        .filter(|id| seen.insert((*id).clone()))
                        .cloned()
                        .collect()
                }
                None => guard
                    .values()
                    .filter(|st| st.ready && st.room_generation == room.generation)
                    .map(|st| st.machine_id.clone())
                    .collect(),
            };
            let mut ready_targets = Vec::new();
            let mut missing = Vec::new();
            for id in ids {
                if let Some(st) = guard.get_mut(&id) {
                    if st.ready && st.room_generation == room.generation {
                        st.collect_sessions
                            .insert(request_id, CollectSession::new(exam, source_dir.clone()));
                        ready_targets.push((id, Arc::clone(&st.writer), st.agent_capabilities));
                        continue;
                    }
                }
                if machine_ids.is_some() {
                    missing.push(id);
                }
            }
            (ready_targets, missing)
        };
        if targets.is_empty() {
            return if !missing.is_empty() {
                Err(format!(
                    "Máy trạm '{}' không đang kết nối",
                    missing.join(", ")
                ))
            } else {
                Ok(0)
            };
        }

        let outcomes = parallel_map_bounded(targets, MAX_DISPATCH_WORKERS, |(id, writer, caps)| {
            let adapted = packet_for_agent_capabilities(packet, *caps);
            let res = write_teacher_packet(writer, &adapted);
            (id.clone(), res)
        });

        let mut sent_ids = Vec::new();
        let mut failed_ids = Vec::new();
        let mut errors = Vec::new();
        for (id, res) in outcomes {
            match res {
                Ok(()) => sent_ids.push(id),
                Err(err) => {
                    errors.push(format!("{id}: {err}"));
                    failed_ids.push(id);
                }
            }
        }
        if !failed_ids.is_empty() {
            let mut guard = self
                .shared
                .stations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            for id in &failed_ids {
                if let Some(st) = guard.get_mut(id) {
                    st.collect_sessions.remove(&request_id);
                }
            }
        }
        if !sent_ids.is_empty() {
            apply_sent_packet_side_effects(&self.shared, &sent_ids, packet);
            log_teacher_command(&self.shared, &sent_ids, packet);
            if exam {
                for id in &sent_ids {
                    let (number, name) = station_log_identity(&self.shared, &room.name, id);
                    log_activity(
                        &self.shared,
                        &room.name,
                        id,
                        &number,
                        &name,
                        "exam-collect-request",
                        format!(
                            "Giáo viên thu bài chế độ kiểm tra từ '{source_dir}': chỉ xóa bài trên máy học sinh sau khi máy giáo viên nhận và kiểm chứng đủ"
                        ),
                    );
                }
            }
        }
        if sent_ids.is_empty() && !errors.is_empty() {
            Err(errors.join("; "))
        } else {
            Ok(sent_ids.len())
        }
    }

    /// Send SetBubble to the given stations (`None` = all ready). Each
    /// station keeps its own persisted machine number unless
    /// `machine_number` overrides it. Returns stations reached.
    pub fn send_bubble(
        &self,
        machine_ids: Option<&[String]>,
        request_id: u64,
        enabled: bool,
        locked: bool,
        machine_number: Option<&str>,
        chat_enabled: bool,
    ) -> Result<usize, String> {
        let override_number = match machine_number {
            Some(raw) if !raw.trim().is_empty() => Some(validate_machine_number(raw)?),
            _ => None,
        };
        let room = active_room_snapshot(&self.shared);
        let (raw_targets, missing): (Vec<(String, Arc<Mutex<StationWriter>>)>, Vec<String>) = {
            let guard = self
                .shared
                .stations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let ids: Vec<String> = match machine_ids {
                Some(ids) => {
                    let mut seen = HashSet::new();
                    ids.iter()
                        .filter(|id| seen.insert((*id).clone()))
                        .cloned()
                        .collect()
                }
                None => guard
                    .values()
                    .filter(|st| st.ready && st.room_generation == room.generation)
                    .map(|st| st.machine_id.clone())
                    .collect(),
            };
            let mut ready = Vec::new();
            let mut missing = Vec::new();
            for id in ids {
                match guard
                    .get(&id)
                    .filter(|st| st.ready && st.room_generation == room.generation)
                {
                    Some(st) => ready.push((id, Arc::clone(&st.writer))),
                    None if machine_ids.is_some() => missing.push(id),
                    None => {}
                }
            }
            (ready, missing)
        };
        if raw_targets.is_empty() {
            return if !missing.is_empty() {
                Err(format!(
                    "Máy trạm '{}' không đang kết nối",
                    missing.join(", ")
                ))
            } else {
                Ok(0)
            };
        }
        let targets: Vec<(String, Arc<Mutex<StationWriter>>, TeacherPacket)> = raw_targets
            .into_iter()
            .map(|(id, writer)| {
                let number = override_number
                    .clone()
                    .unwrap_or_else(|| machine_number_for(&self.shared, &room.name, &id));
                let packet = TeacherPacket::SetBubble {
                    request_id,
                    enabled,
                    locked,
                    machine_number: number,
                    chat_enabled,
                };
                (id, writer, packet)
            })
            .collect();
        let outcomes =
            parallel_map_bounded(targets, MAX_DISPATCH_WORKERS, |(id, writer, packet)| {
                let res = write_teacher_packet(writer, packet);
                (id.clone(), packet.clone(), res)
            });
        let mut sent = 0usize;
        let mut errors = Vec::new();
        for (id, packet, res) in outcomes {
            match res {
                Ok(()) => {
                    sent += 1;
                    let ids = [id];
                    apply_sent_packet_side_effects(&self.shared, &ids, &packet);
                    log_teacher_command(&self.shared, &ids, &packet);
                }
                Err(err) => errors.push(format!("{id}: {err}")),
            }
        }
        if sent == 0 && !errors.is_empty() {
            Err(errors.join("; "))
        } else {
            Ok(sent)
        }
    }

    /// Teacher handled the raised hand(s): clear hand/help/done/message
    /// on each reached station and show a confirmation message there.
    /// `None` targets = all ready stations. Returns stations reached.
    pub fn clear_hand_and_notify(
        &self,
        machine_ids: Option<&[String]>,
        request_id: u64,
    ) -> Result<usize, String> {
        let packet = TeacherPacket::ShowMessage {
            request_id,
            title: "Giáo viên đã ghi nhận".to_string(),
            text: "Thầy/cô đã ghi nhận yêu cầu của em.".to_string(),
        };
        let generation = active_room_snapshot(&self.shared).generation;
        let (targets, missing): (Vec<(String, Arc<Mutex<StationWriter>>, u32)>, Vec<String>) = {
            let guard = self
                .shared
                .stations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            match machine_ids {
                Some(ids) => {
                    let mut seen = HashSet::new();
                    let mut ready = Vec::new();
                    let mut missing = Vec::new();
                    for id in ids {
                        if !seen.insert(id.clone()) {
                            continue;
                        }
                        match guard
                            .get(id)
                            .filter(|st| st.ready && st.room_generation == generation)
                        {
                            Some(st) => ready.push((
                                id.clone(),
                                Arc::clone(&st.writer),
                                st.agent_capabilities,
                            )),
                            None => missing.push(id.clone()),
                        }
                    }
                    (ready, missing)
                }
                None => (
                    guard
                        .values()
                        .filter(|st| st.ready && st.room_generation == generation)
                        .map(|st| {
                            (
                                st.machine_id.clone(),
                                Arc::clone(&st.writer),
                                st.agent_capabilities,
                            )
                        })
                        .collect(),
                    Vec::new(),
                ),
            }
        };
        if targets.is_empty() {
            return if !missing.is_empty() {
                Err(format!(
                    "Máy trạm '{}' không đang kết nối",
                    missing.join(", ")
                ))
            } else {
                Ok(0)
            };
        }
        let outcomes = parallel_map_bounded(targets, MAX_DISPATCH_WORKERS, |(id, writer, caps)| {
            let adapted = packet_for_agent_capabilities(&packet, *caps);
            let res = write_teacher_packet(writer, &adapted);
            (id.clone(), res)
        });
        let mut sent_ids = Vec::new();
        let mut errors = Vec::new();
        for (id, res) in outcomes {
            match res {
                Ok(()) => sent_ids.push(id),
                Err(err) => errors.push(format!("{id}: {err}")),
            }
        }
        if !sent_ids.is_empty() {
            {
                let mut guard = self
                    .shared
                    .stations
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                for id in &sent_ids {
                    if let Some(st) = guard.get_mut(id) {
                        st.hand = false;
                        st.help = false;
                        st.done = false;
                        st.student_message.clear();
                    }
                }
            }
            apply_sent_packet_side_effects(&self.shared, &sent_ids, &packet);
            log_teacher_command(&self.shared, &sent_ids, &packet);
        }
        if sent_ids.is_empty() && !errors.is_empty() {
            Err(errors.join("; "))
        } else {
            Ok(sent_ids.len())
        }
    }

    /// Send a partial per-rule SafeGuard update (`None` targets = all
    /// ready stations; `None` rule = keep that station's current state).
    /// Each station receives one full SetRules (tag 118) merged from its
    /// own current rule state, and its stored state updates on success.
    pub fn send_rules(
        &self,
        machine_ids: Option<&[String]>,
        request_id: u64,
        internet_lock: Option<bool>,
        app_lock: Option<bool>,
        sensitive_keywords: Option<bool>,
        coccoc_lock: Option<bool>,
    ) -> Result<usize, String> {
        let generation = active_room_snapshot(&self.shared).generation;
        let (targets, missing): (
            Vec<(String, Arc<Mutex<StationWriter>>, TeacherPacket)>,
            Vec<String>,
        ) = {
            let guard = self
                .shared
                .stations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let ids: Vec<String> = match machine_ids {
                Some(ids) => {
                    let mut seen = HashSet::new();
                    ids.iter()
                        .filter(|id| seen.insert((*id).clone()))
                        .cloned()
                        .collect()
                }
                None => guard
                    .values()
                    .filter(|st| st.ready && st.room_generation == generation)
                    .map(|st| st.machine_id.clone())
                    .collect(),
            };
            let mut ready = Vec::new();
            let mut missing = Vec::new();
            for id in ids {
                match guard
                    .get(&id)
                    .filter(|st| st.ready && st.room_generation == generation)
                {
                    Some(st) => {
                        let packet = TeacherPacket::SetRules {
                            request_id,
                            internet_lock: internet_lock.unwrap_or(st.internet_lock),
                            app_lock: app_lock.unwrap_or(st.app_lock),
                            sensitive_keywords: sensitive_keywords.unwrap_or(st.sensitive_keywords),
                            coccoc_lock: coccoc_lock.unwrap_or(st.coccoc_lock),
                        };
                        ready.push((id, Arc::clone(&st.writer), packet));
                    }
                    None if machine_ids.is_some() => missing.push(id),
                    None => {}
                }
            }
            (ready, missing)
        };
        if targets.is_empty() {
            return if !missing.is_empty() {
                Err(format!(
                    "Máy trạm '{}' không đang kết nối",
                    missing.join(", ")
                ))
            } else {
                Ok(0)
            };
        }
        let outcomes =
            parallel_map_bounded(targets, MAX_DISPATCH_WORKERS, |(id, writer, packet)| {
                let res = write_teacher_packet(writer, packet);
                (id.clone(), packet.clone(), res)
            });
        let mut sent = 0usize;
        let mut errors = Vec::new();
        for (id, packet, res) in outcomes {
            match res {
                Ok(()) => {
                    sent += 1;
                    let ids = [id];
                    apply_sent_packet_side_effects(&self.shared, &ids, &packet);
                    log_teacher_command(&self.shared, &ids, &packet);
                }
                Err(err) => errors.push(format!("{id}: {err}")),
            }
        }
        if sent == 0 && !errors.is_empty() {
            Err(errors.join("; "))
        } else {
            Ok(sent)
        }
    }

    pub fn send_to_all(&self, packet: &TeacherPacket) -> Result<usize, String> {
        let generation = active_room_snapshot(&self.shared).generation;
        let targets: Vec<(String, Arc<Mutex<StationWriter>>, u32)> = {
            let guard = self
                .shared
                .stations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            guard
                .iter()
                .filter(|(_, st)| st.ready && st.room_generation == generation)
                .map(|(id, st)| (id.clone(), Arc::clone(&st.writer), st.agent_capabilities))
                .collect()
        };
        dispatch_ready_targets(&self.shared, targets, packet)
    }

    /// Send a whole folder (already scanned into ordered `PushFile`
    /// packets by the HTTP layer: intermediate files `open_mode=none`,
    /// the last one opens the sent root folder) to the target stations.
    /// Packets go sequentially per station over its existing encrypted
    /// session, so the agent saves them in order and opens the folder
    /// exactly once at the end. One activity row per reached station
    /// (not one per file); per-file acks are de-noised via
    /// `folder_ack_info`. Returns how many stations received every file;
    /// `Err` only when no station received the complete folder.
    pub fn send_folder_packets(
        &self,
        machine_ids: Option<&[String]>,
        packets: &[TeacherPacket],
        folder_name: &str,
        total_bytes: u64,
    ) -> Result<usize, String> {
        if packets.is_empty() {
            return Err("Thư mục gửi không có tệp nào để gửi.".to_string());
        }
        // Register ack de-noising before anything reaches a station.
        {
            let mut guard = self
                .shared
                .folder_ack_info
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            guard.retain(|_, info| info.created.elapsed() < Duration::from_secs(3600));
            for (idx, packet) in packets.iter().enumerate() {
                if let TeacherPacket::PushFile { request_id, .. } = packet {
                    guard.insert(
                        *request_id,
                        FolderAckInfo {
                            folder_name: folder_name.to_string(),
                            total_files: packets.len(),
                            is_final: idx + 1 == packets.len(),
                            created: Instant::now(),
                        },
                    );
                }
            }
        }
        let generation = active_room_snapshot(&self.shared).generation;
        let targets: Vec<(String, Arc<Mutex<StationWriter>>)> = {
            let guard = self
                .shared
                .stations
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            match machine_ids {
                Some(ids) => {
                    let mut seen = HashSet::new();
                    ids.iter()
                        .filter(|id| seen.insert((*id).clone()))
                        .filter_map(|id| {
                            guard
                                .get(id)
                                .filter(|st| st.ready && st.room_generation == generation)
                                .map(|st| (id.clone(), Arc::clone(&st.writer)))
                        })
                        .collect()
                }
                None => guard
                    .iter()
                    .filter(|(_, st)| st.ready && st.room_generation == generation)
                    .map(|(id, st)| (id.clone(), Arc::clone(&st.writer)))
                    .collect(),
            }
        };
        if targets.is_empty() {
            return Ok(0);
        }
        let outcomes = parallel_map_bounded(targets, MAX_DISPATCH_WORKERS, |(id, writer)| {
            let mut station_error = None;
            for packet in packets {
                if let Err(err) = write_teacher_packet(writer, packet) {
                    station_error = Some(err);
                    break;
                }
            }
            (id.clone(), station_error)
        });
        let mut sent_ids = Vec::new();
        let mut errors = Vec::new();
        for (id, station_error) in outcomes {
            match station_error {
                None => sent_ids.push(id),
                Some(err) => errors.push(format!("{id}: {err}")),
            }
        }
        if sent_ids.is_empty() && !errors.is_empty() {
            return Err(format!(
                "Không gửi được thư mục '{folder_name}' tới máy nào: {}",
                errors.join("; ")
            ));
        }
        let room = self.room_name();
        for machine_id in &sent_ids {
            let (machine_number, student_name) =
                station_log_identity(&self.shared, &room, machine_id);
            log_activity(
                &self.shared,
                &room,
                machine_id,
                &machine_number,
                &student_name,
                "send-folder",
                format!(
                    "Giáo viên gửi cả thư mục '{folder_name}' ({} tệp, {total_bytes} bytes) vào Desktop\\BaiTap\\{folder_name}",
                    packets.len()
                ),
            );
        }
        Ok(sent_ids.len())
    }
}
