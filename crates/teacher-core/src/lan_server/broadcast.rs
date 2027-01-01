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
//! - Hồ sơ H.264 24–30 fps (chỉ nguồn màn hình giáo viên): chụp BGRA
//!   một lần, mã hóa H.264 Baseline bằng Media Foundation của Windows
//!   (`qlpm_common::h264`) cho máy quảng bá khả năng giải mã, đồng
//!   thời nén JPEG dự phòng từ cùng khung cho máy cũ/yếu/không hỗ trợ
//!   trong cùng phiên. Máy lỡ khung thường chờ khung khóa kế tiếp
//!   (ép IDR khi máy mới vào/lỡ khung, tối đa 1 lần/giây) thay vì
//!   nhận hình vỡ. Bộ mã hóa lỗi/không có thì cả phiên rơi về JPEG
//!   Video và trạng thái báo rõ `codec="jpeg-fallback"` kèm lý do.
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
use qlpm_common::h264::{H264Config, H264Encoder};
use qlpm_common::wire::{
    AGENT_CAP_BROADCAST_AUDIO, AGENT_CAP_BROADCAST_H264, AGENT_CAP_BROADCAST_VIEWER,
    BROADCAST_AUDIO_SAMPLE_RATE, BROADCAST_MODE_LOCKED, BROADCAST_MODE_WINDOW,
};
use std::sync::Condvar;

const BROADCAST_MAX_W: u16 = 1280;
const BROADCAST_MAX_H: u16 = 720;
const BROADCAST_JPEG_QUALITY: u8 = 64;
const BROADCAST_FANOUT_WORKERS: usize = 16;

/// Hồ sơ chiếu giáo viên chọn: Slide tiết kiệm băng thông (mặc định),
/// Video mượt JPEG 15-20 fps, hoặc H.264 thật 24-30 fps (Media
/// Foundation, JPEG dự phòng cho máy không hỗ trợ). Cả Video và
/// H.264 tự điều tiết khi quá tải.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BroadcastProfile {
    Slide,
    Video,
    H264,
}
impl BroadcastProfile {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Slide => "slide",
            Self::Video => "video",
            Self::H264 => "h264",
        }
    }
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "slide" | "tiet-kiem" | "tiết kiệm" => Some(Self::Slide),
            "video" | "muot" | "mượt" => Some(Self::Video),
            "h264" | "h.264" => Some(Self::H264),
            _ => None,
        }
    }
    pub fn clamp_fps(self, fps: u8) -> u8 {
        match self {
            Self::Slide => fps.clamp(4, 15),
            Self::Video => fps.clamp(15, 20),
            Self::H264 => fps.clamp(24, 30),
        }
    }
    pub fn default_fps(self) -> u8 {
        match self {
            Self::Slide => 10,
            Self::Video => 18,
            Self::H264 => 24,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BroadcastQuality {
    pub fps: u8,
    pub max_w: u16,
    pub max_h: u16,
    pub jpeg_quality: u8,
    pub bitrate_kbps: u32,
}
/// Thang điều tiết Video: hạ dần nhịp -> chất lượng -> độ phân giải.
fn video_quality_level(level: usize, requested_fps: u8) -> BroadcastQuality {
    match level {
        0 => BroadcastQuality {
            fps: requested_fps.clamp(15, 20),
            max_w: 1280,
            max_h: 720,
            jpeg_quality: 62,
            bitrate_kbps: 0,
        },
        1 => BroadcastQuality {
            fps: 15,
            max_w: 1280,
            max_h: 720,
            jpeg_quality: 56,
            bitrate_kbps: 0,
        },
        2 => BroadcastQuality {
            fps: 15,
            max_w: 1024,
            max_h: 576,
            jpeg_quality: 52,
            bitrate_kbps: 0,
        },
        3 => BroadcastQuality {
            fps: 12,
            max_w: 960,
            max_h: 540,
            jpeg_quality: 48,
            bitrate_kbps: 0,
        },
        _ => BroadcastQuality {
            fps: 10,
            max_w: 854,
            max_h: 480,
            jpeg_quality: 44,
            bitrate_kbps: 0,
        },
    }
}
const VIDEO_MAX_LEVEL: usize = 4;
/// Thang điều tiết H.264: hạ bitrate -> nhịp -> độ phân giải.
/// Bậc 0 ở 24 fps là 2,4 Mbps/máy (30 máy ~72 Mbps, 40 máy ~96 Mbps
/// cộng tiếng ~0,35 Mbps/máy), thấp hơn nhiều lần JPEG Video cùng
/// độ mượt; bậc cuối 12 fps 854x480 0,6 Mbps cho mạng yếu/máy yếu.
/// `jpeg_quality` là chất lượng JPEG dự phòng đi kèm cùng bậc.
fn h264_quality_level(level: usize, requested_fps: u8) -> BroadcastQuality {
    match level {
        0 => {
            let fps = requested_fps.clamp(24, 30);
            BroadcastQuality {
                fps,
                max_w: 1280,
                max_h: 720,
                jpeg_quality: 56,
                bitrate_kbps: if fps >= 30 { 3000 } else { 2400 },
            }
        }
        1 => BroadcastQuality {
            fps: 24,
            max_w: 1280,
            max_h: 720,
            jpeg_quality: 52,
            bitrate_kbps: 2000,
        },
        2 => BroadcastQuality {
            fps: 20,
            max_w: 1024,
            max_h: 576,
            jpeg_quality: 50,
            bitrate_kbps: 1400,
        },
        3 => BroadcastQuality {
            fps: 15,
            max_w: 960,
            max_h: 540,
            jpeg_quality: 46,
            bitrate_kbps: 900,
        },
        _ => BroadcastQuality {
            fps: 12,
            max_w: 854,
            max_h: 480,
            jpeg_quality: 42,
            bitrate_kbps: 600,
        },
    }
}
#[derive(Debug, Clone)]
struct AdaptiveState {
    profile: BroadcastProfile,
    requested_fps: u8,
    level: usize,
    good_windows: u8,
    window_started: Instant,
    window_sent: u64,
    window_dropped: u64,
    window_slow: u64,
    window_targets: u64,
}
impl AdaptiveState {
    fn new(profile: BroadcastProfile, fps: u8) -> Self {
        Self {
            profile,
            requested_fps: fps,
            level: 0,
            good_windows: 0,
            window_started: Instant::now(),
            window_sent: 0,
            window_dropped: 0,
            window_slow: 0,
            window_targets: 0,
        }
    }
    fn quality(&self) -> BroadcastQuality {
        match self.profile {
            BroadcastProfile::Slide => BroadcastQuality {
                fps: self.requested_fps,
                max_w: BROADCAST_MAX_W,
                max_h: BROADCAST_MAX_H,
                jpeg_quality: BROADCAST_JPEG_QUALITY,
                bitrate_kbps: 0,
            },
            BroadcastProfile::Video => video_quality_level(self.level, self.requested_fps),
            BroadcastProfile::H264 => h264_quality_level(self.level, self.requested_fps),
        }
    }
    /// Hạ ngay một bậc (bộ mã hóa H.264 quá tải CPU kéo dài), không
    /// chờ cửa sổ đánh giá mạng 2 giây.
    fn downgrade_now(&mut self) {
        if self.profile != BroadcastProfile::Slide && self.level < VIDEO_MAX_LEVEL {
            self.level += 1;
        }
        self.good_windows = 0;
        self.window_started = Instant::now();
        self.window_sent = 0;
        self.window_dropped = 0;
        self.window_slow = 0;
        self.window_targets = 0;
    }
    /// Ghi kết quả một khung; mỗi ~2 giây đánh giá: rớt >15% hoặc nhiều
    /// máy ghi chậm -> hạ một bậc; 3 cửa sổ tốt liên tiếp -> tăng một bậc.
    fn observe(&mut self, sent: u64, dropped: u64, slow: u64, targets: u64) {
        self.window_sent += sent;
        self.window_dropped += dropped;
        self.window_slow += slow;
        self.window_targets = self.window_targets.max(targets);
        if self.profile == BroadcastProfile::Slide
            || self.window_started.elapsed() < Duration::from_secs(2)
        {
            return;
        }
        let total = self.window_sent + self.window_dropped;
        let drop_ratio = if total == 0 {
            0.0
        } else {
            self.window_dropped as f64 / total as f64
        };
        let slow_threshold = (self.window_targets / 5).max(2);
        if total > 0 && (drop_ratio > 0.15 || self.window_slow >= slow_threshold) {
            if self.level < VIDEO_MAX_LEVEL {
                self.level += 1;
            }
            self.good_windows = 0;
        } else if total > 0 && drop_ratio < 0.03 && self.window_slow == 0 {
            self.good_windows = self.good_windows.saturating_add(1);
            if self.good_windows >= 3 && self.level > 0 {
                self.level -= 1;
                self.good_windows = 0;
            }
        } else {
            self.good_windows = 0;
        }
        self.window_started = Instant::now();
        self.window_sent = 0;
        self.window_dropped = 0;
        self.window_slow = 0;
        self.window_targets = 0;
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BroadcastMachineStat {
    pub machine_id: String,
    pub sent: u64,
    pub dropped: u64,
    pub codec: String,
}
impl Default for BroadcastMachineStat {
    fn default() -> Self {
        Self {
            machine_id: String::new(),
            sent: 0,
            dropped: 0,
            codec: "jpeg".to_string(),
        }
    }
}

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
    /// Codec hình thực tế đang phát: "jpeg", "h264" hoặc
    /// "jpeg-fallback" (chọn H.264 nhưng bộ mã hóa lỗi/không có, hoặc
    /// chiếu bài mẫu học sinh). Giao diện hiện rõ, không giấu dự phòng.
    pub codec: String,
    /// Lý do rơi về JPEG (rỗng khi H.264 chạy bình thường).
    pub codec_error: String,
    /// Bitrate H.264 hiện tại (kbps/máy); 0 khi phát JPEG.
    pub bitrate_kbps: u32,
    /// Số máy đang nhận H.264 và số máy nhận JPEG dự phòng trong
    /// phiên H.264 (máy cũ/thiếu bộ giải mã/đã báo lỗi giải mã).
    pub h264_count: usize,
    pub jpeg_fallback_count: usize,
    /// Tổng byte hình đã ghi tới các máy (cộng theo máy, chưa gồm
    /// tiếng) để giao diện/phiếu đo tính Mbps thực tế; tách riêng
    /// phần H.264 và JPEG dự phòng.
    pub bytes_sent: u64,
    pub h264_bytes_sent: u64,
    pub jpeg_bytes_sent: u64,
    pub keyframes_sent: u64,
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
            codec: "jpeg".to_string(),
            codec_error: String::new(),
            bitrate_kbps: 0,
            h264_count: 0,
            jpeg_fallback_count: 0,
            bytes_sent: 0,
            h264_bytes_sent: 0,
            jpeg_bytes_sent: 0,
            keyframes_sent: 0,
        }
    }

    pub fn to_json(&self) -> String {
        let machines = self
            .machines
            .iter()
            .map(|m| {
                format!(
                    r#"{{"machine_id":"{}","sent":{},"dropped":{},"codec":"{}"}}"#,
                    json_escape(&m.machine_id),
                    m.sent,
                    m.dropped,
                    json_escape(&m.codec)
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        format!(
            r#"{{"active":{},"kind":"{}","mode":{},"monitor_index":{},"source_machine_id":"{}","label":"{}","fps":{},"target_count":{},"compatible_count":{},"unsupported_count":{},"frames_sent":{},"frames_dropped":{},"profile":"{}","current_fps":{},"jpeg_quality":{},"max_width":{},"max_height":{},"adaptive_level":{},"machines":[{}],"audio_enabled":{},"audio_active":{},"audio_error":"{}","audio_packets_sent":{},"audio_packets_dropped":{},"codec":"{}","codec_error":"{}","bitrate_kbps":{},"h264_count":{},"jpeg_fallback_count":{},"bytes_sent":{},"h264_bytes_sent":{},"jpeg_bytes_sent":{},"keyframes_sent":{}}}"#,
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
            self.frames_dropped,
            json_escape(&self.profile),
            self.current_fps,
            self.jpeg_quality,
            self.max_width,
            self.max_height,
            self.adaptive_level,
            machines,
            self.audio_enabled,
            self.audio_active,
            json_escape(&self.audio_error),
            self.audio_packets_sent,
            self.audio_packets_dropped,
            json_escape(&self.codec),
            json_escape(&self.codec_error),
            self.bitrate_kbps,
            self.h264_count,
            self.jpeg_fallback_count,
            self.bytes_sent,
            self.h264_bytes_sent,
            self.jpeg_bytes_sent,
            self.keyframes_sent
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

pub(super) struct PendingH264Frame {
    timestamp_ms: u64,
    keyframe: bool,
    data: Arc<Vec<u8>>,
    config: H264Config,
    sequence_header: Vec<u8>,
    config_version: u64,
}

struct PendingBroadcastFrame {
    width: u16,
    height: u16,
    /// JPEG của cùng khung hình (toàn bộ phiên Slide/Video, hoặc dự
    /// phòng đi kèm H.264 cho máy không hỗ trợ). `None` khi phiên
    /// H.264 không cần JPEG cho khung này.
    jpeg: Option<BroadcastJpegPayload>,
    h264: Option<PendingH264Frame>,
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
    profile: BroadcastProfile,
    /// `request_id` riêng của `BroadcastH264Start` để nhận diện ack
    /// lỗi giải mã và chuyển đúng máy đó sang JPEG dự phòng.
    h264_ack_id: u64,
    h264_fallback_ids: Arc<Mutex<HashSet<String>>>,
    force_keyframe: Arc<AtomicBool>,
    need_jpeg_fallback: Arc<AtomicBool>,
    codec: Arc<Mutex<String>>,
    codec_error: Arc<Mutex<String>>,
    bytes_sent: Arc<AtomicU64>,
    h264_bytes_sent: Arc<AtomicU64>,
    jpeg_bytes_sent: Arc<AtomicU64>,
    keyframes_sent: Arc<AtomicU64>,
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
        self.enqueue(
            PendingBroadcastFrame {
                width,
                height,
                jpeg: Some(payload),
                h264: None,
            },
            &dropped,
        );
    }

    /// Nạp một khung H.264 kèm JPEG dự phòng tùy chọn của cùng khung
    /// hình. Không bỏ khung tĩnh ở đây (luồng chụp đã bỏ khung BGRA
    /// không đổi; khung P tĩnh của H.264 cũng rất nhỏ).
    pub(super) fn submit_h264_frame(
        &self,
        width: u16,
        height: u16,
        jpeg_bytes: Option<Arc<Vec<u8>>>,
        h264: PendingH264Frame,
    ) {
        let dropped = {
            let guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
            let Some(a) = guard.as_ref() else {
                return;
            };
            Arc::clone(&a.frames_dropped)
        };
        // Khung JPEG dự phòng đi kèm cũng là khung mới nhất cho máy
        // mới vào: xóa dấu tĩnh để nhịp JPEG kế tiếp không bị giữ.
        *self.last_frame.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.enqueue(
            PendingBroadcastFrame {
                width,
                height,
                jpeg: jpeg_bytes.map(BroadcastJpegPayload::Owned),
                h264: Some(h264),
            },
            &dropped,
        );
    }

    fn enqueue(&self, frame: PendingBroadcastFrame, dropped: &Arc<AtomicU64>) {
        let replaced = {
            let mut slot = self.frame_slot.lock().unwrap_or_else(|e| e.into_inner());
            slot.replace(frame)
        };
        if let Some(replaced) = replaced {
            dropped.fetch_add(1, Ordering::Relaxed);
            if replaced.h264.is_some() {
                // Khung H.264 bị mailbox thay trước khi phát: mọi máy
                // H.264 lỡ một khung thường, ép khung khóa kế tiếp để
                // chuỗi tham chiếu khôi phục ngay.
                let guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(a) = guard.as_ref() {
                    a.force_keyframe.store(true, Ordering::SeqCst);
                }
            }
        }
        self.frame_cv.notify_one();
    }

    /// Ack của `BroadcastH264Start`: lỗi thì máy đó nhận JPEG dự
    /// phòng từ khung kế tiếp; thành công (cấu hình mới) thì gỡ khỏi
    /// danh sách dự phòng. Ack khác (chiếu/tiếng/lệnh thường) bỏ qua.
    pub(super) fn note_h264_ack(&self, machine_id: &str, request_id: u64, ok: bool, summary: &str) {
        let guard = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(a) = guard.as_ref() else {
            return;
        };
        if request_id != a.h264_ack_id {
            return;
        }
        let mut fallback = a
            .h264_fallback_ids
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if ok {
            fallback.remove(machine_id);
        } else {
            fallback.insert(machine_id.to_string());
            a.need_jpeg_fallback.store(true, Ordering::SeqCst);
            let _ = summary;
        }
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
            if !a
                .started_ids
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(machine_id.to_string())
            {
                return;
            }
            // Máy mới vào giữa lúc slide đứng yên: xóa dấu khung tĩnh để
            // nhịp chụp kế tiếp (≤100 ms) gửi khung ngay thay vì chờ nhịp
            // giữ ~1 fps. Máy đang xem nhận lại JPEG trùng hệt sẽ tự bỏ
            // qua theo hash phía viewer, không chớp hình.
            *self.last_frame.lock().unwrap_or_else(|e| e.into_inner()) = None;
            if a.profile == BroadcastProfile::H264 {
                // Máy mới vào giữa phiên H.264: ép khung khóa (tối đa
                // 1 lần/giây phía luồng chụp) và chuẩn bị JPEG dự
                // phòng trong lúc chờ khung khóa.
                a.force_keyframe.store(true, Ordering::SeqCst);
                a.need_jpeg_fallback.store(true, Ordering::SeqCst);
            }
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
) -> (Vec<(String, Arc<Mutex<StationWriter>>, u32)>, usize) {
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
) -> (Vec<(String, Arc<Mutex<StationWriter>>, u32)>, usize) {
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
            compatible.push((
                st.machine_id.clone(),
                Arc::clone(&st.writer),
                st.agent_capabilities,
            ));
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
) -> Vec<(String, Arc<Mutex<StationWriter>>, u32)> {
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
        let _ = parallel_map_bounded(targets, BROADCAST_FANOUT_WORKERS, |(id, writer, _caps)| {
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
        let outcomes =
            parallel_map_bounded(targets, BROADCAST_FANOUT_WORKERS, |(id, writer, _caps)| {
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
        .filter(|(id, _, _)| started.contains(id))
        .collect();
        let stop_pkt = TeacherPacket::BroadcastAudioStop {
            request_id: self.request_id,
        };
        let _ = parallel_map_bounded(targets, BROADCAST_FANOUT_WORKERS, |(_id, writer, _caps)| {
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
                a.profile,
                a.codec.lock().unwrap_or_else(|e| e.into_inner()).clone(),
                a.codec_error
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone(),
                a.h264_fallback_ids
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone(),
                a.bytes_sent.load(Ordering::Relaxed),
                a.h264_bytes_sent.load(Ordering::Relaxed),
                a.jpeg_bytes_sent.load(Ordering::Relaxed),
                a.keyframes_sent.load(Ordering::Relaxed),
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
        profile,
        codec,
        codec_error,
        h264_fallback_ids,
        bytes_sent,
        h264_bytes_sent,
        jpeg_bytes_sent,
        keyframes_sent,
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
    let (quality, adaptive_level) = {
        let g = adaptive.lock().unwrap_or_else(|e| e.into_inner());
        (g.quality(), g.level)
    };
    let h264_count = if codec == "h264" {
        compat
            .iter()
            .filter(|(id, _, caps)| {
                caps & AGENT_CAP_BROADCAST_H264 != 0 && !h264_fallback_ids.contains(id)
            })
            .count()
    } else {
        0
    };
    let jpeg_fallback_count = if profile == BroadcastProfile::H264 {
        compat.len().saturating_sub(h264_count)
    } else {
        0
    };
    let mut machines: Vec<BroadcastMachineStat> = machine_stats
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .cloned()
        .collect();
    machines.sort_by(|a, b| {
        b.dropped
            .cmp(&a.dropped)
            .then_with(|| a.machine_id.cmp(&b.machine_id))
    });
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
        bitrate_kbps: if codec == "h264" {
            quality.bitrate_kbps
        } else {
            0
        },
        codec,
        codec_error,
        h264_count,
        jpeg_fallback_count,
        bytes_sent,
        h264_bytes_sent,
        jpeg_bytes_sent,
        keyframes_sent,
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
) -> Result<BroadcastStatusSnapshot, DispatchError> {
    if mode != BROADCAST_MODE_LOCKED && mode != BROADCAST_MODE_WINDOW {
        return Err(DispatchError::message_only(
            "Chế độ chiếu không hợp lệ (chọn Toàn màn hình khóa hoặc Cửa sổ thu phóng).",
        ));
    }
    // Chiếu giữa ca kiểm tra chiếm màn hình làm bài và ghi vi phạm
    // chuyển cửa sổ oan: chặn tới máy thuộc ca chưa thu đủ/phòng chờ
    // (kể cả máy nguồn khi chiếu bài bạn), máy ngoài ca vẫn chiếu được.
    {
        let mut effective: Option<Vec<String>> = targets.map(|list| list.to_vec());
        if let (Some(list), BroadcastSource::Student { machine_id }) = (&mut effective, &source) {
            if !list.contains(machine_id) {
                list.push(machine_id.clone());
            }
        }
        super::dispatch::ensure_no_exam_conflict(shared, effective.as_deref(), "chiếu màn hình")?;
    }
    if super::update::update_running(shared) {
        return Err("Đang cập nhật máy học sinh, chưa chiếu được. Thầy chờ cập nhật xong hoặc hủy đợt cập nhật.".into());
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
                    return Err(DispatchError::message_only(format!(
                        "Máy nguồn '{machine_id}' không đang kết nối."
                    )));
                };
                if !st.ready || st.room_generation != room.generation {
                    return Err(DispatchError::message_only(format!(
                        "Máy nguồn '{machine_id}' chưa sẵn sàng."
                    )));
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

    let started_ids: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(
        compatible.iter().map(|(id, _, _)| id.clone()).collect(),
    ));
    let start_pkt = TeacherPacket::BroadcastStart {
        request_id: req_id,
        mode,
        label: label.clone(),
        fps,
    };
    let _ = parallel_map_bounded(
        compatible,
        BROADCAST_FANOUT_WORKERS,
        |(_id, writer, _caps)| {
            let _ = write_teacher_packet(writer, &start_pkt);
        },
    );

    let stop_flag = Arc::new(AtomicBool::new(false));
    let frames_sent = Arc::new(AtomicU64::new(0));
    let frames_dropped = Arc::new(AtomicU64::new(0));
    let next_seq = Arc::new(AtomicU64::new(1));
    let is_teacher_source = matches!(source, BroadcastSource::Teacher { .. });
    // H.264 chỉ mã hóa từ màn hình giáo viên; chiếu bài mẫu học sinh
    // chuyển tiếp JPEG gốc như cũ và báo rõ là JPEG dự phòng.
    let effective_profile = if profile == BroadcastProfile::H264 && !is_teacher_source {
        BroadcastProfile::Video
    } else {
        profile
    };
    let adaptive = Arc::new(Mutex::new(AdaptiveState::new(effective_profile, fps)));
    let machine_stats: Arc<Mutex<std::collections::HashMap<String, BroadcastMachineStat>>> =
        Arc::new(Mutex::new(std::collections::HashMap::new()));
    let h264_ack_id = req_id | (1u64 << 62);
    let h264_fallback_ids: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
    let force_keyframe = Arc::new(AtomicBool::new(true));
    let need_jpeg_fallback = Arc::new(AtomicBool::new(true));
    let codec = Arc::new(Mutex::new(
        if profile == BroadcastProfile::H264 && is_teacher_source {
            "h264".to_string()
        } else if profile == BroadcastProfile::H264 {
            "jpeg-fallback".to_string()
        } else {
            "jpeg".to_string()
        },
    ));
    let codec_error = Arc::new(Mutex::new(
        if profile == BroadcastProfile::H264 && !is_teacher_source {
            "H.264 chỉ áp dụng khi chiếu màn hình giáo viên; chiếu bài mẫu học sinh \
             chuyển tiếp JPEG gốc nên phiên này dùng JPEG dự phòng."
                .to_string()
        } else {
            String::new()
        },
    ));
    let bytes_sent = Arc::new(AtomicU64::new(0));
    let h264_bytes_sent = Arc::new(AtomicU64::new(0));
    let jpeg_bytes_sent = Arc::new(AtomicU64::new(0));
    let keyframes_sent = Arc::new(AtomicU64::new(0));

    // Tiếng chỉ kèm nguồn màn hình giáo viên (thu đầu ra máy GV).
    // Chiếu bài mẫu học sinh mà yêu cầu tiếng: bỏ qua tiếng, chiếu hình
    // như thường và báo rõ trong audio_error thay vì làm hỏng phiên.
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
            profile,
            h264_ack_id,
            h264_fallback_ids: Arc::clone(&h264_fallback_ids),
            force_keyframe: Arc::clone(&force_keyframe),
            need_jpeg_fallback: Arc::clone(&need_jpeg_fallback),
            codec: Arc::clone(&codec),
            codec_error: Arc::clone(&codec_error),
            bytes_sent: Arc::clone(&bytes_sent),
            h264_bytes_sent: Arc::clone(&h264_bytes_sent),
            jpeg_bytes_sent: Arc::clone(&jpeg_bytes_sent),
            keyframes_sent: Arc::clone(&keyframes_sent),
        });
    }

    // Spawn single fan-out thread: encodes each plaintext ONCE (JPEG
    // and/or H.264 of the same captured frame) and uses try_lock()
    // across ready compatible stations so slow peers never block fast
    // ones. Per machine it picks H.264 only for agents advertising a
    // real decoder that have not reported a decode error; every other
    // machine gets the JPEG fallback of the same frame.
    let fanout_shared = Arc::clone(shared);
    let fanout_stop = Arc::clone(&stop_flag);
    let fanout_sent = Arc::clone(&frames_sent);
    let fanout_dropped = Arc::clone(&frames_dropped);
    let fanout_seq = Arc::clone(&next_seq);
    let fanout_targets = target_set.clone();
    let fanout_exclude = source_machine_id.clone();
    let fanout_gen = room.generation;
    let fanout_adaptive = Arc::clone(&adaptive);
    let fanout_stats = Arc::clone(&machine_stats);
    let fanout_fallback = Arc::clone(&h264_fallback_ids);
    let fanout_force_keyframe = Arc::clone(&force_keyframe);
    let fanout_need_jpeg = Arc::clone(&need_jpeg_fallback);
    let fanout_bytes = Arc::clone(&bytes_sent);
    let fanout_h264_bytes = Arc::clone(&h264_bytes_sent);
    let fanout_jpeg_bytes = Arc::clone(&jpeg_bytes_sent);
    let fanout_keyframes = Arc::clone(&keyframes_sent);
    thread::Builder::new()
        .name("qlpm-broadcast-fanout".to_string())
        .spawn(move || {
            #[derive(Clone, Copy, PartialEq, Eq)]
            enum SendKind {
                Jpeg,
                H264 { send_start: bool },
            }
            // Máy ghi chậm (mạng yếu/treo) bị bỏ qua tạm thời: fan-out
            // join chờ worker chậm nhất mỗi khung, nên một máy ghi
            // 500 ms sẽ kéo cả lớp xuống 2 fps nếu cứ gửi đủ mọi khung.
            let mut slow_until: std::collections::HashMap<String, Instant> =
                std::collections::HashMap::new();
            // Máy đã nhận BroadcastH264Start của cấu hình hiện tại,
            // theo danh tính writer (kết nối lại là writer mới).
            let mut h264_started: std::collections::HashMap<String, (usize, u64)> =
                std::collections::HashMap::new();
            // Máy H.264 đã lỡ khung thường: chỉ gửi lại từ khung khóa.
            let mut h264_needs_keyframe: HashSet<String> = HashSet::new();
            let mut last_h264_config_version: u64 = 0;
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
                let jpeg_plaintext = frame.jpeg.as_ref().map(|payload| {
                    TeacherPacket::BroadcastFrame {
                        seq,
                        width: frame.width,
                        height: frame.height,
                        jpeg_bytes: payload.as_slice().to_vec(),
                    }
                    .encode()
                });
                let h264_plaintext = frame.h264.as_ref().map(|h264| {
                    TeacherPacket::BroadcastH264Frame {
                        seq,
                        timestamp_ms: h264.timestamp_ms,
                        width: h264.config.width,
                        height: h264.config.height,
                        keyframe: h264.keyframe,
                        data: h264.data.as_ref().clone(),
                    }
                    .encode()
                });
                let h264_start_plaintext = frame.h264.as_ref().map(|h264| {
                    TeacherPacket::BroadcastH264Start {
                        request_id: h264_ack_id,
                        width: h264.config.width,
                        height: h264.config.height,
                        fps: h264.config.fps,
                        bitrate_kbps: h264.config.bitrate_kbps,
                        sequence_header: h264.sequence_header.clone(),
                    }
                    .encode()
                });
                let oversized = [&jpeg_plaintext, &h264_plaintext, &h264_start_plaintext]
                    .into_iter()
                    .flatten()
                    .any(|p| p.len().saturating_add(AEAD_TAG_BYTES) > MAX_FRAME_BYTES);
                if oversized || (jpeg_plaintext.is_none() && h264_plaintext.is_none()) {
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
                // Máy đã ngắt kết nối: quên trạng thái H.264 đã gửi
                // cấu hình, tránh máy kết nối lại (writer mới có thể
                // trùng địa chỉ bộ nhớ cũ) bị coi là đã nhận cấu hình
                // rồi chỉ nhận khung thường mà không có H264Start.
                {
                    let present: HashSet<&str> =
                        all_targets.iter().map(|(id, _, _)| id.as_str()).collect();
                    h264_started.retain(|id, _| present.contains(id.as_str()));
                    h264_needs_keyframe.retain(|id| present.contains(id.as_str()));
                }
                // Đổi cấu hình H.264 (độ phân giải/fps): cho máy từng
                // báo lỗi giải mã thử lại với cấu hình mới; lỗi nữa thì
                // ack lỗi đưa máy về JPEG dự phòng như cũ.
                if frame.h264.is_some()
                    && last_h264_config_version != 0
                    && frame.h264.as_ref().map(|h| h.config_version)
                        != Some(last_h264_config_version)
                {
                    fanout_fallback
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clear();
                }
                if let Some(h264) = frame.h264.as_ref() {
                    last_h264_config_version = h264.config_version;
                }
                let total_targets = all_targets.len() as u64;
                let fallback_ids = fanout_fallback
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                let h264_keyframe = frame.h264.as_ref().map(|h| h.keyframe).unwrap_or(false);
                let h264_version = frame.h264.as_ref().map(|h| h.config_version).unwrap_or(0);
                let mut skipped: Vec<(String, bool)> = Vec::new();
                let mut need_jpeg_next = false;
                let mut targets: Vec<(String, Arc<Mutex<StationWriter>>, SendKind, usize)> =
                    Vec::new();
                for (id, writer, caps) in all_targets {
                    let writer_key = Arc::as_ptr(&writer) as usize;
                    let eligible_h264 = frame.h264.is_some()
                        && caps & AGENT_CAP_BROADCAST_H264 != 0
                        && !fallback_ids.contains(&id);
                    if slow_until.contains_key(&id) {
                        if eligible_h264 {
                            h264_needs_keyframe.insert(id.clone());
                            need_jpeg_next = true;
                        }
                        skipped.push((id, eligible_h264));
                        continue;
                    }
                    let started_ok = h264_started.get(&id) == Some(&(writer_key, h264_version));
                    let kind = if eligible_h264
                        && (h264_keyframe || (started_ok && !h264_needs_keyframe.contains(&id)))
                    {
                        SendKind::H264 {
                            send_start: !started_ok,
                        }
                    } else if jpeg_plaintext.is_some() {
                        if eligible_h264 {
                            // Đang chờ khung khóa/cấu hình: JPEG dự
                            // phòng giữ hình cho máy này.
                            need_jpeg_next = true;
                        }
                        SendKind::Jpeg
                    } else {
                        if eligible_h264 {
                            h264_needs_keyframe.insert(id.clone());
                            need_jpeg_next = true;
                        }
                        skipped.push((id, eligible_h264));
                        continue;
                    };
                    if !eligible_h264 {
                        need_jpeg_next = true;
                    }
                    targets.push((id, writer, kind, writer_key));
                }
                fanout_need_jpeg.store(need_jpeg_next, Ordering::SeqCst);
                if !h264_needs_keyframe.is_empty() {
                    fanout_force_keyframe.store(true, Ordering::SeqCst);
                }
                let fanout_stop_worker = Arc::clone(&fanout_stop);
                let outcomes = parallel_map_bounded(
                    targets,
                    BROADCAST_FANOUT_WORKERS,
                    |(id, writer, kind, writer_key)| {
                        let id = id.clone();
                        let plaintext = match kind {
                            SendKind::Jpeg => jpeg_plaintext.as_ref(),
                            SendKind::H264 { .. } => h264_plaintext.as_ref(),
                        };
                        let Some(plaintext) = plaintext else {
                            return (id, false, Duration::ZERO, *kind, 0u64, *writer_key);
                        };
                        let bytes = plaintext.len() as u64;
                        match writer.try_lock() {
                            Ok(mut guard) => {
                                // Kiểm tra lại stop SAU khi lấy khóa ghi:
                                // đổi nguồn chiếu giữa chừng, gói Start mới
                                // ghi qua cùng khóa này; khung cũ lọt sau
                                // Start có seq lớn làm viewer loại mọi khung
                                // phiên mới (seq đếm lại từ 1) và máy đứng
                                // hình nhiều phút.
                                if fanout_stop_worker.load(Ordering::SeqCst) {
                                    return (id, true, Duration::ZERO, *kind, 0, *writer_key);
                                }
                                let started = Instant::now();
                                let mut ok = true;
                                if let SendKind::H264 { send_start: true } = kind {
                                    // Cấu hình H.264 luôn đứng trước khung
                                    // H.264 đầu tiên của máy/cấu hình này
                                    // trên cùng writer.
                                    ok = h264_start_plaintext
                                        .as_ref()
                                        .map(|p| seal_and_write_locked(&mut guard, p))
                                        .unwrap_or(false);
                                }
                                if ok {
                                    ok = seal_and_write_locked(&mut guard, plaintext);
                                }
                                (
                                    id,
                                    ok,
                                    started.elapsed(),
                                    *kind,
                                    if ok { bytes } else { 0 },
                                    *writer_key,
                                )
                            }
                            Err(_) => (id, false, Duration::ZERO, *kind, 0, *writer_key),
                        }
                    },
                );
                let current_fps = fanout_adaptive
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .quality()
                    .fps;
                let frame_budget =
                    Duration::from_millis((1000u64 / u64::from(current_fps.max(1))) * 2);
                let mut sent_any = false;
                let mut sent_count = 0u64;
                let mut slow_count = 0u64;
                let mut dropped_this_frame = skipped.len() as u64;
                let mut keyframe_sent_any = false;
                {
                    let mut stats = fanout_stats.lock().unwrap_or_else(|e| e.into_inner());
                    for (id, eligible_h264) in &skipped {
                        let e = stats
                            .entry(id.clone())
                            .or_insert_with(|| BroadcastMachineStat {
                                machine_id: id.clone(),
                                ..Default::default()
                            });
                        e.dropped += 1;
                        e.codec = if *eligible_h264 { "h264" } else { "jpeg" }.to_string();
                    }
                }
                for (id, ok, elapsed, kind, bytes, writer_key) in outcomes {
                    {
                        let mut stats = fanout_stats.lock().unwrap_or_else(|e| e.into_inner());
                        let e = stats
                            .entry(id.clone())
                            .or_insert_with(|| BroadcastMachineStat {
                                machine_id: id.clone(),
                                ..Default::default()
                            });
                        if ok {
                            e.sent += 1;
                        } else {
                            e.dropped += 1;
                        }
                        e.codec = match kind {
                            SendKind::H264 { .. } => "h264",
                            SendKind::Jpeg => "jpeg",
                        }
                        .to_string();
                    }
                    if ok {
                        sent_any = true;
                        sent_count += 1;
                        fanout_bytes.fetch_add(bytes, Ordering::Relaxed);
                        match kind {
                            SendKind::H264 { .. } => {
                                fanout_h264_bytes.fetch_add(bytes, Ordering::Relaxed);
                                h264_started.insert(id.clone(), (writer_key, h264_version));
                                if h264_keyframe {
                                    h264_needs_keyframe.remove(&id);
                                    keyframe_sent_any = true;
                                }
                            }
                            SendKind::Jpeg => {
                                fanout_jpeg_bytes.fetch_add(bytes, Ordering::Relaxed);
                            }
                        }
                    } else {
                        dropped_this_frame += 1;
                        if matches!(kind, SendKind::H264 { .. }) {
                            // Lỡ một khung H.264: chờ khung khóa kế
                            // tiếp, meanwhile nhận JPEG dự phòng.
                            h264_needs_keyframe.insert(id.clone());
                            fanout_force_keyframe.store(true, Ordering::SeqCst);
                            fanout_need_jpeg.store(true, Ordering::SeqCst);
                        }
                    }
                    if elapsed > frame_budget {
                        slow_count += 1;
                        // Ghi chậm hơn 2 nhịp khung: bỏ qua máy này
                        // 1 giây (nó tự nhận khung mới nhất sau đó nhờ
                        // mailbox 1-slot) thay vì kéo cả lớp chậm theo.
                        slow_until.insert(id, Instant::now() + Duration::from_secs(1));
                    }
                }
                if keyframe_sent_any {
                    fanout_keyframes.fetch_add(1, Ordering::Relaxed);
                }
                if sent_any {
                    fanout_sent.fetch_add(1, Ordering::Relaxed);
                }
                if dropped_this_frame > 0 {
                    fanout_dropped.fetch_add(dropped_this_frame, Ordering::Relaxed);
                }
                fanout_adaptive
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .observe(sent_count, dropped_this_frame, slow_count, total_targets);
            }
        })
        .map_err(|e| format!("Không khởi chạy được luồng phát chiếu: {e}"))?;

    // Teacher Broadcast: spawn capture thread encoding once per tick.
    if is_teacher_source {
        let cap_shared = Arc::clone(shared);
        let cap_stop = Arc::clone(&stop_flag);
        let cap_adaptive = Arc::clone(&adaptive);
        let cap_force_keyframe = Arc::clone(&force_keyframe);
        let cap_need_jpeg = Arc::clone(&need_jpeg_fallback);
        let cap_codec = Arc::clone(&codec);
        let cap_codec_error = Arc::clone(&codec_error);
        thread::Builder::new()
            .name("qlpm-broadcast-capture".to_string())
            .spawn(move || {
                let mut capturer = TeacherScreenCapturer::new();
                let session_started = Instant::now();
                let mut encoder: Option<H264Encoder> = None;
                let mut config_version: u64 = 0;
                let mut jpeg_fallback = false;
                let mut consecutive_encode_errors: u32 = 0;
                let mut consecutive_empty_outputs: u32 = 0;
                let mut consecutive_overruns: u32 = 0;
                let mut frame_counter: u64 = 0;
                let mut last_bgra_hash: Option<u64> = None;
                let mut last_sent_at = Instant::now() - Duration::from_secs(2);
                let mut last_forced_keyframe_at = Instant::now() - Duration::from_secs(2);
                while !cap_stop.load(Ordering::SeqCst)
                    && !cap_shared.shutdown.load(Ordering::SeqCst)
                {
                    let started = Instant::now();
                    let quality = cap_adaptive.lock().unwrap_or_else(|e| e.into_inner()).quality();
                    // JPEG dự phòng/toàn phiên không vượt quá nhịp
                    // Video 20 fps dù hồ sơ H.264 chọn 24-30 fps.
                    let effective_fps = if profile == BroadcastProfile::H264 && jpeg_fallback {
                        quality.fps.min(20)
                    } else {
                        quality.fps
                    };
                    let frame_interval =
                        Duration::from_millis((1000u64 / u64::from(effective_fps.max(1))).max(33));
                    if profile != BroadcastProfile::H264 || jpeg_fallback {
                        if let Ok((w, h, jpeg)) = capturer.capture_monitor_jpeg(
                            monitor_index,
                            quality.max_w,
                            quality.max_h,
                            quality.jpeg_quality,
                        ) {
                            cap_shared.broadcast.submit_frame(w, h, Arc::new(jpeg));
                        }
                    } else {
                        match capturer.capture_monitor_bgra(
                            monitor_index,
                            quality.max_w,
                            quality.max_h,
                        ) {
                            Ok((w, h, bgra)) => {
                                let hash = frame_hash(&bgra);
                                let force_requested =
                                    cap_force_keyframe.load(Ordering::SeqCst);
                                let static_frame = last_bgra_hash == Some(hash)
                                    && encoder.is_some()
                                    && !force_requested
                                    && last_sent_at.elapsed() < Duration::from_millis(900);
                                if !static_frame {
                                    let desired = H264Config {
                                        width: w,
                                        height: h,
                                        fps: quality.fps,
                                        bitrate_kbps: quality.bitrate_kbps,
                                    };
                                    // Tạo/tạo lại bộ mã hóa khi kích
                                    // thước/fps đổi; chỉ bitrate đổi thì
                                    // chỉnh trực tiếp nếu được.
                                    let mut encoder_error: Option<String> = None;
                                    match encoder.as_mut() {
                                        None => match H264Encoder::new(desired) {
                                            Ok(created) => {
                                                encoder = Some(created);
                                                config_version =
                                                    config_version.wrapping_add(1);
                                            }
                                            Err(err) => encoder_error = Some(err),
                                        },
                                        Some(existing) => {
                                            let current = existing.config();
                                            if current.width != desired.width
                                                || current.height != desired.height
                                                || current.fps != desired.fps
                                            {
                                                match H264Encoder::new(desired) {
                                                    Ok(created) => {
                                                        encoder = Some(created);
                                                        config_version =
                                                            config_version.wrapping_add(1);
                                                    }
                                                    Err(err) => encoder_error = Some(err),
                                                }
                                            } else if current.bitrate_kbps
                                                != desired.bitrate_kbps
                                                && existing
                                                    .set_bitrate_kbps(desired.bitrate_kbps)
                                                    .is_err()
                                            {
                                                match H264Encoder::new(desired) {
                                                    Ok(created) => {
                                                        encoder = Some(created);
                                                        config_version =
                                                            config_version.wrapping_add(1);
                                                    }
                                                    Err(err) => encoder_error = Some(err),
                                                }
                                            }
                                        }
                                    }
                                    if let Some(err) = encoder_error {
                                        // Không có bộ mã hóa (Windows bản
                                        // N, ngoài Windows...) hoặc cấu
                                        // hình bị từ chối: cả phiên rơi
                                        // về JPEG, báo rõ trong trạng thái.
                                        jpeg_fallback = true;
                                        *cap_codec.lock().unwrap_or_else(|e| e.into_inner()) =
                                            "jpeg-fallback".to_string();
                                        *cap_codec_error
                                            .lock()
                                            .unwrap_or_else(|e| e.into_inner()) = format!(
                                            "Không dùng được bộ mã hóa H.264 Media Foundation, \
                                             phiên chiếu đã chuyển sang JPEG dự phòng: {err}"
                                        );
                                        let mut jpeg = Vec::new();
                                        qlpm_common::jpeg::encode_bgra_to_jpeg_into(
                                            w,
                                            h,
                                            &bgra,
                                            quality.jpeg_quality,
                                            &mut jpeg,
                                        );
                                        if !jpeg.is_empty() {
                                            cap_shared
                                                .broadcast
                                                .submit_frame(w, h, Arc::new(jpeg));
                                        }
                                    } else if let Some(active_encoder) = encoder.as_mut() {
                                        // Ép khung khóa tối đa 1 lần/giây:
                                        // máy chậm kéo dài không gây bão
                                        // IDR tốn băng thông cả lớp.
                                        if force_requested
                                            && last_forced_keyframe_at.elapsed()
                                                >= Duration::from_secs(1)
                                        {
                                            active_encoder.force_keyframe();
                                            cap_force_keyframe
                                                .store(false, Ordering::SeqCst);
                                            last_forced_keyframe_at = Instant::now();
                                        }
                                        let timestamp_ms =
                                            session_started.elapsed().as_millis() as u64;
                                        match active_encoder.encode_bgra(&bgra, timestamp_ms) {
                                            Ok(frames) if !frames.is_empty() => {
                                                consecutive_encode_errors = 0;
                                                consecutive_empty_outputs = 0;
                                                let sequence_header =
                                                    active_encoder.sequence_header();
                                                for frame in frames {
                                                    let need_jpeg = cap_need_jpeg
                                                        .load(Ordering::SeqCst)
                                                        || frame_counter % 30 == 0;
                                                    let jpeg = if need_jpeg {
                                                        let mut jpeg = Vec::new();
                                                        qlpm_common::jpeg::encode_bgra_to_jpeg_into(
                                                            w,
                                                            h,
                                                            &bgra,
                                                            quality.jpeg_quality,
                                                            &mut jpeg,
                                                        );
                                                        if jpeg.is_empty() {
                                                            None
                                                        } else {
                                                            Some(Arc::new(jpeg))
                                                        }
                                                    } else {
                                                        None
                                                    };
                                                    cap_shared.broadcast.submit_h264_frame(
                                                        w,
                                                        h,
                                                        jpeg,
                                                        PendingH264Frame {
                                                            timestamp_ms: frame.timestamp_ms,
                                                            keyframe: frame.keyframe,
                                                            data: Arc::new(frame.data),
                                                            config: desired,
                                                            sequence_header: sequence_header
                                                                .clone(),
                                                            config_version,
                                                        },
                                                    );
                                                    frame_counter =
                                                        frame_counter.wrapping_add(1);
                                                }
                                                last_bgra_hash = Some(hash);
                                                last_sent_at = Instant::now();
                                            }
                                            Ok(_) => {
                                                // Bộ mã hóa còn nạp khung
                                                // đầu; quá 2 giây không ra
                                                // khung thì coi như hỏng.
                                                consecutive_empty_outputs += 1;
                                                if consecutive_empty_outputs
                                                    > u32::from(quality.fps) * 2
                                                {
                                                    jpeg_fallback = true;
                                                    *cap_codec
                                                        .lock()
                                                        .unwrap_or_else(|e| e.into_inner()) =
                                                        "jpeg-fallback".to_string();
                                                    *cap_codec_error
                                                        .lock()
                                                        .unwrap_or_else(|e| e.into_inner()) =
                                                        "Bộ mã hóa H.264 không trả khung hình sau 2 giây, \
                                                         phiên chiếu đã chuyển sang JPEG dự phòng."
                                                            .to_string();
                                                }
                                            }
                                            Err(err) => {
                                                consecutive_encode_errors += 1;
                                                encoder = None;
                                                cap_force_keyframe
                                                    .store(true, Ordering::SeqCst);
                                                if consecutive_encode_errors >= 3 {
                                                    jpeg_fallback = true;
                                                    *cap_codec
                                                        .lock()
                                                        .unwrap_or_else(|e| e.into_inner()) =
                                                        "jpeg-fallback".to_string();
                                                    *cap_codec_error
                                                        .lock()
                                                        .unwrap_or_else(|e| e.into_inner()) = format!(
                                                        "Bộ mã hóa H.264 lỗi lặp lại, phiên chiếu đã \
                                                         chuyển sang JPEG dự phòng: {err}"
                                                    );
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            Err(_) => {
                                // Chụp màn hình lỗi tạm thời: nhịp kế
                                // tiếp thử lại, không làm hỏng phiên.
                            }
                        }
                    }
                    // CPU máy giáo viên không theo kịp nhịp chọn: hạ
                    // bậc chất lượng thay vì để độ trễ tích lũy.
                    if started.elapsed() > frame_interval {
                        consecutive_overruns += 1;
                        if consecutive_overruns >= u32::from(effective_fps.max(1)) {
                            cap_adaptive
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .downgrade_now();
                            consecutive_overruns = 0;
                        }
                    } else {
                        consecutive_overruns = 0;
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
                match crate::audio_capture::capture_loopback(&audio_stop, &mut on_ready, &mut sink)
                {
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
                .filter(|(id, _, _)| started.contains(id))
                .collect();
                let audio_stop_pkt = TeacherPacket::BroadcastAudioStop { request_id: req_id };
                let _ = parallel_map_bounded(
                    audio_targets,
                    BROADCAST_FANOUT_WORKERS,
                    |(_id, writer, _caps)| {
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
        let _ = parallel_map_bounded(compat, BROADCAST_FANOUT_WORKERS, |(_id, writer, _caps)| {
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
        assert_eq!(
            BroadcastProfile::parse("video"),
            Some(BroadcastProfile::Video)
        );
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
    fn h264_profile_fps_and_ladder() {
        assert_eq!(
            BroadcastProfile::parse("h264"),
            Some(BroadcastProfile::H264)
        );
        assert_eq!(
            BroadcastProfile::parse("H.264"),
            Some(BroadcastProfile::H264)
        );
        assert_eq!(BroadcastProfile::H264.clamp_fps(10), 24);
        assert_eq!(BroadcastProfile::H264.clamp_fps(99), 30);
        assert_eq!(BroadcastProfile::H264.default_fps(), 24);
        let hi = h264_quality_level(0, 24);
        assert_eq!((hi.fps, hi.max_w, hi.bitrate_kbps), (24, 1280, 2400));
        assert_eq!(h264_quality_level(0, 30).bitrate_kbps, 3000);
        let lo = h264_quality_level(4, 30);
        assert!(lo.fps < hi.fps && lo.max_w < hi.max_w && lo.bitrate_kbps < hi.bitrate_kbps);
        // Bậc nào cũng giảm dần bitrate để tự hạ tải mạng/CPU.
        let bitrates: Vec<u32> = (0..=4)
            .map(|l| h264_quality_level(l, 30).bitrate_kbps)
            .collect();
        assert!(bitrates.windows(2).all(|w| w[0] > w[1]), "{bitrates:?}");
    }
    #[test]
    fn h264_adaptive_downgrades_and_downgrade_now() {
        let mut a = AdaptiveState::new(BroadcastProfile::H264, 30);
        a.window_started = Instant::now() - Duration::from_secs(3);
        a.observe(10, 10, 0, 40);
        assert_eq!(a.level, 1);
        assert_eq!(a.quality().fps, 24);
        a.downgrade_now();
        assert_eq!(a.level, 2);
        assert_eq!(a.quality().bitrate_kbps, 1400);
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
