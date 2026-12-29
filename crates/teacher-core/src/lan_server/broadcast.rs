//! Teacher Broadcast & Exhibit Student engine (`QLPM-AI v1.2`).
//!
//! - Teacher Broadcast: captures the chosen monitor ONCE via `TeacherScreenCapturer`
//!   at ~8–12 fps, encodes JPEG once, places it in a 1-slot `Condvar` mailbox
//!   (dropping stale frames), and fans out using bounded parallel threads with
//!   non-blocking `writer.try_lock()`. Khung tĩnh (slide đứng yên) chỉ gửi nhịp
//!   giữ ~1 fps thay vì gửi lại JPEG đầy đủ mỗi nhịp; máy ghi chậm bị bỏ qua
//!   tạm thời (backoff) để không kéo nhịp khung của cả lớp.
//! - Exhibit Student: asks the source student for HD JPEG stream and relays the
//!   raw JPEG `Arc<Vec<u8>>` bytes directly to target stations with ZERO re-encoding.
//! - Only sends broadcast packets to agents advertising `AGENT_CAP_BROADCAST_VIEWER`
//!   so older v1.1 agents stay safely connected without decode errors.

use super::*;
use crate::http_api::json_escape;
use crate::screen_capture::TeacherScreenCapturer;
use qlpm_common::wire::{AGENT_CAP_BROADCAST_VIEWER, BROADCAST_MODE_LOCKED, BROADCAST_MODE_WINDOW};
use std::sync::Condvar;

const BROADCAST_MAX_W: u16 = 1280;
const BROADCAST_MAX_H: u16 = 720;
const BROADCAST_JPEG_QUALITY: u8 = 64;
const BROADCAST_FANOUT_WORKERS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BroadcastSource {
    Teacher { monitor_index: usize },
    Student { machine_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BroadcastStatusSnapshot {
    pub active: bool,
    pub kind: String,
    pub mode: u8,
    pub monitor_index: usize,
    pub source_machine_id: String,
    pub label: String,
    pub fps: u8,
    pub target_count: usize,
    pub compatible_count: usize,
    pub unsupported_count: usize,
    pub frames_sent: u64,
    pub frames_dropped: u64,
}

impl BroadcastStatusSnapshot {
    pub fn inactive() -> Self {
        Self {
            active: false,
            kind: String::new(),
            mode: BROADCAST_MODE_LOCKED,
            monitor_index: 0,
            source_machine_id: String::new(),
            label: String::new(),
            fps: 10,
            target_count: 0,
            compatible_count: 0,
            unsupported_count: 0,
            frames_sent: 0,
            frames_dropped: 0,
        }
    }

    pub fn to_json(&self) -> String {
        format!(
            r#"{{"active":{},"kind":"{}","mode":{},"monitor_index":{},"source_machine_id":"{}","label":"{}","fps":{},"target_count":{},"compatible_count":{},"unsupported_count":{},"frames_sent":{},"frames_dropped":{}}}"#,
            self.active,
            json_escape(&self.kind),
            self.mode,
            self.monitor_index,
            json_escape(&self.source_machine_id),
            json_escape(&self.label),
            self.fps,
            self.target_count,
            self.compatible_count,
            self.unsupported_count,
            self.frames_sent,
            self.frames_dropped
        )
    }
}

enum BroadcastJpegPayload {
    Owned(Arc<Vec<u8>>),
    SharedThumb(Arc<(String, Vec<u8>)>),
}

impl BroadcastJpegPayload {
    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Owned(v) => v.as_slice(),
            Self::SharedThumb(entry) => entry.1.as_slice(),
        }
    }
}

struct PendingBroadcastFrame {
    width: u16,
    height: u16,
    payload: BroadcastJpegPayload,
}

struct ActiveBroadcast {
    room_generation: u64,
    kind: String,
    mode: u8,
    monitor_index: usize,
    source_machine_id: Option<String>,
    label: String,
    fps: u8,
    target_ids: Option<HashSet<String>>,
    stop_flag: Arc<AtomicBool>,
    frames_sent: Arc<AtomicU64>,
    frames_dropped: Arc<AtomicU64>,
}

pub(super) struct BroadcastController {
    active: Mutex<Option<ActiveBroadcast>>,
    frame_slot: Mutex<Option<PendingBroadcastFrame>>,
    frame_cv: Condvar,
    /// Hash + thời điểm khung gần nhất đã đưa vào mailbox: khung tĩnh
    /// trùng hệt chỉ gửi lại nhịp giữ 1 lần/giây (máy mới vào vẫn nhận
    /// hình trong tối đa 1 giây), tiết kiệm 80-95% băng thông khi dạy
    /// slide đứng yên. Đặt lại khi bắt đầu/dừng chiếu.
    last_frame: Mutex<Option<(u64, Instant)>>,
}

/// FNV-1a 64-bit trên toàn bộ JPEG: rẻ hơn nhiều so với gửi mạng +
/// seal AEAD cho từng máy, và đủ để nhận diện khung tĩnh trùng hệt.
fn frame_hash(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash ^ (bytes.len() as u64)
}

impl BroadcastController {
    pub(super) fn new() -> Self {
        Self {
            active: Mutex::new(None),
            frame_slot: Mutex::new(None),
            frame_cv: Condvar::new(),
            last_frame: Mutex::new(None),
        }
    }

    pub(super) fn submit_frame(&self, width: u16, height: u16, jpeg_bytes: Arc<Vec<u8>>) {
        self.submit_payload(width, height, BroadcastJpegPayload::Owned(jpeg_bytes));
    }

    fn submit_payload(&self, width: u16, height: u16, payload: BroadcastJpegPayload) {
        let dropped = {
            let guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            let Some(a) = guard.as_ref() else {
                return;
            };
            Arc::clone(&a.frames_dropped)
        };
        // Bỏ khung tĩnh trùng hệt, chỉ giữ nhịp 1 fps: phần lớn giờ
        // dạy là slide đứng yên, gửi lại 10 lần/giây là lãng phí lớn
        // nhất (50 máy x 100 KB x 10 fps = 400 Mbps cho hình không đổi).
        {
            let hash = frame_hash(payload.as_slice());
            let mut last = self.last_frame.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            if let Some((prev_hash, prev_at)) = *last {
                if prev_hash == hash && now.duration_since(prev_at) < Duration::from_millis(900) {
                    return;
                }
            }
            *last = Some((hash, now));
        }
        let mut slot = self.frame_slot.lock().unwrap_or_else(|e| e.into_inner());
        let replaced = slot
            .replace(PendingBroadcastFrame {
                width,
                height,
                payload,
            })
            .is_some();
        drop(slot);
        if replaced {
            dropped.fetch_add(1, Ordering::Relaxed);
        }
        self.frame_cv.notify_one();
    }

    /// Zero-reencode, zero-copy-into-mailbox Exhibit Student JPEG relay hook called from `session.rs`.
    pub(super) fn on_student_jpeg_frame(
        &self,
        machine_id: &str,
        width: u16,
        height: u16,
        thumb_entry: Arc<(String, Vec<u8>)>,
    ) {
        let matches = {
            let guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            guard.as_ref().and_then(|a| a.source_machine_id.as_deref()) == Some(machine_id)
        };
        if matches && width > 0 && height > 0 && !thumb_entry.1.is_empty() {
            self.submit_payload(
                width,
                height,
                BroadcastJpegPayload::SharedThumb(thumb_entry),
            );
        }
    }

    /// If a broadcast is active when a station joins/becomes ready, auto-send BroadcastStart.
    pub(super) fn maybe_start_for_new_station(
        &self,
        room_generation: u64,
        machine_id: &str,
        agent_capabilities: u32,
        writer: &Arc<Mutex<StationWriter>>,
    ) {
        if (agent_capabilities & AGENT_CAP_BROADCAST_VIEWER) == 0 {
            return;
        }
        let start_pkt = {
            let guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            let Some(a) = guard.as_ref() else {
                return;
            };
            if a.room_generation != room_generation {
                return;
            }
            if a.source_machine_id.as_deref() == Some(machine_id) {
                return;
            }
            if let Some(ref set) = a.target_ids {
                if !set.contains(machine_id) {
                    return;
                }
            }
            TeacherPacket::BroadcastStart {
                request_id: 0,
                mode: a.mode,
                label: a.label.clone(),
                fps: a.fps,
            }
        };
        let _ = write_teacher_packet(writer, &start_pkt);
    }

    pub(super) fn is_exhibit_source(&self, machine_id: &str) -> bool {
        self.active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(|a| a.source_machine_id.as_deref())
            == Some(machine_id)
    }
}

fn collect_broadcast_targets(
    shared: &ServerShared,
    room_generation: u64,
    target_ids: Option<&HashSet<String>>,
    exclude_source: Option<&str>,
) -> (Vec<(String, Arc<Mutex<StationWriter>>)>, usize) {
    let guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
    let mut compatible = Vec::new();
    let mut unsupported = 0usize;
    for st in guard.values() {
        if !st.ready || st.room_generation != room_generation {
            continue;
        }
        if exclude_source == Some(st.machine_id.as_str()) {
            continue;
        }
        if let Some(set) = target_ids {
            if !set.contains(&st.machine_id) {
                continue;
            }
        }
        if (st.agent_capabilities & AGENT_CAP_BROADCAST_VIEWER) != 0 {
            compatible.push((st.machine_id.clone(), Arc::clone(&st.writer)));
        } else {
            unsupported += 1;
        }
    }
    (compatible, unsupported)
}

pub(super) fn broadcast_status_snapshot(shared: &ServerShared) -> BroadcastStatusSnapshot {
    let active_meta = {
        let guard = shared
            .broadcast
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.as_ref().map(|a| {
            (
                a.room_generation,
                a.kind.clone(),
                a.mode,
                a.monitor_index,
                a.source_machine_id.clone(),
                a.label.clone(),
                a.fps,
                a.target_ids.clone(),
                a.frames_sent.load(Ordering::Relaxed),
                a.frames_dropped.load(Ordering::Relaxed),
            )
        })
    };
    let Some((
        room_generation,
        kind,
        mode,
        monitor_index,
        source_machine_id,
        label,
        fps,
        target_ids,
        frames_sent,
        frames_dropped,
    )) = active_meta
    else {
        return BroadcastStatusSnapshot::inactive();
    };
    let (compat, unsupported) = collect_broadcast_targets(
        shared,
        room_generation,
        target_ids.as_ref(),
        source_machine_id.as_deref(),
    );
    BroadcastStatusSnapshot {
        active: true,
        kind,
        mode,
        monitor_index,
        source_machine_id: source_machine_id.unwrap_or_default(),
        label,
        fps,
        target_count: compat.len() + unsupported,
        compatible_count: compat.len(),
        unsupported_count: unsupported,
        frames_sent,
        frames_dropped,
    }
}

pub(super) fn start_broadcast_internal(
    shared: &Arc<ServerShared>,
    req_id: u64,
    source: BroadcastSource,
    mode: u8,
    fps: u8,
    targets: Option<&[String]>,
    custom_label: Option<&str>,
) -> Result<BroadcastStatusSnapshot, String> {
    if mode != BROADCAST_MODE_LOCKED && mode != BROADCAST_MODE_WINDOW {
        return Err(
            "Chế độ chiếu không hợp lệ (chọn Toàn màn hình khóa hoặc Cửa sổ thu phóng)."
                .to_string(),
        );
    }
    let fps = fps.clamp(4, 15);
    let room = active_room_snapshot(shared);

    // Stop any previous broadcast cleanly before starting a new one.
    let _ = stop_broadcast_internal(shared, req_id);

    let (kind, monitor_index, source_machine_id, default_label) = match &source {
        BroadcastSource::Teacher { monitor_index } => {
            let monitors = crate::screen_capture::enumerate_monitors();
            let chosen = monitors
                .get(*monitor_index)
                .or_else(|| monitors.first())
                .map(|m| m.index)
                .unwrap_or(0);
            (
                "teacher".to_string(),
                chosen,
                None,
                format!("Màn hình GV (MH {})", chosen + 1),
            )
        }
        BroadcastSource::Student { machine_id } => {
            let (source_writer, display_label) = {
                let guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                let Some(st) = guard.get(machine_id) else {
                    return Err(format!("Máy nguồn '{machine_id}' không đang kết nối."));
                };
                if !st.ready || st.room_generation != room.generation {
                    return Err(format!("Máy nguồn '{machine_id}' chưa sẵn sàng."));
                }
                let lbl = if !st.machine_number.trim().is_empty() {
                    format!(
                        "Bài mẫu Máy {} ({})",
                        st.machine_number.trim(),
                        st.student_name
                    )
                } else {
                    format!("Bài mẫu {machine_id} ({})", st.student_name)
                };
                (Arc::clone(&st.writer), lbl)
            };
            let interval_ms = (1000u32 / u32::from(fps)).clamp(80, 250);
            let hd_pkt = TeacherPacket::SetStreamMode {
                request_id: req_id,
                hd: true,
                width: BROADCAST_MAX_W,
                height: BROADCAST_MAX_H,
                interval_ms,
                quality: 62,
            };
            write_teacher_packet(&source_writer, &hd_pkt)?;
            (
                "student".to_string(),
                0,
                Some(machine_id.clone()),
                display_label,
            )
        }
    };

    let label: String = custom_label
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&default_label)
        .chars()
        .take(120)
        .collect();

    let target_set: Option<HashSet<String>> = targets.map(|list| {
        list.iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    });

    let (compatible, _unsupported) = collect_broadcast_targets(
        shared,
        room.generation,
        target_set.as_ref(),
        source_machine_id.as_deref(),
    );

    let start_pkt = TeacherPacket::BroadcastStart {
        request_id: req_id,
        mode,
        label: label.clone(),
        fps,
    };
    let _ = parallel_map_bounded(compatible, BROADCAST_FANOUT_WORKERS, |(_id, writer)| {
        let _ = write_teacher_packet(writer, &start_pkt);
    });

    let stop_flag = Arc::new(AtomicBool::new(false));
    let frames_sent = Arc::new(AtomicU64::new(0));
    let frames_dropped = Arc::new(AtomicU64::new(0));
    let next_seq = Arc::new(AtomicU64::new(1));

    {
        let mut slot = shared
            .broadcast
            .frame_slot
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *slot = None;
    }
    {
        let mut last = shared
            .broadcast
            .last_frame
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *last = None;
    }
    {
        let mut active = shared
            .broadcast
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *active = Some(ActiveBroadcast {
            room_generation: room.generation,
            kind: kind.clone(),
            mode,
            monitor_index,
            source_machine_id: source_machine_id.clone(),
            label: label.clone(),
            fps,
            target_ids: target_set.clone(),
            stop_flag: Arc::clone(&stop_flag),
            frames_sent: Arc::clone(&frames_sent),
            frames_dropped: Arc::clone(&frames_dropped),
        });
    }

    // Spawn single fan-out thread: encodes plaintext ONCE and uses try_lock()
    // across ready compatible stations so slow peers never block fast ones.
    let fanout_shared = Arc::clone(shared);
    let fanout_stop = Arc::clone(&stop_flag);
    let fanout_sent = Arc::clone(&frames_sent);
    let fanout_dropped = Arc::clone(&frames_dropped);
    let fanout_seq = Arc::clone(&next_seq);
    let fanout_targets = target_set.clone();
    let fanout_exclude = source_machine_id.clone();
    let fanout_gen = room.generation;
    let fanout_fps = fps;
    thread::Builder::new()
        .name("qlpm-broadcast-fanout".to_string())
        .spawn(move || {
            // Máy ghi chậm (mạng yếu/treo) bị bỏ qua tạm thời: fan-out
            // join chờ worker chậm nhất mỗi khung, nên một máy ghi
            // 500 ms sẽ kéo cả lớp xuống 2 fps nếu cứ gửi đủ mọi khung.
            let mut slow_until: std::collections::HashMap<String, Instant> =
                std::collections::HashMap::new();
            let frame_budget = Duration::from_millis((1000u64 / u64::from(fanout_fps.max(1))) * 2);
            while !fanout_stop.load(Ordering::SeqCst)
                && !fanout_shared.shutdown.load(Ordering::SeqCst)
            {
                let pending = {
                    let mut guard = fanout_shared
                        .broadcast
                        .frame_slot
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if guard.is_none() {
                        let (g, _) = fanout_shared
                            .broadcast
                            .frame_cv
                            .wait_timeout(guard, Duration::from_millis(100))
                            .unwrap_or_else(|e| e.into_inner());
                        guard = g;
                    }
                    guard.take()
                };
                let Some(frame) = pending else {
                    continue;
                };
                if fanout_stop.load(Ordering::SeqCst)
                    || fanout_shared.shutdown.load(Ordering::SeqCst)
                {
                    break;
                }
                let seq = fanout_seq.fetch_add(1, Ordering::Relaxed);
                let plaintext = TeacherPacket::BroadcastFrame {
                    seq,
                    width: frame.width,
                    height: frame.height,
                    jpeg_bytes: frame.payload.as_slice().to_vec(),
                }
                .encode();
                if plaintext.len().saturating_add(AEAD_TAG_BYTES) > MAX_FRAME_BYTES {
                    fanout_dropped.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                let (all_targets, _) = collect_broadcast_targets(
                    &fanout_shared,
                    fanout_gen,
                    fanout_targets.as_ref(),
                    fanout_exclude.as_deref(),
                );
                let now = Instant::now();
                slow_until.retain(|_, until| *until > now);
                let targets: Vec<_> = all_targets
                    .into_iter()
                    .filter(|(id, _)| !slow_until.contains_key(id))
                    .collect();
                let fanout_stop_worker = Arc::clone(&fanout_stop);
                let outcomes =
                    parallel_map_bounded(targets, BROADCAST_FANOUT_WORKERS, |(id, writer)| {
                        let id = id.clone();
                        match writer.try_lock() {
                            Ok(mut guard) => {
                                // Kiểm tra lại stop SAU khi lấy khóa ghi:
                                // đổi nguồn chiếu giữa chừng, gói Start mới
                                // ghi qua cùng khóa này; khung cũ lọt sau
                                // Start có seq lớn làm viewer loại mọi khung
                                // phiên mới (seq đếm lại từ 1) và máy đứng
                                // hình nhiều phút.
                                if fanout_stop_worker.load(Ordering::SeqCst) {
                                    return (id, true, Duration::ZERO);
                                }
                                let started = Instant::now();
                                let sealed = guard.session.seal(&plaintext);
                                let res = write_frame(&mut guard.stream, &sealed);
                                let ok = res.is_ok() && guard.stream.flush().is_ok();
                                if !ok {
                                    // Ghi dở/lỗi sau seal: bộ đếm AEAD và luồng TCP đã lệch,
                                    // đóng kết nối để trạm tự kết nối lại thay vì giữ phiên hỏng.
                                    let _ = guard.stream.shutdown(std::net::Shutdown::Both);
                                }
                                (id, ok, started.elapsed())
                            }
                            Err(_) => (id, false, Duration::ZERO),
                        }
                    });
                let mut sent_any = false;
                let mut dropped_this_frame = 0u64;
                for (id, ok, elapsed) in outcomes {
                    if ok {
                        sent_any = true;
                    } else {
                        dropped_this_frame += 1;
                    }
                    if elapsed > frame_budget {
                        // Ghi chậm hơn 2 nhịp khung: bỏ qua máy này
                        // 1 giây (nó tự nhận khung mới nhất sau đó nhờ
                        // mailbox 1-slot) thay vì kéo cả lớp chậm theo.
                        slow_until.insert(id, Instant::now() + Duration::from_secs(1));
                    }
                }
                if sent_any {
                    fanout_sent.fetch_add(1, Ordering::Relaxed);
                }
                if dropped_this_frame > 0 {
                    fanout_dropped.fetch_add(dropped_this_frame, Ordering::Relaxed);
                }
            }
        })
        .map_err(|e| format!("Không khởi chạy được luồng phát chiếu: {e}"))?;

    // Teacher Broadcast: spawn capture thread encoding once per tick.
    if matches!(source, BroadcastSource::Teacher { .. }) {
        let cap_shared = Arc::clone(shared);
        let cap_stop = Arc::clone(&stop_flag);
        let frame_interval = Duration::from_millis((1000u64 / u64::from(fps)).max(66));
        thread::Builder::new()
            .name("qlpm-broadcast-capture".to_string())
            .spawn(move || {
                let mut capturer = TeacherScreenCapturer::new();
                while !cap_stop.load(Ordering::SeqCst)
                    && !cap_shared.shutdown.load(Ordering::SeqCst)
                {
                    let started = Instant::now();
                    if let Ok((w, h, jpeg)) = capturer.capture_monitor_jpeg(
                        monitor_index,
                        BROADCAST_MAX_W,
                        BROADCAST_MAX_H,
                        BROADCAST_JPEG_QUALITY,
                    ) {
                        cap_shared.broadcast.submit_frame(w, h, Arc::new(jpeg));
                    }
                    let elapsed = started.elapsed();
                    if elapsed < frame_interval {
                        let remain = frame_interval - elapsed;
                        let mut slept = Duration::ZERO;
                        while slept < remain
                            && !cap_stop.load(Ordering::SeqCst)
                            && !cap_shared.shutdown.load(Ordering::SeqCst)
                        {
                            let step = (remain - slept).min(Duration::from_millis(25));
                            thread::sleep(step);
                            slept += step;
                        }
                    }
                }
            })
            .map_err(|e| format!("Không khởi chạy được luồng chụp màn hình GV: {e}"))?;
    }

    Ok(broadcast_status_snapshot(shared))
}

pub(super) fn stop_broadcast_internal(
    shared: &Arc<ServerShared>,
    req_id: u64,
) -> BroadcastStatusSnapshot {
    let prev = {
        let mut active = shared
            .broadcast
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        active.take()
    };
    {
        let mut slot = shared
            .broadcast
            .frame_slot
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *slot = None;
    }
    {
        let mut last = shared
            .broadcast
            .last_frame
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *last = None;
    }
    shared.broadcast.frame_cv.notify_all();

    if let Some(prev) = prev {
        prev.stop_flag.store(true, Ordering::SeqCst);
        let (compat, _) = collect_broadcast_targets(
            shared,
            prev.room_generation,
            prev.target_ids.as_ref(),
            prev.source_machine_id.as_deref(),
        );
        let stop_pkt = TeacherPacket::BroadcastStop { request_id: req_id };
        let _ = parallel_map_bounded(compat, BROADCAST_FANOUT_WORKERS, |(_id, writer)| {
            let _ = write_teacher_packet(writer, &stop_pkt);
        });
        if let Some(source_id) = prev.source_machine_id {
            let writer_opt = {
                let guard = shared.stations.lock().unwrap_or_else(|e| e.into_inner());
                guard
                    .get(&source_id)
                    .filter(|st| st.ready && st.room_generation == prev.room_generation)
                    .map(|st| Arc::clone(&st.writer))
            };
            if let Some(writer) = writer_opt {
                let _ = write_teacher_packet(
                    &writer,
                    &TeacherPacket::SetStreamMode {
                        request_id: req_id,
                        hd: false,
                        width: 320,
                        height: 180,
                        interval_ms: 2500,
                        quality: 60,
                    },
                );
            }
        }
    }

    BroadcastStatusSnapshot::inactive()
}
