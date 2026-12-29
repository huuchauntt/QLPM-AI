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
//! - Âm thanh kèm hình (chỉ nguồn màn hình giáo viên, mặc định tắt): thu
//!   tiếng đầu ra máy GV bằng WASAPI loopback (`crate::audio_capture`),
//!   gửi PCM16 mono 22050 Hz chunk ~100 ms tới agent quảng bá
//!   `AGENT_CAP_BROADCAST_AUDIO` qua cùng writer/session seal như khung
//!   hình nhưng `try_lock` không chặn: máy chậm bị bỏ gói tiếng (đếm
//!   `audio_packets_dropped`), không bao giờ kéo chậm hình. Thiết bị
//!   lỗi/không phải Windows thì hình vẫn chiếu, lỗi hiện ở
//!   `audio_error` trong trạng thái.

use super::*;
use crate::http_api::json_escape;
use crate::screen_capture::TeacherScreenCapturer;
use qlpm_common::wire::{
    AGENT_CAP_BROADCAST_AUDIO, AGENT_CAP_BROADCAST_VIEWER, BROADCAST_AUDIO_SAMPLE_RATE,
    BROADCAST_MODE_LOCKED, BROADCAST_MODE_WINDOW,
};
use std::sync::Condvar;

const BROADCAST_MAX_W: u16 = 1280;
const BROADCAST_MAX_H: u16 = 720;
const BROADCAST_JPEG_QUALITY: u8 = 64;
const BROADCAST_FANOUT_WORKERS: usize = 16;

/// Hồ sơ chiếu giáo viên chọn: Slide tiết kiệm băng thông (mặc định)
/// hoặc Video mượt 15-20 fps tự điều tiết khi quá tải.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BroadcastProfile { Slide, Video }
impl BroadcastProfile {
    pub fn as_str(self)->&'static str{match self{Self::Slide=>"slide",Self::Video=>"video"}}
    pub fn parse(raw:&str)->Option<Self>{match raw.trim().to_ascii_lowercase().as_str(){"slide"|"tiet-kiem"|"tiết kiệm"=>Some(Self::Slide),"video"|"muot"|"mượt"=>Some(Self::Video),_=>None}}
    pub fn clamp_fps(self,fps:u8)->u8{match self{Self::Slide=>fps.clamp(4,15),Self::Video=>fps.clamp(15,20)}}
    pub fn default_fps(self)->u8{match self{Self::Slide=>10,Self::Video=>18}}
}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct BroadcastQuality{pub fps:u8,pub max_w:u16,pub max_h:u16,pub jpeg_quality:u8}
/// Thang điều tiết Video: hạ dần nhịp -> chất lượng -> độ phân giải.
fn video_quality_level(level:usize,requested_fps:u8)->BroadcastQuality{
    match level{
        0=>BroadcastQuality{fps:requested_fps.clamp(15,20),max_w:1280,max_h:720,jpeg_quality:62},
        1=>BroadcastQuality{fps:15,max_w:1280,max_h:720,jpeg_quality:56},
        2=>BroadcastQuality{fps:15,max_w:1024,max_h:576,jpeg_quality:52},
        3=>BroadcastQuality{fps:12,max_w:960,max_h:540,jpeg_quality:48},
        _=>BroadcastQuality{fps:10,max_w:854,max_h:480,jpeg_quality:44},
    }
}
const VIDEO_MAX_LEVEL:usize=4;
#[derive(Debug,Clone)]
struct AdaptiveState{profile:BroadcastProfile,requested_fps:u8,level:usize,good_windows:u8,window_started:Instant,window_sent:u64,window_dropped:u64,window_slow:u64,window_targets:u64}
impl AdaptiveState{
    fn new(profile:BroadcastProfile,fps:u8)->Self{Self{profile,requested_fps:fps,level:0,good_windows:0,window_started:Instant::now(),window_sent:0,window_dropped:0,window_slow:0,window_targets:0}}
    fn quality(&self)->BroadcastQuality{match self.profile{BroadcastProfile::Slide=>BroadcastQuality{fps:self.requested_fps,max_w:BROADCAST_MAX_W,max_h:BROADCAST_MAX_H,jpeg_quality:BROADCAST_JPEG_QUALITY},BroadcastProfile::Video=>video_quality_level(self.level,self.requested_fps)}}
    /// Ghi kết quả một khung; mỗi ~2 giây đánh giá: rớt >15% hoặc nhiều
    /// máy ghi chậm -> hạ một bậc; 3 cửa sổ tốt liên tiếp -> tăng một bậc.
    fn observe(&mut self,sent:u64,dropped:u64,slow:u64,targets:u64){
        self.window_sent+=sent;self.window_dropped+=dropped;self.window_slow+=slow;self.window_targets=self.window_targets.max(targets);
        if self.profile!=BroadcastProfile::Video||self.window_started.elapsed()<Duration::from_secs(2){return;}
        let total=self.window_sent+self.window_dropped;
        let drop_ratio=if total==0{0.0}else{self.window_dropped as f64/total as f64};
        let slow_threshold=(self.window_targets/5).max(2);
        if total>0&&(drop_ratio>0.15||self.window_slow>=slow_threshold){
            if self.level<VIDEO_MAX_LEVEL{self.level+=1;}
            self.good_windows=0;
        }else if total>0&&drop_ratio<0.03&&self.window_slow==0{
            self.good_windows=self.good_windows.saturating_add(1);
            if self.good_windows>=3&&self.level>0{self.level-=1;self.good_windows=0;}
        }else{self.good_windows=0;}
        self.window_started=Instant::now();self.window_sent=0;self.window_dropped=0;self.window_slow=0;self.window_targets=0;
    }
}
#[derive(Debug,Clone,Default,PartialEq,Eq)]
pub struct BroadcastMachineStat{pub machine_id:String,pub sent:u64,pub dropped:u64}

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
    pub profile: String,
    pub current_fps: u8,
    pub jpeg_quality: u8,
    pub max_width: u16,
    pub max_height: u16,
    pub adaptive_level: usize,
    pub machines: Vec<BroadcastMachineStat>,
    /// Giáo viên đã bật "Âm thanh kèm hình chiếu" cho phiên này (chỉ
    /// nguồn màn hình GV; chiếu bài mẫu học sinh luôn `false`).
    pub audio_enabled: bool,
    /// Luồng thu tiếng đang chạy thật (thiết bị đã mở thành công).
    pub audio_active: bool,
    /// Lỗi tiếng gần nhất (thiết bị/format/không phải Windows, hoặc
    /// yêu cầu tiếng bị bỏ qua khi chiếu bài mẫu); rỗng khi không lỗi.
    pub audio_error: String,
    /// Tổng gói tiếng đã ghi thành công tới các máy (cộng theo máy).
    pub audio_packets_sent: u64,
    /// Tổng gói tiếng bị bỏ vì máy ghi chậm/lỗi ghi (cộng theo máy).
    pub audio_packets_dropped: u64,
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
            profile: "slide".to_string(),
            current_fps: 10,
            jpeg_quality: BROADCAST_JPEG_QUALITY,
            max_width: BROADCAST_MAX_W,
            max_height: BROADCAST_MAX_H,
            adaptive_level: 0,
            machines: Vec::new(),
            audio_enabled: false,
            audio_active: false,
            audio_error: String::new(),
            audio_packets_sent: 0,
            audio_packets_dropped: 0,
        }
    }

    pub fn to_json(&self) -> String {
        let machines = self.machines.iter().map(|m| format!(r#"{{"machine_id":"{}","sent":{},"dropped":{}}}"#, json_escape(&m.machine_id), m.sent, m.dropped)).collect::<Vec<_>>().join(",");
        format!(
            r#"{{"active":{},"kind":"{}","mode":{},"monitor_index":{},"source_machine_id":"{}","label":"{}","fps":{},"target_count":{},"compatible_count":{},"unsupported_count":{},"frames_sent":{},"frames_dropped":{},"profile":"{}","current_fps":{},"jpeg_quality":{},"max_width":{},"max_height":{},"adaptive_level":{},"machines":[{}],"audio_enabled":{},"audio_active":{},"audio_error":"{}","audio_packets_sent":{},"audio_packets_dropped":{}}}"#,
            self.active, json_escape(&self.kind), self.mode, self.monitor_index,
            json_escape(&self.source_machine_id), json_escape(&self.label), self.fps,
            self.target_count, self.compatible_count, self.unsupported_count,
            self.frames_sent, self.frames_dropped, json_escape(&self.profile),
            self.current_fps, self.jpeg_quality, self.max_width, self.max_height,
            self.adaptive_level, machines,
            self.audio_enabled, self.audio_active, json_escape(&self.audio_error),
            self.audio_packets_sent, self.audio_packets_dropped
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
    adaptive: Arc<Mutex<AdaptiveState>>,
    started_ids: Arc<Mutex<HashSet<String>>>,
    machine_stats: Arc<Mutex<std::collections::HashMap<String, BroadcastMachineStat>>>,
    audio_enabled: bool,
    audio_active: Arc<AtomicBool>,
    audio_error: Arc<Mutex<String>>,
    audio_packets_sent: Arc<AtomicU64>,
    audio_packets_dropped: Arc<AtomicU64>,
    /// Máy đã nhận `BroadcastAudioStart` của phiên này, kèm danh tính
    /// writer (chỉ luồng tiếng ghi vào, dưới khóa writer của từng máy,
    /// nên Start luôn đứng trước gói tiếng đầu tiên của máy đó và chỉ
    /// gửi một lần cho mỗi phiên kết nối; máy kết nối lại giữa phiên
    /// chiếu có writer mới nên nhận lại AudioStart).
    audio_started_ids: Arc<Mutex<std::collections::HashMap<String, usize>>>,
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
            // Tránh gửi BroadcastStart trùng cho máy đã nhận lúc bắt đầu
            // chiếu nhưng chỉ vừa chuyển sang ready (gói trùng làm viewer
            // đặt lại seq và có thể đứng hình).
            if !a.started_ids.lock().unwrap_or_else(|e| e.into_inner()).insert(machine_id.to_string()) {
                return;
            }
            // Máy mới vào giữa lúc slide đứng yên: xóa dấu khung tĩnh để
            // nhịp chụp kế tiếp (≤100 ms) gửi khung ngay thay vì chờ nhịp
            // giữ ~1 fps. Máy đang xem nhận lại JPEG trùng hệt sẽ tự bỏ
            // qua theo hash phía viewer, không chớp hình.
            *self.last_frame.lock().unwrap_or_else(|e| e.into_inner()) = None;
            TeacherPacket::BroadcastStart {
                request_id: 0,
                mode: a.mode,
                label: a.label.clone(),
                fps: a.fps,
            }
        };
        let _ = write_teacher_packet(writer, &start_pkt);
        // Tiếng: máy mới ready (đủ cap audio) nhận BroadcastAudioStart
        // đúng một lần ngay trước gói tiếng đầu tiên của nó, do luồng
        // thu tiếng gửi trong AudioFanout::on_chunk (≤100 ms sau, kể cả
        // khi im lặng nhờ chunk im lặng chèn) để Start/tiếng không bao
        // giờ đảo thứ tự trên cùng writer.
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
    collect_targets_with_capabilities(
        shared,
        room_generation,
        target_ids,
        exclude_source,
        AGENT_CAP_BROADCAST_VIEWER,
    )
}

/// Như [`collect_broadcast_targets`] nhưng yêu cầu đủ mọi bit trong
/// `required_capabilities`. Tiếng yêu cầu cả viewer lẫn audio: máy
/// không xem hình chiếu thì không nhận tiếng của phiên chiếu đó.
fn collect_targets_with_capabilities(
    shared: &ServerShared,
    room_generation: u64,
    target_ids: Option<&HashSet<String>>,
    exclude_source: Option<&str>,
    required_capabilities: u32,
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
        if (st.agent_capabilities & required_capabilities) == required_capabilities {
            compatible.push((st.machine_id.clone(), Arc::clone(&st.writer)));
        } else {
            unsupported += 1;
        }
    }
    (compatible, unsupported)
}

fn collect_audio_targets(
    shared: &ServerShared,
    room_generation: u64,
    target_ids: Option<&HashSet<String>>,
    exclude_source: Option<&str>,
) -> Vec<(String, Arc<Mutex<StationWriter>>)> {
    collect_targets_with_capabilities(
        shared,
        room_generation,
        target_ids,
        exclude_source,
        AGENT_CAP_BROADCAST_VIEWER | AGENT_CAP_BROADCAST_AUDIO,
    )
    .0
}

/// Ghi một gói plaintext đã mã hóa sẵn qua writer đang giữ khóa; lỗi
/// ghi sau seal thì đóng kết nối (bộ đếm AEAD đã lệch) như fan-out hình.
fn seal_and_write_locked(guard: &mut StationWriter, plaintext: &[u8]) -> bool {
    if plaintext.len().saturating_add(AEAD_TAG_BYTES) > MAX_FRAME_BYTES {
        return false;
    }
    let sealed = guard.session.seal(plaintext);
    let ok = write_frame(&mut guard.stream, &sealed).is_ok() && guard.stream.flush().is_ok();
    if !ok {
        let _ = guard.stream.shutdown(std::net::Shutdown::Both);
    }
    ok
}

/// Trạng thái + kênh gửi tiếng của một phiên chiếu. Chỉ luồng thu tiếng
/// gọi `on_ready`/`on_chunk`, nên `BroadcastAudioStart` và các gói
/// tiếng của cùng một máy luôn theo đúng thứ tự trên cùng writer.
#[derive(Clone)]
struct AudioFanout {
    shared: Arc<ServerShared>,
    stop_flag: Arc<AtomicBool>,
    room_generation: u64,
    target_ids: Option<HashSet<String>>,
    request_id: u64,
    active: Arc<AtomicBool>,
    error: Arc<Mutex<String>>,
    packets_sent: Arc<AtomicU64>,
    packets_dropped: Arc<AtomicU64>,
    started_ids: Arc<Mutex<std::collections::HashMap<String, usize>>>,
    next_seq: Arc<AtomicU64>,
}

impl AudioFanout {
    fn audio_start_plaintext(&self) -> Vec<u8> {
        TeacherPacket::BroadcastAudioStart {
            request_id: self.request_id,
            sample_rate: BROADCAST_AUDIO_SAMPLE_RATE,
            channels: 1,
        }
        .encode()
    }

    /// Thiết bị đã mở: báo đang có tiếng và gửi AudioStart (không chặn)
    /// tới các máy đủ cap hiện tại. Máy bận khóa ghi hoặc mới ready
    /// giữa phiên sẽ nhận AudioStart ngay trước gói tiếng đầu tiên của
    /// nó trong `on_chunk`, vẫn đúng một lần nhờ `started_ids`.
    fn on_ready(&self) {
        self.active.store(true, Ordering::SeqCst);
        if self.stop_flag.load(Ordering::SeqCst) {
            return;
        }
        let start_plaintext = self.audio_start_plaintext();
        let targets = collect_audio_targets(
            &self.shared,
            self.room_generation,
            self.target_ids.as_ref(),
            None,
        );
        let stop_flag = Arc::clone(&self.stop_flag);
        let started_ids = Arc::clone(&self.started_ids);
        let _ = parallel_map_bounded(targets, BROADCAST_FANOUT_WORKERS, |(id, writer)| {
            if let Ok(mut guard) = writer.try_lock() {
                if stop_flag.load(Ordering::SeqCst) {
                    return;
                }
                let writer_key = Arc::as_ptr(writer) as usize;
                let already = started_ids
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(id)
                    == Some(&writer_key);
                if !already && seal_and_write_locked(&mut guard, &start_plaintext) {
                    started_ids
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(id.clone(), writer_key);
                }
            }
        });
    }

    /// Phát một chunk PCM16 ~100 ms. `try_lock` từng máy: máy đang ghi
    /// hình/gói khác thì bỏ gói tiếng này cho máy đó (đếm dropped),
    /// không chờ và không kéo chậm hình hay các máy còn lại.
    fn on_chunk(&self, timestamp_ms: u64, pcm_bytes: Vec<u8>) {
        if self.stop_flag.load(Ordering::SeqCst) {
            return;
        }
        let seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
        let audio_plaintext = TeacherPacket::BroadcastAudio {
            seq,
            timestamp_ms,
            pcm_bytes,
        }
        .encode();
        if audio_plaintext.len().saturating_add(AEAD_TAG_BYTES) > MAX_FRAME_BYTES {
            self.packets_dropped.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let start_plaintext = self.audio_start_plaintext();
        let targets = collect_audio_targets(
            &self.shared,
            self.room_generation,
            self.target_ids.as_ref(),
            None,
        );
        if targets.is_empty() {
            return;
        }
        let stop_flag = Arc::clone(&self.stop_flag);
        let started_ids = Arc::clone(&self.started_ids);
        // Some(true)=đã gửi, Some(false)=bỏ gói, None=dừng phiên giữa chừng.
        let outcomes = parallel_map_bounded(targets, BROADCAST_FANOUT_WORKERS, |(id, writer)| {
            let Ok(mut guard) = writer.try_lock() else {
                return Some(false);
            };
            // Kiểm tra lại stop SAU khi lấy khóa ghi: AudioStop ghi qua
            // cùng khóa này, gói tiếng lọt sau AudioStop sẽ làm máy
            // phát tiếng của phiên đã dừng.
            if stop_flag.load(Ordering::SeqCst) {
                return None;
            }
            let writer_key = Arc::as_ptr(writer) as usize;
            let already_started = started_ids
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(id)
                == Some(&writer_key);
            if !already_started {
                if !seal_and_write_locked(&mut guard, &start_plaintext) {
                    return Some(false);
                }
                started_ids
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(id.clone(), writer_key);
            }
            Some(seal_and_write_locked(&mut guard, &audio_plaintext))
        });
        for outcome in outcomes {
            match outcome {
                Some(true) => {
                    self.packets_sent.fetch_add(1, Ordering::Relaxed);
                }
                Some(false) => {
                    self.packets_dropped.fetch_add(1, Ordering::Relaxed);
                }
                None => {}
            }
        }
    }

    /// Thu tiếng lỗi giữa chừng (thiết bị bị rút...): báo lỗi, tắt
    /// trạng thái tiếng và gửi AudioStop cho máy đã nhận AudioStart.
    /// Hình chiếu không bị ảnh hưởng.
    fn on_error(&self, message: String) {
        self.active.store(false, Ordering::SeqCst);
        *self.error.lock().unwrap_or_else(|e| e.into_inner()) = message;
        if self.stop_flag.load(Ordering::SeqCst) {
            return;
        }
        let started: HashSet<String> = {
            let mut guard = self.started_ids.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *guard).into_keys().collect()
        };
        if started.is_empty() {
            return;
        }
        let targets: Vec<_> = collect_audio_targets(
            &self.shared,
            self.room_generation,
            self.target_ids.as_ref(),
            None,
        )
        .into_iter()
        .filter(|(id, _)| started.contains(id))
        .collect();
        let stop_pkt = TeacherPacket::BroadcastAudioStop {
            request_id: self.request_id,
        };
        let _ = parallel_map_bounded(targets, BROADCAST_FANOUT_WORKERS, |(_id, writer)| {
            let _ = write_teacher_packet(writer, &stop_pkt);
        });
    }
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
                Arc::clone(&a.adaptive),
                Arc::clone(&a.machine_stats),
                a.audio_enabled,
                a.audio_active.load(Ordering::Relaxed),
                a.audio_error
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone(),
                a.audio_packets_sent.load(Ordering::Relaxed),
                a.audio_packets_dropped.load(Ordering::Relaxed),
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
        adaptive,
        machine_stats,
        audio_enabled,
        audio_active,
        audio_error,
        audio_packets_sent,
        audio_packets_dropped,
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
    let (profile, quality, adaptive_level) = {
        let g = adaptive.lock().unwrap_or_else(|e| e.into_inner());
        (g.profile, g.quality(), g.level)
    };
    let mut machines: Vec<BroadcastMachineStat> = machine_stats.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect();
    machines.sort_by(|a,b| b.dropped.cmp(&a.dropped).then_with(|| a.machine_id.cmp(&b.machine_id)));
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
        profile: profile.as_str().to_string(),
        current_fps: quality.fps,
        jpeg_quality: quality.jpeg_quality,
        max_width: quality.max_w,
        max_height: quality.max_h,
        adaptive_level,
        machines,
        audio_enabled,
        audio_active,
        audio_error,
        audio_packets_sent,
        audio_packets_dropped,
    }
}

pub(super) fn start_broadcast_internal(
    shared: &Arc<ServerShared>,
    req_id: u64,
    source: BroadcastSource,
    mode: u8,
    fps: u8,
    profile: BroadcastProfile,
    targets: Option<&[String]>,
    audio: bool,
    custom_label: Option<&str>,
) -> Result<BroadcastStatusSnapshot, String> {
    if mode != BROADCAST_MODE_LOCKED && mode != BROADCAST_MODE_WINDOW {
        return Err(
            "Chế độ chiếu không hợp lệ (chọn Toàn màn hình khóa hoặc Cửa sổ thu phóng)."
                .to_string(),
        );
    }
    let fps = profile.clamp_fps(fps);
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
            let interval_ms = (1000u32 / u32::from(fps)).clamp(50, 250);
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

    let started_ids: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(compatible.iter().map(|(id, _)| id.clone()).collect()));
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
    let adaptive = Arc::new(Mutex::new(AdaptiveState::new(profile, fps)));
    let machine_stats: Arc<Mutex<std::collections::HashMap<String, BroadcastMachineStat>>> = Arc::new(Mutex::new(std::collections::HashMap::new()));

    // Tiếng chỉ kèm nguồn màn hình giáo viên (thu đầu ra máy GV).
    // Chiếu bài mẫu học sinh mà yêu cầu tiếng: bỏ qua tiếng, chiếu hình
    // như thường và báo rõ trong audio_error thay vì làm hỏng phiên.
    let is_teacher_source = matches!(source, BroadcastSource::Teacher { .. });
    let audio_enabled = audio && is_teacher_source;
    let audio_active = Arc::new(AtomicBool::new(false));
    let audio_error = Arc::new(Mutex::new(if audio && !is_teacher_source {
        "Âm thanh kèm hình chỉ áp dụng khi chiếu màn hình giáo viên; \
         chiếu bài mẫu học sinh không kèm tiếng nên yêu cầu tiếng đã được bỏ qua."
            .to_string()
    } else {
        String::new()
    }));
    let audio_packets_sent = Arc::new(AtomicU64::new(0));
    let audio_packets_dropped = Arc::new(AtomicU64::new(0));
    let audio_started_ids: Arc<Mutex<std::collections::HashMap<String, usize>>> =
        Arc::new(Mutex::new(std::collections::HashMap::new()));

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
            adaptive: Arc::clone(&adaptive),
            started_ids: Arc::clone(&started_ids),
            machine_stats: Arc::clone(&machine_stats),
            audio_enabled,
            audio_active: Arc::clone(&audio_active),
            audio_error: Arc::clone(&audio_error),
            audio_packets_sent: Arc::clone(&audio_packets_sent),
            audio_packets_dropped: Arc::clone(&audio_packets_dropped),
            audio_started_ids: Arc::clone(&audio_started_ids),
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
    let fanout_adaptive = Arc::clone(&adaptive);
    let fanout_stats = Arc::clone(&machine_stats);
    thread::Builder::new()
        .name("qlpm-broadcast-fanout".to_string())
        .spawn(move || {
            // Máy ghi chậm (mạng yếu/treo) bị bỏ qua tạm thời: fan-out
            // join chờ worker chậm nhất mỗi khung, nên một máy ghi
            // 500 ms sẽ kéo cả lớp xuống 2 fps nếu cứ gửi đủ mọi khung.
            let mut slow_until: std::collections::HashMap<String, Instant> =
                std::collections::HashMap::new();
            let _ = fanout_fps;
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
                let total_targets = all_targets.len() as u64;
                let mut skipped_ids: Vec<String> = Vec::new();
                let targets: Vec<_> = all_targets
                    .into_iter()
                    .filter(|(id, _)| {
                        if slow_until.contains_key(id) { skipped_ids.push(id.clone()); false } else { true }
                    })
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
                let current_fps = fanout_adaptive.lock().unwrap_or_else(|e| e.into_inner()).quality().fps;
                let frame_budget = Duration::from_millis((1000u64 / u64::from(current_fps.max(1))) * 2);
                let mut sent_any = false;
                let mut sent_count = 0u64;
                let mut slow_count = 0u64;
                let mut dropped_this_frame = skipped_ids.len() as u64;
                {
                    let mut stats = fanout_stats.lock().unwrap_or_else(|e| e.into_inner());
                    for id in &skipped_ids {
                        stats.entry(id.clone()).or_insert_with(|| BroadcastMachineStat{machine_id:id.clone(),sent:0,dropped:0}).dropped += 1;
                    }
                }
                for (id, ok, elapsed) in outcomes {
                    {
                        let mut stats = fanout_stats.lock().unwrap_or_else(|e| e.into_inner());
                        let e = stats.entry(id.clone()).or_insert_with(|| BroadcastMachineStat{machine_id:id.clone(),sent:0,dropped:0});
                        if ok { e.sent += 1; } else { e.dropped += 1; }
                    }
                    if ok {
                        sent_any = true;
                        sent_count += 1;
                    } else {
                        dropped_this_frame += 1;
                    }
                    if elapsed > frame_budget {
                        slow_count += 1;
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
                fanout_adaptive.lock().unwrap_or_else(|e| e.into_inner()).observe(sent_count, dropped_this_frame, slow_count, total_targets);
            }
        })
        .map_err(|e| format!("Không khởi chạy được luồng phát chiếu: {e}"))?;

    // Teacher Broadcast: spawn capture thread encoding once per tick.
    if matches!(source, BroadcastSource::Teacher { .. }) {
        let cap_shared = Arc::clone(shared);
        let cap_stop = Arc::clone(&stop_flag);
        let cap_adaptive = Arc::clone(&adaptive);
        thread::Builder::new()
            .name("qlpm-broadcast-capture".to_string())
            .spawn(move || {
                let mut capturer = TeacherScreenCapturer::new();
                while !cap_stop.load(Ordering::SeqCst)
                    && !cap_shared.shutdown.load(Ordering::SeqCst)
                {
                    let started = Instant::now();
                    let quality = cap_adaptive.lock().unwrap_or_else(|e| e.into_inner()).quality();
                    let frame_interval = Duration::from_millis((1000u64 / u64::from(quality.fps.max(1))).max(50));
                    if let Ok((w, h, jpeg)) = capturer.capture_monitor_jpeg(
                        monitor_index,
                        quality.max_w,
                        quality.max_h,
                        quality.jpeg_quality,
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

    // Luồng thu tiếng đầu ra máy GV (WASAPI loopback). Lỗi thiết bị
    // không làm hỏng phiên chiếu: ghi vào audio_error, hình vẫn chạy.
    if audio_enabled {
        let fanout = AudioFanout {
            shared: Arc::clone(shared),
            stop_flag: Arc::clone(&stop_flag),
            room_generation: room.generation,
            target_ids: target_set.clone(),
            request_id: req_id,
            active: Arc::clone(&audio_active),
            error: Arc::clone(&audio_error),
            packets_sent: Arc::clone(&audio_packets_sent),
            packets_dropped: Arc::clone(&audio_packets_dropped),
            started_ids: Arc::clone(&audio_started_ids),
            next_seq: Arc::new(AtomicU64::new(1)),
        };
        let audio_stop = Arc::clone(&stop_flag);
        let spawn_result = thread::Builder::new()
            .name("qlpm-broadcast-audio".to_string())
            .spawn(move || {
                let ready_fanout = fanout.clone();
                let chunk_fanout = fanout.clone();
                let mut on_ready = move || ready_fanout.on_ready();
                let mut sink = move |timestamp_ms: u64, pcm_bytes: Vec<u8>| {
                    chunk_fanout.on_chunk(timestamp_ms, pcm_bytes);
                };
                match crate::audio_capture::capture_loopback(
                    &audio_stop,
                    &mut on_ready,
                    &mut sink,
                ) {
                    Ok(()) => fanout.active.store(false, Ordering::SeqCst),
                    Err(message) => fanout.on_error(message),
                }
            });
        if let Err(e) = spawn_result {
            *audio_error.lock().unwrap_or_else(|err| err.into_inner()) =
                format!("Không khởi chạy được luồng thu tiếng: {e}");
        }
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
        // stop_flag trước tiên: luồng thu tiếng thoát vòng lặp và gói
        // tiếng đang chờ khóa ghi sẽ tự bỏ qua sau khi thấy cờ này.
        prev.stop_flag.store(true, Ordering::SeqCst);
        prev.audio_active.store(false, Ordering::SeqCst);
        if prev.audio_enabled {
            // AudioStop trước BroadcastStop, chỉ tới máy đã nhận
            // AudioStart của phiên này.
            let started: HashSet<String> = {
                let mut guard = prev
                    .audio_started_ids
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                std::mem::take(&mut *guard).into_keys().collect()
            };
            if !started.is_empty() {
                let audio_targets: Vec<_> = collect_audio_targets(
                    shared,
                    prev.room_generation,
                    prev.target_ids.as_ref(),
                    prev.source_machine_id.as_deref(),
                )
                .into_iter()
                .filter(|(id, _)| started.contains(id))
                .collect();
                let audio_stop_pkt = TeacherPacket::BroadcastAudioStop {
                    request_id: req_id,
                };
                let _ = parallel_map_bounded(
                    audio_targets,
                    BROADCAST_FANOUT_WORKERS,
                    |(_id, writer)| {
                        let _ = write_teacher_packet(writer, &audio_stop_pkt);
                    },
                );
            }
        }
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
                // Khôi phục thumbnail sau chiếu bài mẫu ở 480x270 q70
                // (thay 320x180 q60): hover phóng to đỡ mờ, băng thông
                // 40 máy/2,5 s vẫn chỉ ~0,5-0,7 MB/s. Lưu ý cho phần UI:
                // hover xem trước nên xin khung HD thật qua
                // POST /api/action/stream-mode?mode=hd&targets=<id>
                // (1280x720 q72, agent gửi ngay 1 khung + nhịp 700 ms)
                // sau ~300 ms hover ổn định, và mode=thumb khi rời hover
                // để máy không kẹt ở HD; chỉ phóng to CSS ảnh 320px sẽ
                // luôn mờ. Preset mặc định tương ứng ở http_api
                // (stream-mode thumb) và agent DEFAULT_THUMB_* nên đồng
                // bộ 480x270 q70 khi sửa các file đó.
                let _ = write_teacher_packet(
                    &writer,
                    &TeacherPacket::SetStreamMode {
                        request_id: req_id,
                        hd: false,
                        width: 480,
                        height: 270,
                        interval_ms: 2500,
                        quality: 70,
                    },
                );
            }
        }
    }

    BroadcastStatusSnapshot::inactive()
}

#[cfg(test)]
mod adaptive_tests {
    use super::*;
    #[test]
    fn profile_fps_ranges() {
        assert_eq!(BroadcastProfile::Slide.clamp_fps(99), 15);
        assert_eq!(BroadcastProfile::Video.clamp_fps(10), 15);
        assert_eq!(BroadcastProfile::Video.clamp_fps(99), 20);
        assert_eq!(BroadcastProfile::parse("video"), Some(BroadcastProfile::Video));
        assert_eq!(BroadcastProfile::parse(""), None);
    }
    #[test]
    fn video_quality_ladder_lowers_fps_resolution_quality() {
        let hi = video_quality_level(0, 20);
        let lo = video_quality_level(4, 20);
        assert_eq!((hi.fps, hi.max_w), (20, 1280));
        assert!(lo.fps < hi.fps && lo.max_w < hi.max_w && lo.jpeg_quality < hi.jpeg_quality);
    }
    #[test]
    fn adaptive_downgrades_on_drops_and_recovers_slowly() {
        let mut a = AdaptiveState::new(BroadcastProfile::Video, 20);
        a.window_started = Instant::now() - Duration::from_secs(3);
        a.observe(10, 10, 0, 40);
        assert_eq!(a.level, 1);
        for _ in 0..3 {
            a.window_started = Instant::now() - Duration::from_secs(3);
            a.observe(100, 0, 0, 40);
        }
        assert_eq!(a.level, 0);
    }
    #[test]
    fn slide_profile_never_adapts() {
        let mut a = AdaptiveState::new(BroadcastProfile::Slide, 10);
        a.window_started = Instant::now() - Duration::from_secs(3);
        a.observe(0, 100, 40, 40);
        assert_eq!(a.level, 0);
        assert_eq!(a.quality().fps, 10);
    }
}
