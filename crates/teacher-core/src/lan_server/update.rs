//! Cập nhật máy học sinh từ máy giáo viên: phát MayTram.exe cạnh máy
//! giáo viên theo đợt 5 máy, chặn khi đang chiếu/thu bài, máy ngoại
//! tuyến vào hàng chờ bền vững và tự cập nhật khi kết nối lại.

use super::*;
use qlpm_common::update::*;
use qlpm_common::wire::AGENT_CAP_SELF_UPDATE;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub(super) struct UpdateTarget {
    pub(super) state: String,
    pub(super) percent: u8,
    pub(super) message: String,
}

#[derive(Debug, Clone)]
pub(super) struct UpdateJob {
    pub(super) request_id: u64,
    pub(super) version: String,
    pub(super) mode: u8,
    pub(super) apply_after_unix: u64,
    pub(super) paused: bool,
    pub(super) cancelled: bool,
    pub(super) running: bool,
    pub(super) targets: BTreeMap<String, UpdateTarget>,
}

#[derive(Debug, Clone)]
pub struct UpdateStatusSnapshot {
    pub active: bool,
    pub paused: bool,
    pub version: String,
    pub teacher_version: String,
    pub package_ready: bool,
    pub package_message: String,
    pub machines: Vec<(String, String, u8, String)>,
}

fn state_label(state: u8) -> &'static str {
    match state {
        UPDATE_STATE_QUEUED => "queued",
        UPDATE_STATE_DOWNLOADING => "downloading",
        UPDATE_STATE_STAGED => "staged",
        UPDATE_STATE_APPLYING => "applying",
        UPDATE_STATE_DONE => "done",
        UPDATE_STATE_FAILED => "failed",
        UPDATE_STATE_PAUSED => "paused",
        UPDATE_STATE_CANCELLED => "cancelled",
        UPDATE_STATE_ROLLED_BACK => "rolled_back",
        _ => "unknown",
    }
}

fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub(super) fn package_path() -> PathBuf {
    if let Ok(p) = std::env::var("QLPM_STUDENT_EXE") {
        if !p.trim().is_empty() { return PathBuf::from(p); }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("MayTram.exe");
        }
    }
    PathBuf::from("MayTram.exe")
}

pub(super) fn load_package() -> Result<Vec<u8>, String> {
    let path = package_path();
    let data = fs::read(&path).map_err(|_| format!(
        "Chưa thấy gói máy học sinh MayTram.exe cạnh chương trình giáo viên ({}). Thầy giải nén trọn gói mới rồi mở lại máy giáo viên.",
        path.display()))?;
    if data.len() < 2 || &data[..2] != b"MZ" || data.len() as u64 > MAX_UPDATE_BYTES {
        return Err("Gói MayTram.exe cạnh máy giáo viên không hợp lệ".into());
    }
    Ok(data)
}

fn queue_file(shared: &ServerShared) -> PathBuf {
    shared.data_dir.join("update_queue.tsv")
}

fn persist_queue(shared: &ServerShared) {
    let job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
    let mut lines = Vec::new();
    if let Some(job) = job.as_ref() {
        for (id, t) in &job.targets {
            if t.state == "queued" {
                lines.push(format!("{}\t{}\t{}\t{}", id, job.version, job.mode, job.apply_after_unix));
            }
        }
    }
    drop(job);
    let _ = fs::create_dir_all(&shared.data_dir);
    let _ = fs::write(queue_file(shared), lines.join("\n"));
}

pub(super) fn load_persisted_queue(shared: &Arc<ServerShared>) {
    let Ok(text) = fs::read_to_string(queue_file(shared)) else { return };
    let mut targets = BTreeMap::new();
    let mut version = String::new();
    let mut mode = UPDATE_MODE_NOW;
    let mut apply_after = 0u64;
    for line in text.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() >= 4 && validate_machine_id(parts[0]) {
            version = parts[1].to_string();
            mode = parts[2].parse().unwrap_or(UPDATE_MODE_NOW);
            apply_after = parts[3].parse().unwrap_or(0);
            targets.insert(parts[0].to_string(), UpdateTarget { state: "queued".into(), percent: 0, message: "Chờ máy kết nối lại".into() });
        }
    }
    if !targets.is_empty() && version == env!("CARGO_PKG_VERSION") {
        *shared.update_job.lock().unwrap_or_else(|e| e.into_inner()) = Some(UpdateJob {
            request_id: 0, version, mode, apply_after_unix: apply_after,
            paused: false, cancelled: false, running: false, targets,
        });
    }
}

pub(super) fn note_update_status(shared: &ServerShared, machine_id: &str, state: u8, percent: u8, message: &str) {
    {
        let mut stations = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(st) = stations.get_mut(machine_id) {
            st.update_state = state_label(state).to_string();
            st.update_percent = percent;
            st.update_message = clean_display_text(message, 300);
        }
    }
    {
        let mut job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = job.as_mut() {
            if let Some(t) = job.targets.get_mut(machine_id) {
                t.state = state_label(state).to_string();
                t.percent = percent;
                t.message = message.to_string();
            }
        }
    }
    persist_queue(shared);
}

/// Máy nối lại: nếu đã đúng phiên bản đích thì chốt xong; nếu đang
/// trong hàng chờ ngoại tuyến thì khởi động phát gói.
pub(super) fn note_station_version(shared: &Arc<ServerShared>, machine_id: &str, version: &str) {
    let mut should_run = false;
    {
        let mut job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = job.as_mut() {
            if let Some(t) = job.targets.get_mut(machine_id) {
                if version == job.version && matches!(t.state.as_str(), "staged" | "applying" | "downloading" | "queued") {
                    t.state = "done".into(); t.percent = 100;
                    t.message = format!("Đã cập nhật lên {version} và kết nối lại");
                } else if t.state == "queued" && version_newer(&job.version, version) {
                    should_run = !job.running && !job.paused && !job.cancelled;
                }
            }
        }
    }
    persist_queue(shared);
    if should_run {
        spawn_update_worker(Arc::clone(shared));
    }
}

fn blockers(shared: &ServerShared, targets: &[String]) -> Result<(), String> {
    if broadcast_status_snapshot(shared).active {
        return Err("Đang trình chiếu, chưa cập nhật được. Thầy dừng chiếu rồi thử lại.".into());
    }
    let stations = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
    for id in targets {
        if let Some(st) = stations.get(id) {
            if !st.collect_sessions.is_empty() {
                return Err(format!("Máy {id} đang thu bài/kiểm tra, chưa cập nhật được."));
            }
            if st.checkin_pending {
                return Err(format!("Máy {id} đang điểm danh, chưa cập nhật được."));
            }
        }
    }
    Ok(())
}

impl TeacherServerHandle {
    pub fn update_status(&self) -> UpdateStatusSnapshot {
        let (ready, msg) = match load_package() {
            Ok(data) => (true, format!("Gói MayTram.exe {} sẵn sàng ({} KB)", env!("CARGO_PKG_VERSION"), data.len() / 1024)),
            Err(e) => (false, e),
        };
        let job = self.shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
        match job.as_ref() {
            Some(job) => UpdateStatusSnapshot {
                active: job.running || job.targets.values().any(|t| matches!(t.state.as_str(), "queued" | "downloading" | "staged" | "applying")),
                paused: job.paused,
                version: job.version.clone(),
                teacher_version: env!("CARGO_PKG_VERSION").to_string(),
                package_ready: ready,
                package_message: msg,
                machines: job.targets.iter().map(|(id, t)| (id.clone(), t.state.clone(), t.percent, t.message.clone())).collect(),
            },
            None => UpdateStatusSnapshot {
                active: false, paused: false, version: String::new(),
                teacher_version: env!("CARGO_PKG_VERSION").to_string(),
                package_ready: ready, package_message: msg, machines: Vec::new(),
            },
        }
    }

    pub fn start_update(&self, request_id: u64, targets: Option<&[String]>, mode: u8, delay_minutes: u64) -> Result<usize, String> {
        let data = load_package()?;
        let _ = data;
        let version = env!("CARGO_PKG_VERSION").to_string();
        let generation = active_room_snapshot(&self.shared).generation;
        let (mut ids, mut target_map) = {
            let stations = self.shared.stations.lock().unwrap_or_else(|e| e.into_inner());
            let wanted: Vec<String> = match targets {
                Some(list) => list.to_vec(),
                None => stations.values().filter(|st| st.ready && st.room_generation == generation).map(|st| st.machine_id.clone()).collect(),
            };
            let mut map = BTreeMap::new();
            for id in &wanted {
                match stations.get(id).filter(|st| st.ready && st.room_generation == generation) {
                    Some(st) if st.agent_capabilities & AGENT_CAP_SELF_UPDATE == 0 => {
                        map.insert(id.clone(), UpdateTarget { state: "failed".into(), percent: 0,
                            message: "Máy còn bản cũ chưa có bộ tự cập nhật, cần cài thủ công lần cuối".into() });
                    }
                    Some(st) if !version_newer(&version, &st.agent_version) && !st.agent_version.is_empty() => {
                        map.insert(id.clone(), UpdateTarget { state: "done".into(), percent: 100,
                            message: format!("Đã ở phiên bản {}", st.agent_version) });
                    }
                    Some(_) => {
                        map.insert(id.clone(), UpdateTarget { state: "queued".into(), percent: 0, message: "Chờ phát gói".into() });
                    }
                    None => {
                        map.insert(id.clone(), UpdateTarget { state: "queued".into(), percent: 0, message: "Máy ngoại tuyến, sẽ tự cập nhật khi kết nối lại".into() });
                    }
                }
            }
            (wanted, map)
        };
        ids.retain(|id| target_map.get(id).map(|t| t.state == "queued").unwrap_or(false));
        blockers(&self.shared, &ids)?;
        let apply_after = if mode == UPDATE_MODE_AFTER_LESSON { now_unix() + delay_minutes.max(1) * 60 } else { 0 };
        {
            let mut job = self.shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
            if job.as_ref().map(|j| j.running).unwrap_or(false) {
                return Err("Đang có đợt cập nhật chạy, thầy chờ xong hoặc hủy đợt hiện tại.".into());
            }
            // Giữ hàng chờ cũ chưa xong.
            if let Some(old) = job.as_ref() {
                for (id, t) in &old.targets {
                    if t.state == "queued" { target_map.entry(id.clone()).or_insert_with(|| t.clone()); }
                }
            }
            *job = Some(UpdateJob {
                request_id, version, mode, apply_after_unix: apply_after,
                paused: false, cancelled: false, running: false, targets: target_map,
            });
        }
        persist_queue(&self.shared);
        let count = ids.len();
        spawn_update_worker(Arc::clone(&self.shared));
        Ok(count)
    }

    pub fn pause_update(&self, paused: bool) -> Result<(), String> {
        {
        let mut job = self.shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
        let job = job.as_mut().ok_or("Chưa có đợt cập nhật nào")?;
        job.paused = paused;
        for t in job.targets.values_mut() {
            if paused && t.state == "downloading" { t.state = "paused".into(); t.message = "Đã tạm dừng".into(); }
            if !paused && t.state == "paused" { t.state = "queued".into(); t.message = "Tiếp tục cập nhật".into(); }
        }
        }
        if !paused { spawn_update_worker(Arc::clone(&self.shared)); }
        Ok(())
    }

    pub fn cancel_update(&self) -> Result<(), String> {
        let (request_id, ids) = {
            let mut job = self.shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
            let job = job.as_mut().ok_or("Chưa có đợt cập nhật nào")?;
            job.cancelled = true;
            job.paused = false;
            let ids: Vec<String> = job.targets.iter()
                .filter(|(_, t)| matches!(t.state.as_str(), "queued" | "downloading" | "paused" | "staged"))
                .map(|(id, _)| id.clone()).collect();
            for t in job.targets.values_mut() {
                if matches!(t.state.as_str(), "queued" | "downloading" | "paused" | "staged") {
                    t.state = "cancelled".into(); t.message = "Thầy đã hủy cập nhật".into();
                }
            }
            (job.request_id, ids)
        };
        for id in &ids {
            let _ = self.send_to_station(id, &TeacherPacket::UpdateCancel { request_id });
        }
        persist_queue(&self.shared);
        Ok(())
    }

    pub fn retry_update(&self, request_id: u64) -> Result<usize, String> {
        let ids: Vec<String> = {
            let job = self.shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
            match job.as_ref() {
                Some(job) => job.targets.iter().filter(|(_, t)| t.state == "failed").map(|(id, _)| id.clone()).collect(),
                None => Vec::new(),
            }
        };
        if ids.is_empty() { return Err("Không có máy cập nhật lỗi để thử lại".into()); }
        let mode = self.shared.update_job.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|j| j.mode).unwrap_or(UPDATE_MODE_NOW);
        self.start_update(request_id, Some(&ids), mode, 45)
    }
}

fn spawn_update_worker(shared: Arc<ServerShared>) {
    {
        let mut job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
        match job.as_mut() {
            Some(job) if !job.running && !job.paused && !job.cancelled => job.running = true,
            _ => return,
        }
    }
    thread::spawn(move || {
        loop {
            // Lấy đợt tối đa 5 máy đang online.
            let (request_id, version, mode, apply_after, batch) = {
                let generation = active_room_snapshot(&shared).generation;
                let stations = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                let mut job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
                let Some(job) = job.as_mut() else { return };
                if job.paused || job.cancelled {
                    job.running = false;
                    return;
                }
                let mut batch = Vec::new();
                for (id, t) in job.targets.iter_mut() {
                    if batch.len() >= 5 { break; }
                    if t.state == "queued" {
                        if let Some(st) = stations.get(id).filter(|st| st.ready && st.room_generation == generation) {
                            if st.agent_capabilities & AGENT_CAP_SELF_UPDATE != 0 {
                                t.state = "downloading".into();
                                t.message = "Đang phát gói".into();
                                batch.push(id.clone());
                            }
                        }
                    }
                }
                (job.request_id, job.version.clone(), job.mode, job.apply_after_unix, batch)
            };
            if batch.is_empty() {
                {
                    let mut job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(job) = job.as_mut() { job.running = false; }
                }
                persist_queue(&shared);
                return;
            }
            if let Err(e) = blockers(&shared, &batch) {
                {
                    let mut job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(job) = job.as_mut() {
                        job.running = false;
                        for id in &batch {
                            if let Some(t) = job.targets.get_mut(id) {
                                t.state = "queued".into(); t.message = e.clone();
                            }
                        }
                    }
                }
                persist_queue(&shared);
                return;
            }
            let data = match load_package() {
                Ok(d) => Arc::new(d),
                Err(e) => {
                    let mut job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(job) = job.as_mut() {
                        job.running = false;
                        for id in &batch {
                            if let Some(t) = job.targets.get_mut(id) { t.state = "failed".into(); t.message = e.clone(); }
                        }
                    }
                    return;
                }
            };
            let room_key = active_room_snapshot(&shared).derived_key;
            let sha = sha256_hex(&data);
            let signature = sign_manifest(&room_key, &version, data.len() as u64, &sha);
            let handle = TeacherServerHandle { shared: Arc::clone(&shared) };
            let mut threads = Vec::new();
            for id in batch {
                let handle = handle.clone();
                let shared2 = Arc::clone(&shared);
                let data = Arc::clone(&data);
                let version = version.clone();
                let sha = sha.clone();
                let signature = signature.clone();
                threads.push(thread::spawn(move || {
                    let send = |packet: &TeacherPacket| handle.send_to_station(&id, packet);
                    let begin = TeacherPacket::UpdateBegin {
                        request_id, version: version.clone(), total_size: data.len() as u64,
                        sha256_hex: sha, signature, mode, apply_after_unix: apply_after,
                    };
                    if let Err(e) = send(&begin) {
                        note_update_status(&shared2, &id, UPDATE_STATE_FAILED, 0, &e);
                        return;
                    }
                    let mut offset = 0usize;
                    while offset < data.len() {
                        {
                            let job = shared2.update_job.lock().unwrap_or_else(|e| e.into_inner());
                            if job.as_ref().map(|j| j.cancelled).unwrap_or(true) { return; }
                            if job.as_ref().map(|j| j.paused).unwrap_or(false) {
                                drop(job);
                                note_update_status(&shared2, &id, UPDATE_STATE_PAUSED, ((offset * 100) / data.len()) as u8, "Đã tạm dừng, bấm tiếp tục để tải lại từ đầu");
                                return;
                            }
                        }
                        let end = (offset + UPDATE_CHUNK_BYTES).min(data.len());
                        let chunk = TeacherPacket::UpdateChunk { request_id, offset: offset as u64, data: data[offset..end].to_vec() };
                        if let Err(e) = send(&chunk) {
                            note_update_status(&shared2, &id, UPDATE_STATE_FAILED, 0, &e);
                            return;
                        }
                        offset = end;
                    }
                    if let Err(e) = send(&TeacherPacket::UpdateCommit { request_id }) {
                        note_update_status(&shared2, &id, UPDATE_STATE_FAILED, 0, &e);
                    }
                }));
            }
            for t in threads { let _ = t.join(); }
            persist_queue(&shared);
        }
    });
}

pub(super) fn cancel_job_on_room_switch(shared: &ServerShared) {
    let mut job = shared.update_job.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(job) = job.as_mut() {
        job.cancelled = true;
        job.running = false;
    }
    *job = None;
    drop(job);
    let _ = fs::remove_file(queue_file(shared));
}

pub(super) fn update_running(shared: &ServerShared) -> bool {
    shared.update_job.lock().unwrap_or_else(|e| e.into_inner())
        .as_ref().map(|j| j.running && !j.cancelled).unwrap_or(false)
}
