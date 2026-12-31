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
            {
                let mut guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                for id in machine_ids {
                    if let Some(st) = guard.get_mut(id) {
                        st.internet_lock = *enabled;
                    }
                }
            }
            // Nhớ trạng thái khóa dài hạn: máy ngắt kết nối rồi vào
            // lại (kể cả giữa ca thi) không bị gieo mặc định mở khóa.
            let room_name = active_room_snapshot(shared).name;
            for id in machine_ids {
                snapshot_station_lock_state(shared, &room_name, id);
            }
        }
        TeacherPacket::SetRules {
            internet_lock,
            app_lock,
            sensitive_keywords,
            coccoc_lock,
            ..
        } => {
            {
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
            let room_name = active_room_snapshot(shared).name;
            for id in machine_ids {
                snapshot_station_lock_state(shared, &room_name, id);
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

/// Máy đang làm phần lý thuyết của ca chưa kết thúc ở phòng hiện tại.
fn theory_exam_active_set(shared: &ServerShared) -> HashSet<String> {
    let room = active_room_snapshot(shared).name;
    // Phòng chờ đang mở: mọi máy V4 của phòng đều hiện màn chọn tên
    // kiosk, kể cả máy chưa gắn tên học sinh nào, nên chiếu/khóa/
    // điểm danh phải né tất cả các máy đang kết nối của phòng.
    if shared.exam.lobby_open_in_room(&room) {
        let generation = active_room_snapshot(shared).generation;
        let guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        return guard
            .values()
            .filter(|st| st.ready && st.room_generation == generation)
            .map(|st| st.machine_id.clone())
            .collect();
    }
    shared
        .exam
        .theory_exam_active_machines(&room)
        .into_iter()
        .collect()
}

/// Đích phải bỏ qua lặng lẽ cho hai loại gói nhạy cảm với trạng thái
/// đang chạy trên máy học sinh:
///
/// - `SetStreamMode` (cả HD lẫn thumb từ hover/modal Điều khiển HD):
///   máy nguồn "Chiếu bài bạn" đang phát ở thông số chiếu riêng
///   (kích thước/nhịp/chất lượng của phiên chiếu); đổi sang thông số
///   HD 1280x720/700ms hay tụt về thumb 480x270/2500ms đều làm hỏng
///   hình cả lớp đang xem. Chỉ đường chiếu nội bộ mới được đổi thông
///   số của máy nguồn (nó ghi trực tiếp, không qua dispatch này).
/// - `RequestCheckIn`: cửa sổ điểm danh chiếm tiêu điểm kiosk thi lý
///   thuyết và ghi vi phạm chuyển cửa sổ oan. Đích chỉ định rõ ràng
///   bị chặn hẳn ở `ensure_packet_allowed`; đường cả lớp tới đây thì
///   bỏ qua máy đang thi (số máy bỏ qua do `send_checkin` báo).
fn packet_target_skipped(
    shared: &ServerShared,
    packet: &TeacherPacket,
    machine_id: &str,
    exam_active: &HashSet<String>,
) -> bool {
    match packet {
        TeacherPacket::SetStreamMode { .. } => shared.broadcast.is_exhibit_source(machine_id),
        TeacherPacket::RequestCheckIn { .. } => exam_active.contains(machine_id),
        _ => false,
    }
}

fn dispatch_ready_targets(
    shared: &ServerShared,
    targets: Vec<(String, Arc<Mutex<StationWriter>>, u32)>,
    packet: &TeacherPacket,
) -> Result<usize, String> {
    let exam_active = if matches!(packet, TeacherPacket::RequestCheckIn { .. }) {
        theory_exam_active_set(shared)
    } else {
        HashSet::new()
    };
    let targets: Vec<_> = targets
        .into_iter()
        .filter(|(id, _, _)| !packet_target_skipped(shared, packet, id, &exam_active))
        .collect();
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

/// Nạp trạng thái khóa cuối cùng đã lưu đúng một lần; các lần sau map
/// trong bộ nhớ là nguồn sự thật (cùng cách nạp lười của lease).
fn ensure_station_lock_states_loaded(shared: &ServerShared) {
    if shared
        .station_lock_states_loaded
        .swap(true, Ordering::SeqCst)
    {
        return;
    }
    let path = shared.data_dir.join("station_lock_states.tsv");
    let Ok(text) = fs::read_to_string(&path) else {
        return;
    };
    let mut guard = shared
        .station_lock_states
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() != 7 || f[0].is_empty() || f[1].is_empty() {
            continue;
        }
        let bit = |s: &str| s == "1";
        guard
            .entry((f[0].to_string(), f[1].to_string()))
            .or_insert(StationLockState {
                internet: bit(f[2]),
                usb: bit(f[3]),
                app: bit(f[4]),
                sensitive_keywords: bit(f[5]),
                coccoc: bit(f[6]),
            });
    }
}

fn persist_station_lock_states(shared: &ServerShared) {
    ensure_station_lock_states_loaded(shared);
    // Giữ khóa map suốt lúc ghi file tạm + đổi tên, như lease: hai
    // máy đổi khóa đồng thời không ghi đè file tạm của nhau.
    let guard = shared
        .station_lock_states
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    let text = guard
        .iter()
        .map(|((room, machine), state)| {
            format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                clean(room),
                clean(machine),
                u8::from(state.internet),
                u8::from(state.usb),
                u8::from(state.app),
                u8::from(state.sensitive_keywords),
                u8::from(state.coccoc),
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let path = shared.data_dir.join("station_lock_states.tsv");
    let tmp = shared.data_dir.join("station_lock_states.tmp");
    if fs::write(&tmp, text).is_ok() {
        let _ = fs::rename(&tmp, &path).or_else(|_| {
            let _ = fs::remove_file(&path);
            fs::rename(&tmp, &path)
        });
    }
}

/// Trạng thái khóa cuối cùng đã nhớ của một máy, `None` khi máy giáo
/// viên chưa từng biết máy này (không tự bịa mặc định thành trạng
/// thái trước ca).
pub(super) fn remembered_station_lock_state(
    shared: &ServerShared,
    room_name: &str,
    machine_id: &str,
) -> Option<StationLockState> {
    ensure_station_lock_states_loaded(shared);
    shared
        .station_lock_states
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(room_name.to_string(), machine_id.to_string()))
        .copied()
}

/// Ghi nhớ trạng thái khóa của một máy (chỉ ghi đĩa khi thật sự đổi,
/// để gói dò sẵn sàng lặp lại không ghi file liên tục).
pub(super) fn remember_station_lock_state(
    shared: &ServerShared,
    room_name: &str,
    machine_id: &str,
    state: StationLockState,
) {
    ensure_station_lock_states_loaded(shared);
    let changed = {
        let mut guard = shared
            .station_lock_states
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let key = (room_name.to_string(), machine_id.to_string());
        if guard.get(&key) == Some(&state) {
            false
        } else {
            guard.insert(key, state);
            true
        }
    };
    if changed {
        persist_station_lock_states(shared);
    }
}

/// Chụp trạng thái khóa hiện tại của station đang kết nối vào bộ nhớ
/// dài hạn. Gọi sau mọi đường đổi khóa (lệnh giáo viên đã gửi, agent
/// báo USB/dò sẵn sàng, ngắt kết nối) để lần kết nối lại gieo đúng
/// trạng thái agent đang giữ thay vì mặc định.
pub(super) fn snapshot_station_lock_state(
    shared: &ServerShared,
    room_name: &str,
    machine_id: &str,
) {
    let state = {
        let guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        guard.get(machine_id).map(|st| StationLockState {
            internet: st.internet_lock,
            usb: st.usb_locked,
            app: st.app_lock,
            sensitive_keywords: st.sensitive_keywords,
            coccoc: st.coccoc_lock,
        })
    };
    if let Some(state) = state {
        remember_station_lock_state(shared, room_name, machine_id, state);
    }
}

/// Xóa máy khỏi phòng (thu hồi): quên trạng thái khóa đã nhớ, máy cài
/// lại là agent mới với mặc định, không gieo khóa của bản cài cũ.
pub(super) fn forget_station_lock_state(shared: &ServerShared, room_name: &str, machine_id: &str) {
    ensure_station_lock_states_loaded(shared);
    let removed = shared
        .station_lock_states
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&(room_name.to_string(), machine_id.to_string()))
        .is_some();
    if removed {
        persist_station_lock_states(shared);
    }
}

/// Nạp lease khóa kiểm tra đã lưu (máy giáo viên khởi động lại giữa
/// ca) đúng một lần; các lần sau map trong bộ nhớ là nguồn sự thật.
/// Định dạng mới 9 cột: `phòng, máy, session, 6 bit khóa`. File cũ
/// 8 cột thiếu phòng (`máy, session, 6 bit`) vẫn đọc được: dòng cũ
/// được gán phòng hiện tại lúc nạp (lan_server nạp ngay khi khởi
/// động, trước mọi lần chuyển phòng) nên lease không mất và không
/// lẫn sang phòng khác; lần ghi tiếp theo ghi lại theo định dạng mới.
pub(super) fn ensure_exam_lock_leases_loaded(shared: &ServerShared) {
    if shared.exam_lock_leases_loaded.swap(true, Ordering::SeqCst) {
        return;
    }
    let path = shared.data_dir.join("exam_lock_leases.tsv");
    let Ok(text) = fs::read_to_string(&path) else {
        return;
    };
    let mut guard = shared
        .exam_lock_leases
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let current_room = active_room_snapshot(shared).name;
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        // (phòng, máy, cột session): file mới có phòng ở cột đầu,
        // file cũ thiếu phòng thì gán phòng hiện tại.
        let (room, machine, at) = match f.len() {
            9 if !f[0].is_empty() && !f[1].is_empty() => (f[0].to_string(), f[1].to_string(), 2),
            8 if !f[0].is_empty() => (current_room.clone(), f[0].to_string(), 1),
            _ => continue,
        };
        let bit = |s: &str| s == "1";
        guard.entry((room, machine)).or_insert(ExamLockLease {
            session_id: f[at].to_string(),
            pre_internet: bit(f[at + 1]),
            pre_usb: bit(f[at + 2]),
            pre_app: bit(f[at + 3]),
            applied_internet: bit(f[at + 4]),
            applied_usb: bit(f[at + 5]),
            applied_app: bit(f[at + 6]),
        });
    }
}

fn persist_exam_lock_leases(shared: &ServerShared) {
    ensure_exam_lock_leases_loaded(shared);
    // Giữ khóa map suốt lúc ghi file tạm + đổi tên để hai máy hoàn
    // nguyên đồng thời không ghi đè file tạm của nhau.
    let _guard = shared
        .exam_lock_leases
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let text = {
        let guard = &_guard;
        guard
            .iter()
            .map(|((room, machine), lease)| {
                let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
                format!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    clean(room),
                    clean(machine),
                    clean(&lease.session_id),
                    u8::from(lease.pre_internet),
                    u8::from(lease.pre_usb),
                    u8::from(lease.pre_app),
                    u8::from(lease.applied_internet),
                    u8::from(lease.applied_usb),
                    u8::from(lease.applied_app),
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let path = shared.data_dir.join("exam_lock_leases.tsv");
    let tmp = shared.data_dir.join("exam_lock_leases.tmp");
    if fs::write(&tmp, text).is_ok() {
        let _ = fs::rename(&tmp, &path).or_else(|_| {
            let _ = fs::remove_file(&path);
            fs::rename(&tmp, &path)
        });
    }
}

/// Chụp (hoặc mở rộng) lease khóa của một máy TRƯỚC khi gửi bất kỳ
/// lệnh khóa nào của ca thi tới máy đó. Máy đang ngoại tuyến lúc bắt
/// đầu ca thì chụp từ trạng thái khóa cuối cùng đã nhớ (khóa giáo
/// viên đặt tay trước ca, agent vẫn đang giữ qua ngắt kết nối) — chụp
/// lúc máy kết nối lại bằng station vừa tạo với mặc định sẽ mở oan
/// khóa tay khi kết thúc ca. Máy chưa từng được biết và chưa có lease
/// thì chưa chụp (chưa biết trạng thái trước ca; chụp lúc máy kết nối
/// lại, trước khi đồng bộ khóa ca thi xuống, từ station đã gieo trạng
/// thái đã nhớ). Lease đã có thì `capture_or_extend` giữ nguyên trạng
/// thái trước ca sớm nhất, kết nối lại không ghi đè. Trả `true` khi đã
/// có lease cho máy.
pub(super) fn capture_exam_lock_lease(
    shared: &ServerShared,
    room_name: &str,
    machine_id: &str,
    session_id: &str,
    applied: (bool, bool, bool),
) -> bool {
    ensure_exam_lock_leases_loaded(shared);
    // Trạng thái trước ca chỉ lấy từ station khi máy đang kết nối ở
    // đúng phòng của ca; máy phòng khác trùng mã không được chụp
    // thành trạng thái trước ca của phòng này. Máy ngoại tuyến thì
    // lấy trạng thái đã nhớ của đúng (phòng, máy).
    let active = active_room_snapshot(shared);
    let pre = if active.name == room_name {
        let guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get(machine_id)
            .filter(|st| st.room_generation == active.generation)
            .map(|st| (st.internet_lock, st.usb_locked, st.app_lock))
    } else {
        None
    }
    .or_else(|| {
        remembered_station_lock_state(shared, room_name, machine_id)
            .map(|state| (state.internet, state.usb, state.app))
    });
    let key = (room_name.to_string(), machine_id.to_string());
    let mut guard = shared
        .exam_lock_leases
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let existing = guard.get(&key).cloned();
    if existing.is_none() && pre.is_none() {
        return false;
    }
    let lease = ExamLockLease::capture_or_extend(
        existing,
        session_id,
        pre.unwrap_or((false, false, true)),
        applied,
    );
    guard.insert(key, lease);
    drop(guard);
    persist_exam_lock_leases(shared);
    true
}

pub(super) fn exam_lock_lease(
    shared: &ServerShared,
    room_name: &str,
    machine_id: &str,
) -> Option<ExamLockLease> {
    ensure_exam_lock_leases_loaded(shared);
    shared
        .exam_lock_leases
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(room_name.to_string(), machine_id.to_string()))
        .cloned()
}

/// Gửi lệnh khóa của ca thi xuống một máy và đồng bộ trạng thái trên
/// giao diện giáo viên theo đúng lệnh đã gửi (agent không tự khóa/mở
/// ngoài lệnh giáo viên nên hai phía không lệch). Chỉ gửi phần ca thi
/// áp dụng; quy tắc còn lại giữ nguyên trạng thái station đang có.
pub(super) fn apply_exam_locks_to_machine(
    shared: &ServerShared,
    room_name: &str,
    machine_id: &str,
    applied: (bool, bool, bool),
    request_id: u64,
) -> bool {
    // Khóa ca thi chỉ áp cho máy ở đúng phòng của ca: đang phục vụ
    // phòng khác thì máy trùng mã ở phòng đó không bị khóa theo ca này.
    if active_room_snapshot(shared).name != room_name {
        return false;
    }
    let station = {
        let generation = active_room_snapshot(shared).generation;
        let guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get(machine_id)
            .filter(|st| st.ready && st.room_generation == generation)
            .map(|st| {
                (
                    Arc::clone(&st.writer),
                    st.internet_lock,
                    st.app_lock,
                    st.sensitive_keywords,
                    st.coccoc_lock,
                )
            })
    };
    let Some((writer, internet, app, sensitive, coccoc)) = station else {
        return false;
    };
    let mut ok = true;
    if applied.0 || applied.2 {
        let packet = TeacherPacket::SetRules {
            request_id,
            internet_lock: applied.0 || internet,
            app_lock: applied.2 || app,
            sensitive_keywords: sensitive,
            coccoc_lock: coccoc,
        };
        if write_teacher_packet(&writer, &packet).is_ok() {
            apply_sent_packet_side_effects(shared, &[machine_id.to_string()], &packet);
        } else {
            ok = false;
        }
    }
    if applied.1 {
        let packet = TeacherPacket::SetUsbLock {
            request_id,
            locked: true,
        };
        if write_teacher_packet(&writer, &packet).is_err() {
            ok = false;
        }
        // Trạng thái USB trên giao diện chỉ cập nhật khi agent báo
        // UsbLockStatus đã kiểm chứng về, không tự đoán tại đây.
    }
    ok
}

/// Giáo viên gửi lệnh hoàn nguyên lease cho một máy: chỉ phần ca thi
/// đã áp dụng mới được đưa về trạng thái trước ca, bằng chính lệnh
/// SetRules/SetUsbLock để giao diện giáo viên và agent cùng một trạng
/// thái. Máy ngoại tuyến hoặc gửi lỗi thì giữ lease để hoàn nguyên
/// khi máy kết nối lại. Trả `true` khi không còn lease chờ hoàn nguyên.
pub(super) fn restore_exam_lock_lease(
    shared: &ServerShared,
    room_name: &str,
    machine_id: &str,
    request_id: u64,
) -> bool {
    let key = (room_name.to_string(), machine_id.to_string());
    let Some(lease) = exam_lock_lease(shared, room_name, machine_id) else {
        return true;
    };
    let (internet, usb, app) = lease.restore_plan();
    if internet.is_none() && usb.is_none() && app.is_none() {
        shared
            .exam_lock_leases
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&key);
        persist_exam_lock_leases(shared);
        return true;
    }
    // Đang phục vụ phòng khác: giữ nguyên lease của phòng này, không
    // hoàn nguyên lên máy trùng mã ở phòng đang phục vụ. Lease được
    // hoàn nguyên khi quay lại đúng phòng và máy kết nối lại.
    if active_room_snapshot(shared).name != room_name {
        return false;
    }
    let station = {
        let generation = active_room_snapshot(shared).generation;
        let guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get(machine_id)
            .filter(|st| st.ready && st.room_generation == generation)
            .map(|st| {
                (
                    Arc::clone(&st.writer),
                    st.internet_lock,
                    st.app_lock,
                    st.sensitive_keywords,
                    st.coccoc_lock,
                )
            })
    };
    let Some((writer, cur_internet, cur_app, sensitive, coccoc)) = station else {
        return false;
    };
    let mut ok = true;
    if internet.is_some() || app.is_some() {
        let packet = TeacherPacket::SetRules {
            request_id,
            internet_lock: internet.unwrap_or(cur_internet),
            app_lock: app.unwrap_or(cur_app),
            sensitive_keywords: sensitive,
            coccoc_lock: coccoc,
        };
        if write_teacher_packet(&writer, &packet).is_ok() {
            apply_sent_packet_side_effects(shared, &[machine_id.to_string()], &packet);
        } else {
            ok = false;
        }
    }
    if let Some(locked) = usb {
        let packet = TeacherPacket::SetUsbLock { request_id, locked };
        if write_teacher_packet(&writer, &packet).is_err() {
            ok = false;
        }
    }
    if ok {
        shared
            .exam_lock_leases
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&key);
        persist_exam_lock_leases(shared);
    }
    ok
}

/// Máy kết nối lại mà còn lease của một ca đã kết thúc (hoặc ca của
/// phòng khác đang chạy) thì hoàn nguyên lease của đúng (phòng, máy)
/// này ngay, kể cả khi ca hiện tại không còn là ca đã tạo lease
/// (giáo viên đã phát ca mới ở phòng khác sau khi ca cũ kết thúc).
/// Ca chưa kết thúc của chính phòng này thì không hoàn nguyên: phần
/// đồng bộ khóa ca thi xử lí.
pub(super) fn restore_stale_exam_lock_lease(
    shared: &ServerShared,
    room_name: &str,
    machine_id: &str,
) {
    // Chưa có ca nào thì giữ lease: lease có thể vừa được chụp cho ca
    // sắp bắt đầu, hoàn nguyên ngay khi máy kết nối lại sẽ xóa mất
    // trạng thái trước ca. Chỉ hoàn nguyên khi ca hiện tại đã kết
    // thúc hoặc thuộc phòng khác (ca tạo lease chắc chắn đã xong).
    if shared.exam.session_room_name().is_none() {
        return;
    }
    if shared.exam.has_unfinished_session() && shared.exam.session_matches_room(room_name) {
        return;
    }
    restore_exam_lock_lease(shared, room_name, machine_id, 0);
}

/// Phát lệnh thu bài hết giờ nếu cờ chờ phát đang bật. Đây là đường
/// phát lệnh chính khi hết giờ, chạy từ luồng nền phía máy giáo viên
/// nên không phụ thuộc panel Kiểm tra có đang mở/poll trạng thái hay
/// không, và không mất lệnh khi hết giờ bị kích hoạt bởi nộp bài đúng
/// giây hết giờ hay một đường đọc trạng thái khác.
///
/// Trả `None` khi không có đợt nào chờ phát (hoặc ca thuộc phòng
/// khác phòng đang phục vụ — giữ cờ, không phát cho máy trùng mã ở
/// phòng này), `Some(true)` khi đã phát thành công tới mọi máy đang
/// kết nối cần thu (cờ đã xóa, không phát trùng), `Some(false)` khi
/// có máy đang kết nối gửi lỗi (giữ cờ để thử lại). Máy ngoại tuyến
/// hoặc bản cũ không hỗ trợ kiểm tra không tính là lỗi: máy ngoại
/// tuyến vẫn giữ `collect_requested` và được thu khi kết nối lại.
pub(super) fn broadcast_expire_collect_if_pending(shared: &ServerShared) -> Option<bool> {
    let room = active_room_snapshot(shared);
    if !shared.exam.session_matches_room(&room.name) {
        return None;
    }
    if !shared.exam.claim_expire_broadcast() {
        return None;
    }
    let targets = shared.exam.expire_collect_targets(&room.name);
    let mut success = true;
    for (machine_id, session_id, theory, practical) in targets {
        // Giáo viên vừa gia hạn/mở lại/kết thúc ca trong lúc phát:
        // đợt thu hết giờ không còn hiệu lực, dừng phát ngay.
        if shared.exam.session_state().as_deref() != Some("expired") {
            break;
        }
        let station = {
            let guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .get(&machine_id)
                .filter(|st| st.ready && st.room_generation == room.generation)
                .map(|st| (Arc::clone(&st.writer), st.agent_capabilities))
        };
        let Some((writer, capabilities)) = station else {
            continue; // ngoại tuyến: thu khi kết nối lại
        };
        if practical
            && capabilities & qlpm_common::wire::AGENT_CAP_EXAM_V3 != 0
            && shared
                .exam
                .claim_expire_collect(&session_id, &machine_id, "practical")
        {
            let packet = TeacherPacket::ExamPracticalControl {
                request_id: 0,
                session_id: session_id.clone(),
                action: 1,
                remaining_secs: 0,
                message: "Hết giờ, thu cả phần thực hành. Em lưu file và đóng Word/Excel/PowerPoint/LibreOffice ngay nhé.".to_string(),
                payload: String::new(),
            };
            if write_teacher_packet(&writer, &packet).is_err() {
                shared
                    .exam
                    .release_expire_collect(&session_id, &machine_id, "practical");
                success = false;
            }
        }
        if theory
            && capabilities & qlpm_common::wire::AGENT_CAP_EXAM != 0
            && shared
                .exam
                .claim_expire_collect(&session_id, &machine_id, "theory")
        {
            let packet = TeacherPacket::ExamControl {
                request_id: 0,
                session_id: session_id.clone(),
                action: 2,
                remaining_secs: 0,
                message: "Hết giờ, bài đã được thu tự động.".to_string(),
            };
            if write_teacher_packet(&writer, &packet).is_err() {
                shared
                    .exam
                    .release_expire_collect(&session_id, &machine_id, "theory");
                success = false;
            }
        }
    }
    shared.exam.finish_expire_broadcast(success);
    Some(success)
}

/// Luồng nền phía máy giáo viên: định kỳ kiểm tra ca thi hết giờ và
/// phát lệnh thu bài, độc lập hoàn toàn với giao diện/panel Kiểm tra
/// (đóng panel, tắt poll trạng thái vẫn thu bài đúng giờ). Phát lỗi
/// thì chờ lâu hơn rồi thử lại theo cờ chờ phát, không phát trùng vô
/// hạn vì phát thành công là xóa cờ.
pub(super) fn run_exam_expire_watchdog(shared: Arc<ServerShared>) {
    while !shared.shutdown.load(Ordering::SeqCst) {
        let wait = match broadcast_expire_collect_if_pending(&shared) {
            Some(false) => Duration::from_secs(5),
            _ => Duration::from_millis(500),
        };
        // Ngủ theo lát nhỏ để tắt máy giáo viên không chờ hết chu kỳ.
        let mut slept = Duration::ZERO;
        while slept < wait && !shared.shutdown.load(Ordering::SeqCst) {
            let step = Duration::from_millis(100).min(wait - slept);
            thread::sleep(step);
            slept += step;
        }
    }
}

/// Chặn lệnh chiếm màn hình (chiếu/khóa màn hình) tới máy đang làm
/// phần lý thuyết của ca kiểm tra chưa kết thúc ở phòng hiện tại:
/// lớp phủ chiếu/khóa chiếm tiêu điểm cửa sổ làm bài, ghi vi phạm
/// chuyển cửa sổ oan cho học sinh và tranh topmost với kiosk thi.
/// `targets = None` nghĩa là cả phòng. Máy ngoài ca/đã nộp không bị
/// chặn, nên chiếu/khóa cho máy còn lại vẫn làm được.
pub(super) fn ensure_no_theory_exam_conflict(
    shared: &Arc<ServerShared>,
    targets: Option<&[String]>,
    action: &str,
) -> Result<(), String> {
    let room = active_room_snapshot(shared).name;
    let active: Vec<String> = theory_exam_active_set(shared).into_iter().collect();
    if active.is_empty() {
        return Ok(());
    }
    let hit = match targets {
        None => true,
        Some(list) => list.iter().any(|id| active.contains(id)),
    };
    if !hit {
        return Ok(());
    }
    Err(format!(
        "Chưa {action} được: đang có ca kiểm tra lý thuyết chưa kết thúc ở phòng '{room}' và học sinh chưa nộp bài. {action_cap} giữa giờ sẽ chiếm màn hình làm bài và ghi vi phạm chuyển cửa sổ oan. Thầy thu/kết thúc ca kiểm tra xong rồi mới {action}, hoặc chỉ chọn máy không thuộc ca thi.",
        action_cap = {
            let mut chars = action.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        },
    ))
}

fn ensure_packet_allowed(
    shared: &Arc<ServerShared>,
    targets: Option<&[String]>,
    packet: &TeacherPacket,
) -> Result<(), String> {
    if matches!(packet, TeacherPacket::SetScreenLock { locked: true, .. }) {
        ensure_no_theory_exam_conflict(shared, targets, "khóa màn hình")?;
    }
    // Điểm danh đích chỉ định: chặn hẳn (không gửi một phần rồi báo
    // thành công) khi trong danh sách có máy đang thi lý thuyết, để
    // giáo viên biết phải hoãn tới sau ca thi. Đích cả lớp
    // (`targets = None`) không chặn: `send_checkin` bỏ qua máy đang
    // thi và báo số máy bỏ qua, máy còn lại vẫn điểm danh được.
    if matches!(packet, TeacherPacket::RequestCheckIn { .. }) {
        if let Some(list) = targets {
            let exam_active = theory_exam_active_set(shared);
            let hit: Vec<&String> = list.iter().filter(|id| exam_active.contains(*id)).collect();
            if !hit.is_empty() {
                return Err(format!(
                    "Chưa gửi điểm danh được: máy {} đang làm bài kiểm tra lý thuyết chưa nộp. Cửa sổ điểm danh giữa giờ sẽ chiếm màn hình làm bài và ghi vi phạm chuyển cửa sổ oan. Thầy hoãn điểm danh tới sau ca thi, hoặc chỉ chọn máy không thuộc ca thi (gửi cả lớp thì máy đang thi tự được bỏ qua).",
                    hit.iter()
                        .map(|id| id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }
    }
    Ok(())
}

/// Thông tin máy cho payload phòng chờ (số máy + tên điểm danh gợi ý
/// + khả năng V4), chụp từ các máy đang kết nối sẵn sàng của phòng.
pub(super) fn lobby_station_infos(shared: &Arc<ServerShared>) -> Vec<crate::exam::StationInfo> {
    let generation = active_room_snapshot(shared).generation;
    let guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .values()
        .filter(|st| st.ready && st.room_generation == generation)
        .map(|st| {
            let snap = st.snapshot();
            crate::exam::StationInfo {
                machine_id: snap.machine_id,
                online: true,
                exam_cap: snap.exam_supported,
                exam_v2_cap: snap.exam_v2_supported,
                exam_v3_cap: snap.exam_v3_supported,
                exam_v4_cap: snap.exam_v4_supported,
                machine_number: snap.machine_number,
                // Chỉ tên điểm danh "Họ tên (Lớp)" mới gợi ý; tên tài
                // khoản Windows ban đầu không phải họ tên học sinh.
                checkin_name: if snap.student_name.contains('(') {
                    snap.student_name
                } else {
                    String::new()
                },
                version: snap.agent_version,
                locked: snap.locked,
                internet_lock: snap.internet_lock,
                usb_locked: snap.usb_locked,
                usb_lock_error: snap.usb_lock_error,
                active_app: snap.active_app,
                window_title: snap.window_title,
                user_name: snap.user_name,
                hostname: snap.hostname,
                last_seen_unix: snap.last_seen_unix,
            }
        })
        .collect()
}

/// Gửi trạng thái phòng chờ mới nhất tới một máy V4 (kết nối lại,
/// vừa điểm danh xong, vừa bị mở khóa/chuyển máy). Trả true khi gửi
/// được; phòng chờ chưa mở/máy bản cũ thì không gửi gì (gói lạ làm
/// agent cũ ngắt phiên).
pub(super) fn send_exam_lobby_to_machine(
    shared: &Arc<ServerShared>,
    room_name: &str,
    machine_id: &str,
    action: u8,
    message: &str,
) -> bool {
    let infos = lobby_station_infos(shared);
    let Some(info) = infos.iter().find(|st| st.machine_id == machine_id) else {
        return false;
    };
    if !info.exam_v4_cap {
        return false;
    }
    let Some((session_id, true)) = shared.exam.lobby_state() else {
        return false;
    };
    let Some(payload) = shared.exam.lobby_payload_for(room_name, machine_id, &infos) else {
        return false;
    };
    let writer = {
        let generation = active_room_snapshot(shared).generation;
        let guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get(machine_id)
            .filter(|st| st.ready && st.room_generation == generation)
            .map(|st| Arc::clone(&st.writer))
    };
    let Some(writer) = writer else {
        return false;
    };
    let packet = TeacherPacket::ExamLobby {
        request_id: 0,
        session_id,
        action,
        payload,
        message: message.to_string(),
    };
    write_teacher_packet(&writer, &packet).is_ok()
}

/// Phát trạng thái phòng chờ tới mọi máy V4 đang kết nối của phòng
/// (mở phòng chờ, sau mỗi lượt chọn tên/gán/chuyển/mở khóa/vắng để
/// tên đã khóa hiện mờ ngay trên mọi máy). Trả (số máy nhận, máy
/// online bản cũ chưa hỗ trợ phòng chờ).
pub(super) fn broadcast_exam_lobby(
    shared: &Arc<ServerShared>,
    room_name: &str,
    action: u8,
    message: &str,
) -> (usize, Vec<String>) {
    broadcast_exam_lobby_except(shared, room_name, action, message, None)
}

/// Như `broadcast_exam_lobby` nhưng bỏ qua một máy đã nhận gói riêng
/// (máy vừa chọn tên nhận xác nhận/từ chối kèm thông báo, bản phát
/// chung không ghi đè mất thông báo đó).
pub(super) fn broadcast_exam_lobby_except(
    shared: &Arc<ServerShared>,
    room_name: &str,
    action: u8,
    message: &str,
    except_machine: Option<&str>,
) -> (usize, Vec<String>) {
    let infos = lobby_station_infos(shared);
    let unsupported: Vec<String> = infos
        .iter()
        .filter(|st| !st.exam_v4_cap)
        .map(|st| st.machine_id.clone())
        .collect();
    let mut sent = 0usize;
    for info in infos
        .iter()
        .filter(|st| st.exam_v4_cap && Some(st.machine_id.as_str()) != except_machine)
    {
        if send_exam_lobby_to_machine(shared, room_name, &info.machine_id, action, message) {
            sent += 1;
        }
    }
    (sent, unsupported)
}

impl TeacherServerHandle {
    /// Chụp lease khóa trước ca cho các máy (gọi trước mọi lệnh khóa
    /// của ca). `applied` = (Internet, USB, ứng dụng) ca thi sẽ khóa.
    pub fn capture_exam_lock_leases(
        &self,
        machine_ids: &[String],
        session_id: &str,
        applied: (bool, bool, bool),
    ) {
        let room = self.room_name();
        self.capture_exam_lock_leases_in_room(&room, machine_ids, session_id, applied);
    }

    /// Chụp lease cho các máy của đúng phòng `room_name` (phòng của ca).
    pub fn capture_exam_lock_leases_in_room(
        &self,
        room_name: &str,
        machine_ids: &[String],
        session_id: &str,
        applied: (bool, bool, bool),
    ) {
        for machine_id in machine_ids {
            capture_exam_lock_lease(&self.shared, room_name, machine_id, session_id, applied);
        }
    }

    /// Gửi lệnh khóa ca thi + đồng bộ giao diện cho các máy.
    pub fn apply_exam_locks(
        &self,
        machine_ids: &[String],
        applied: (bool, bool, bool),
        next_req_id: &AtomicU64,
    ) {
        let room = self.room_name();
        self.apply_exam_locks_in_room(&room, machine_ids, applied, next_req_id);
    }

    /// Gửi lệnh khóa ca thi cho các máy của đúng phòng `room_name`;
    /// đang phục vụ phòng khác thì không gửi gì.
    pub fn apply_exam_locks_in_room(
        &self,
        room_name: &str,
        machine_ids: &[String],
        applied: (bool, bool, bool),
        next_req_id: &AtomicU64,
    ) {
        for machine_id in machine_ids {
            apply_exam_locks_to_machine(
                &self.shared,
                room_name,
                machine_id,
                applied,
                next_req_id.fetch_add(1, Ordering::SeqCst),
            );
        }
    }

    /// Giáo viên hoàn nguyên lease khóa cho các máy khi ca kết thúc
    /// (kể cả ca lý thuyết không thực hành). Máy ngoại tuyến giữ lease
    /// và được hoàn nguyên khi kết nối lại.
    pub fn restore_exam_lock_leases(&self, machine_ids: &[String], next_req_id: &AtomicU64) {
        let room = self.room_name();
        self.restore_exam_lock_leases_in_room(&room, machine_ids, next_req_id);
    }

    /// Hoàn nguyên lease của đúng phòng `room_name`; đang phục vụ
    /// phòng khác thì giữ lease, không chạm máy trùng mã ở phòng đó.
    pub fn restore_exam_lock_leases_in_room(
        &self,
        room_name: &str,
        machine_ids: &[String],
        next_req_id: &AtomicU64,
    ) {
        for machine_id in machine_ids {
            restore_exam_lock_lease(
                &self.shared,
                room_name,
                machine_id,
                next_req_id.fetch_add(1, Ordering::SeqCst),
            );
        }
    }

    /// Phát trạng thái phòng chờ tới mọi máy V4 của phòng đang phục
    /// vụ. Trả (số máy nhận, máy online bản cũ chưa hỗ trợ phòng chờ
    /// để giao diện báo thầy cập nhật/gán + xác nhận thay).
    pub fn broadcast_exam_lobby(&self, action: u8, message: &str) -> (usize, Vec<String>) {
        broadcast_exam_lobby(&self.shared, &self.room_name(), action, message)
    }

    /// Phát trạng thái phòng chờ trừ một máy đã nhận gói riêng kèm
    /// thông báo (mở khóa chọn nhầm).
    pub fn broadcast_exam_lobby_except(
        &self,
        action: u8,
        message: &str,
        except_machine: Option<&str>,
    ) -> (usize, Vec<String>) {
        broadcast_exam_lobby_except(
            &self.shared,
            &self.room_name(),
            action,
            message,
            except_machine,
        )
    }

    /// Đóng màn hình phòng chờ trên mọi máy V4 (sau khi manager đã
    /// đóng phòng chờ nên payload không còn; gửi gói đóng theo mã ca).
    pub fn close_exam_lobby_screens(&self, session_id: &str) -> usize {
        let infos = lobby_station_infos(&self.shared);
        let mut sent = 0usize;
        for info in infos.iter().filter(|st| st.exam_v4_cap) {
            let packet = TeacherPacket::ExamLobby {
                request_id: 0,
                session_id: session_id.to_string(),
                action: qlpm_common::wire::EXAM_LOBBY_CLOSE,
                payload: String::new(),
                message: "Giáo viên đã đóng phòng chờ.".to_string(),
            };
            if self.send_to_station(&info.machine_id, &packet).is_ok() {
                sent += 1;
            }
        }
        sent
    }

    pub fn send_to_station(&self, machine_id: &str, packet: &TeacherPacket) -> Result<(), String> {
        ensure_packet_allowed(&self.shared, Some(&[machine_id.to_string()]), packet)?;
        // Máy nguồn Chiếu bài bạn giữ nguyên thông số chiếu: bỏ qua
        // SetStreamMode lặng lẽ như đường cả lớp/danh sách.
        if matches!(packet, TeacherPacket::SetStreamMode { .. })
            && self.shared.broadcast.is_exhibit_source(machine_id)
        {
            return Ok(());
        }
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
        if matches!(packet, TeacherPacket::ExamLobby { .. })
            && agent_capabilities & qlpm_common::wire::AGENT_CAP_EXAM_V4 == 0
        {
            return Err(format!(
                "Máy {machine_id} còn bản cũ chưa hỗ trợ phòng chờ, cần cập nhật máy học sinh."
            ));
        }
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
        ensure_packet_allowed(&self.shared, Some(machine_ids), packet)?;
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

    /// Gửi yêu cầu điểm danh. Trả `(số máy đã gửi, máy đang thi lý
    /// thuyết bị bỏ qua)`.
    ///
    /// - Đích chỉ định (`Some`): có máy đang thi trong danh sách thì
    ///   chặn hẳn, không gửi máy nào (`ensure_packet_allowed`), để
    ///   giáo viên hoãn điểm danh thay vì tưởng đã gửi đủ.
    /// - Đích cả lớp (`None`): máy đang thi lý thuyết được bỏ qua,
    ///   máy còn lại vẫn nhận điểm danh; danh sách bỏ qua trả về để
    ///   giao diện báo rõ số máy (và không đánh dấu chờ điểm danh
    ///   nhầm lên các máy đó). Chỉ tính máy đang kết nối sẵn sàng:
    ///   máy thi đang ngoại tuyến vốn không nhận được lệnh cả lớp.
    pub fn send_checkin(
        &self,
        machine_ids: Option<&[String]>,
        packet: &TeacherPacket,
    ) -> Result<(usize, Vec<String>), String> {
        if !matches!(packet, TeacherPacket::RequestCheckIn { .. }) {
            return Err("send_checkin chỉ nhận gói RequestCheckIn".to_string());
        }
        ensure_packet_allowed(&self.shared, machine_ids, packet)?;
        let generation = active_room_snapshot(&self.shared).generation;
        let (targets, missing, skipped): (
            Vec<(String, Arc<Mutex<StationWriter>>, u32)>,
            Vec<String>,
            Vec<String>,
        ) = {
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
                    (ready, missing, Vec::new())
                }
                None => {
                    let exam_active = theory_exam_active_set(&self.shared);
                    let mut ready = Vec::new();
                    let mut skipped = Vec::new();
                    for st in guard
                        .values()
                        .filter(|st| st.ready && st.room_generation == generation)
                    {
                        if exam_active.contains(&st.machine_id) {
                            skipped.push(st.machine_id.clone());
                        } else {
                            ready.push((
                                st.machine_id.clone(),
                                Arc::clone(&st.writer),
                                st.agent_capabilities,
                            ));
                        }
                    }
                    skipped.sort();
                    (ready, Vec::new(), skipped)
                }
            }
        };
        if targets.is_empty() {
            return if !missing.is_empty() {
                Err(format!(
                    "Máy trạm '{}' không đang kết nối",
                    missing.join(", ")
                ))
            } else {
                Ok((0, skipped))
            };
        }
        let sent = dispatch_ready_targets(&self.shared, targets, packet)?;
        Ok((sent, skipped))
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
        ensure_packet_allowed(&self.shared, None, packet)?;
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
