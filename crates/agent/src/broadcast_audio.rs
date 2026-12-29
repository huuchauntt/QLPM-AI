//! Phát âm thanh đồng bộ với chiếu màn hình phía máy học sinh
//! (`BroadcastAudioStart` / `BroadcastAudio` / `BroadcastAudioStop`,
//! tags 124/125/126).
//!
//! Luồng dữ liệu: gói chunk PCM16 từ `net_client::dispatch` được đẩy vào
//! hàng đợi jitter có giới hạn (~600 ms) theo cách không chặn
//! (non-blocking) nên không làm chậm xử lý khung hình; một luồng phát
//! riêng lấy mẫu từ hàng đợi và ghi vào thiết bị phát mặc định qua
//! WASAPI (FFI COM thuần, không thêm dependency). Hàng đợi đầy hoặc
//! chunk quá cũ theo `seq`/`timestamp_ms` thì bỏ chunk cũ nhất thay vì
//! phát trễ dần.
//!
//! Dừng tiếng ngay khi nhận `BroadcastAudioStop`, `BroadcastStop`, mất
//! kết nối hoặc dừng viewer: mọi đường đó đều đi qua
//! `BroadcastViewer::stop` / `SessionCleanupGuard`, và `viewer.stop()`
//! gọi `shared_player().stop()` (join luồng phát, không chạy nền).
//! Máy không có thiết bị âm thanh: `start` trả lỗi rõ ràng để ack
//! `ok=false`, chiếu hình không bị ảnh hưởng. Ngoài Windows hoặc chế độ
//! kiểm thử (`execute_os_actions=false`): stub an toàn, vẫn chạy logic
//! hàng đợi để kiểm thử được trên Linux nhưng không phát tiếng thật.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

/// Trần hàng đợi jitter: tối đa khoảng 600 ms âm thanh chờ phát.
pub const MAX_JITTER_QUEUE_MS: u64 = 600;
/// Đệm trước khi bắt đầu phát để hấp thụ jitter mạng trong phòng máy.
#[cfg_attr(not(windows), allow(dead_code))]
const PREBUFFER_MS: u64 = 200;
/// Nếu chunk đến thưa (chưa đủ đệm trước) thì vẫn bắt đầu phát sau
/// khoảng chờ này kể từ chunk đầu tiên, tránh im lặng kéo dài.
#[cfg_attr(not(windows), allow(dead_code))]
const PREBUFFER_TIMEOUT_MS: u64 = 350;
/// Chunk chờ trong hàng đợi lâu hơn ngưỡng này (đồng hồ máy trạm) mà
/// vẫn còn chunk mới hơn phía sau thì coi là quá cũ và bỏ qua.
const STALE_ARRIVAL_MS: u64 = 1_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BroadcastAudioSnapshot {
    pub active: bool,
    pub sample_rate: u16,
    pub channels: u8,
    pub queued_ms: u64,
    pub queued_chunks: usize,
    pub chunks_accepted: u64,
    pub chunks_dropped_old: u64,
    pub chunks_dropped_stale: u64,
    pub last_seq: Option<u64>,
    pub last_error: Option<String>,
}

struct QueuedChunk {
    /// Giữ để truy vết/debug hàng đợi; logic bỏ gói dùng `last_seq`.
    #[allow(dead_code)]
    seq: u64,
    timestamp_ms: u64,
    #[cfg_attr(not(windows), allow(dead_code))]
    arrival_ms: u64,
    pcm_bytes: Vec<u8>,
    /// Byte đã lấy ra để phát (phát dở chunk thì giữ phần còn lại).
    offset: usize,
}

impl QueuedChunk {
    fn frames(&self, frame_bytes: usize) -> usize {
        (self.pcm_bytes.len() - self.offset) / frame_bytes
    }
    fn duration_ms(&self, frame_bytes: usize, sample_rate: u16) -> u64 {
        (self.frames(frame_bytes) as u64 * 1_000) / u64::from(sample_rate.max(1))
    }
}

/// Hàng đợi jitter thuần logic (không phụ thuộc hệ điều hành) để kiểm
/// thử được trên Linux. Mọi quyết định bỏ gói cũ nằm ở đây: trần
/// ~600 ms, `seq` không tăng, `timestamp_ms` quá cũ so với chunk mới
/// nhất, và chunk chờ quá lâu theo đồng hồ máy trạm.
struct JitterQueue {
    sample_rate: u16,
    channels: u8,
    chunks: VecDeque<QueuedChunk>,
    queued_frames: usize,
    last_seq: Option<u64>,
    newest_timestamp_ms: Option<u64>,
    chunks_accepted: u64,
    chunks_dropped_old: u64,
    chunks_dropped_stale: u64,
    frames_dropped_old: u64,
}

impl JitterQueue {
    fn new(sample_rate: u16, channels: u8) -> Self {
        Self {
            sample_rate: sample_rate.max(1),
            channels: channels.clamp(1, 2),
            chunks: VecDeque::new(),
            queued_frames: 0,
            last_seq: None,
            newest_timestamp_ms: None,
            chunks_accepted: 0,
            chunks_dropped_old: 0,
            chunks_dropped_stale: 0,
            frames_dropped_old: 0,
        }
    }

    fn reset(&mut self, sample_rate: u16, channels: u8) {
        *self = Self::new(sample_rate, channels);
    }

    fn clear(&mut self) {
        self.chunks.clear();
        self.queued_frames = 0;
    }

    fn frame_bytes(&self) -> usize {
        usize::from(self.channels) * 2
    }

    fn max_frames(&self) -> usize {
        (u64::from(self.sample_rate) * MAX_JITTER_QUEUE_MS / 1_000) as usize
    }

    fn queued_ms(&self) -> u64 {
        (self.queued_frames as u64 * 1_000) / u64::from(self.sample_rate)
    }

    /// Đẩy một chunk vào hàng đợi. Trả `true` nếu chunk được nhận.
    /// Không bao giờ chặn: đầy thì bỏ chunk cũ nhất.
    fn push(
        &mut self,
        seq: u64,
        timestamp_ms: u64,
        mut pcm_bytes: Vec<u8>,
        arrival_ms: u64,
    ) -> bool {
        let frame_bytes = self.frame_bytes();
        let usable = pcm_bytes.len() - (pcm_bytes.len() % frame_bytes);
        if usable == 0 {
            self.chunks_dropped_stale += 1;
            return false;
        }
        // Trùng / lùi seq: gói cũ hoặc phát lại, bỏ.
        if self.last_seq.is_some_and(|last| seq <= last) {
            self.chunks_dropped_stale += 1;
            return false;
        }
        // Timestamp quá cũ so với chunk mới nhất đã nhận: phát nữa chỉ
        // làm tiếng trễ thêm so với hình, bỏ.
        if self
            .newest_timestamp_ms
            .is_some_and(|newest| timestamp_ms.saturating_add(MAX_JITTER_QUEUE_MS) < newest)
        {
            self.last_seq = Some(seq);
            self.chunks_dropped_stale += 1;
            return false;
        }
        // Chunk đang chờ đã kết thúc từ lâu trước chunk mới (ví dụ giáo
        // viên tạm dừng rồi phát tiếp): bỏ để bắt kịp hình hiện tại.
        while let Some(front) = self.chunks.front() {
            let front_end = front
                .timestamp_ms
                .saturating_add(front.duration_ms(frame_bytes, self.sample_rate));
            if front_end.saturating_add(MAX_JITTER_QUEUE_MS) < timestamp_ms {
                let dropped = self.chunks.pop_front().expect("front checked");
                let frames = dropped.frames(frame_bytes);
                self.queued_frames -= frames;
                self.chunks_dropped_old += 1;
                self.frames_dropped_old += frames as u64;
            } else {
                break;
            }
        }

        pcm_bytes.truncate(usable);
        let mut offset = 0usize;
        let mut frames = usable / frame_bytes;
        let max_frames = self.max_frames();
        if frames > max_frames {
            // Chunk đơn lẻ dài hơn trần hàng đợi: chỉ giữ phần đuôi mới
            // nhất, phần đầu đã quá cũ so với hình.
            let excess = frames - max_frames;
            offset = excess * frame_bytes;
            frames = max_frames;
            self.frames_dropped_old += excess as u64;
        }
        self.chunks.push_back(QueuedChunk {
            seq,
            timestamp_ms,
            arrival_ms,
            pcm_bytes,
            offset,
        });
        self.queued_frames += frames;
        self.last_seq = Some(seq);
        self.newest_timestamp_ms = Some(
            self.newest_timestamp_ms
                .map_or(timestamp_ms, |newest| newest.max(timestamp_ms)),
        );
        self.chunks_accepted += 1;

        // Trần ~600 ms: bỏ chunk cũ nhất (giữ chunk vừa nhận).
        while self.queued_frames > max_frames && self.chunks.len() > 1 {
            let dropped = self.chunks.pop_front().expect("len checked");
            let dropped_frames = dropped.frames(frame_bytes);
            self.queued_frames -= dropped_frames;
            self.chunks_dropped_old += 1;
            self.frames_dropped_old += dropped_frames as u64;
        }
        true
    }

    /// Bỏ các chunk đầu hàng đợi đã quá cũ (theo timestamp phía giáo
    /// viên hoặc thời gian chờ thực tế) khi vẫn còn chunk mới hơn.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn drop_stale_front(&mut self, now_ms: u64) {
        let frame_bytes = self.frame_bytes();
        while self.chunks.len() > 1 {
            let front = self.chunks.front().expect("len checked");
            let front_end = front
                .timestamp_ms
                .saturating_add(front.duration_ms(frame_bytes, self.sample_rate));
            let too_old_by_timestamp = self
                .newest_timestamp_ms
                .is_some_and(|newest| front_end.saturating_add(MAX_JITTER_QUEUE_MS) < newest);
            let too_old_by_arrival =
                front.arrival_ms.saturating_add(STALE_ARRIVAL_MS) < now_ms;
            if !too_old_by_timestamp && !too_old_by_arrival {
                break;
            }
            let dropped = self.chunks.pop_front().expect("len checked");
            let frames = dropped.frames(frame_bytes);
            self.queued_frames -= frames;
            self.chunks_dropped_old += 1;
            self.frames_dropped_old += frames as u64;
        }
    }

    /// Lấy tối đa `max_frames` khung mẫu (chuẩn hóa thành cặp L/R; mono
    /// thì R = L) ra khỏi đầu hàng đợi theo đúng thứ tự.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn pop_frames_into(
        &mut self,
        out: &mut Vec<[i16; 2]>,
        max_frames: usize,
        now_ms: u64,
    ) -> usize {
        self.drop_stale_front(now_ms);
        let frame_bytes = self.frame_bytes();
        let channels = usize::from(self.channels);
        let mut produced = 0usize;
        while produced < max_frames {
            let Some(front) = self.chunks.front_mut() else {
                break;
            };
            let available = front.frames(frame_bytes);
            let take = available.min(max_frames - produced);
            for i in 0..take {
                let base = front.offset + i * frame_bytes;
                let left = i16::from_le_bytes([
                    front.pcm_bytes[base],
                    front.pcm_bytes[base + 1],
                ]);
                let right = if channels >= 2 {
                    i16::from_le_bytes([
                        front.pcm_bytes[base + 2],
                        front.pcm_bytes[base + 3],
                    ])
                } else {
                    left
                };
                out.push([left, right]);
            }
            front.offset += take * frame_bytes;
            self.queued_frames -= take;
            produced += take;
            if front.offset >= front.pcm_bytes.len() {
                self.chunks.pop_front();
            }
        }
        produced
    }
}

/// Định dạng mẫu của thiết bị phát (đường dự phòng mix-format WASAPI).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
enum DstSampleFormat {
    I16,
    F32,
    I32,
}

impl DstSampleFormat {
    fn bytes(self) -> usize {
        match self {
            Self::I16 => 2,
            Self::F32 | Self::I32 => 4,
        }
    }
}

/// Chuyển mẫu nguồn PCM16 (mono/stereo) sang định dạng thiết bị: nội
/// suy tuyến tính khi đổi tần số, nhân kênh mono ra mọi kênh đích.
/// Thuần logic, kiểm thử được trên Linux. Khi WASAPI nhận thẳng định
/// dạng nguồn (AUTOCONVERTPCM) bộ chuyển này chạy tỉ lệ 1:1.
#[cfg_attr(not(windows), allow(dead_code))]
struct AudioConverter {
    src_rate: u32,
    src_channels: u8,
    dst_rate: u32,
    dst_channels: u8,
    dst_format: DstSampleFormat,
    dst_stride: usize,
    /// Vị trí đọc phân số trong `buffer` (đơn vị khung nguồn).
    pos: f64,
    buffer: VecDeque<[i16; 2]>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl AudioConverter {
    fn new(
        src_rate: u32,
        src_channels: u8,
        dst_rate: u32,
        dst_channels: u8,
        dst_format: DstSampleFormat,
        dst_stride: usize,
    ) -> Self {
        let packed = usize::from(dst_channels.max(1)) * dst_format.bytes();
        Self {
            src_rate: src_rate.max(1),
            src_channels: src_channels.clamp(1, 2),
            dst_rate: dst_rate.max(1),
            dst_channels: dst_channels.max(1),
            dst_format,
            dst_stride: dst_stride.max(packed),
            pos: 0.0,
            buffer: VecDeque::new(),
        }
    }

    fn buffered_frames(&self) -> usize {
        self.buffer.len()
    }

    fn step(&self) -> f64 {
        f64::from(self.src_rate) / f64::from(self.dst_rate)
    }

    /// Số khung nguồn cần có để render `dst_frames` khung đích.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn needed_src_frames(&self, dst_frames: usize) -> usize {
        ((dst_frames as f64 * self.step()).ceil() as usize).saturating_add(2)
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn can_render(&self) -> bool {
        !self.buffer.is_empty() && (self.buffer.len() >= 2 || self.step() == 1.0)
    }

    fn push_frames(&mut self, frames: &[[i16; 2]]) {
        self.buffer.extend(frames.iter().copied());
    }

    /// Render tối đa `dst_frames` khung vào `dst` (mỗi khung cách nhau
    /// `dst_stride` byte). Chỉ render phần có đủ mẫu nguồn; thiếu mẫu
    /// thì trả ít hơn để thiết bị tự im lặng thay vì ghi đệm im lặng
    /// dài làm trễ tiếng khi chunk tiếp theo tới.
    fn render_into(&mut self, dst: &mut [u8], dst_frames: usize) -> usize {
        let dst_frames = dst_frames.min(dst.len() / self.dst_stride.max(1));
        let step = self.step();
        let mut rendered = 0usize;
        while rendered < dst_frames {
            if self.buffer.is_empty() || self.pos + step > self.buffer.len() as f64 {
                break;
            }
            let idx = self.pos.floor() as usize;
            let frac = self.pos - idx as f64;
            if idx >= self.buffer.len() || (idx + 1 >= self.buffer.len() && frac > 0.0) {
                break;
            }
            let a = self.buffer[idx];
            let b = self.buffer.get(idx + 1).copied().unwrap_or(a);
            let frame_base = rendered * self.dst_stride;
            for ch in 0..usize::from(self.dst_channels) {
                let src_ch = if self.src_channels <= 1 {
                    0
                } else {
                    ch.min(1)
                };
                let sample = f64::from(a[src_ch])
                    + (f64::from(b[src_ch]) - f64::from(a[src_ch])) * frac;
                let at = frame_base + ch * self.dst_format.bytes();
                write_dst_sample(&mut dst[at..], self.dst_format, sample);
            }
            rendered += 1;
            self.pos += step;
            while self.pos >= 1.0 {
                if self.buffer.pop_front().is_none() {
                    self.pos = 0.0;
                    break;
                }
                self.pos -= 1.0;
            }
        }
        rendered
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn write_dst_sample(dst: &mut [u8], format: DstSampleFormat, sample: f64) {
    match format {
        DstSampleFormat::I16 => {
            let v = sample.round().clamp(-32_768.0, 32_767.0) as i16;
            dst[..2].copy_from_slice(&v.to_le_bytes());
        }
        DstSampleFormat::F32 => {
            let v = (sample / 32_768.0).clamp(-1.0, 1.0) as f32;
            dst[..4].copy_from_slice(&v.to_le_bytes());
        }
        DstSampleFormat::I32 => {
            let v = (sample.round().clamp(-32_768.0, 32_767.0) as i32) << 16;
            dst[..4].copy_from_slice(&v.to_le_bytes());
        }
    }
}

struct PlayerInner {
    active: AtomicBool,
    stop: AtomicBool,
    generation: AtomicU64,
    config: Mutex<Option<(u16, u8)>>,
    queue: Mutex<JitterQueue>,
    last_error: Mutex<Option<String>>,
    started_at: Mutex<Option<Instant>>,
}

impl PlayerInner {
    fn arrival_ms(&self) -> u64 {
        self.started_at
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .map(|t| t.elapsed().as_millis() as u64)
            .unwrap_or(0)
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn should_stop(&self, generation: u64) -> bool {
        self.stop.load(Ordering::SeqCst)
            || self.generation.load(Ordering::SeqCst) != generation
    }
}

/// Bộ phát âm thanh chiếu của máy trạm. Một phiên phát tại một thời
/// điểm; `start` mới thay thế phiên cũ (chống `BroadcastAudioStart`
/// trùng), `stop` join luồng phát nên tiếng dừng ngay, không chạy nền.
pub struct BroadcastAudioPlayer {
    inner: Arc<PlayerInner>,
    handle: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl BroadcastAudioPlayer {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(PlayerInner {
                active: AtomicBool::new(false),
                stop: AtomicBool::new(true),
                generation: AtomicU64::new(0),
                config: Mutex::new(None),
                queue: Mutex::new(JitterQueue::new(
                    qlpm_common::wire::BROADCAST_AUDIO_SAMPLE_RATE,
                    1,
                )),
                last_error: Mutex::new(None),
                started_at: Mutex::new(None),
            }),
            handle: Mutex::new(None),
        }
    }

    /// Bắt đầu phiên phát. Trả tóm tắt để ack; lỗi mở thiết bị (ví dụ
    /// máy không có loa/thiết bị phát) trả `Err` rõ ràng, không crash
    /// và không ảnh hưởng chiếu hình.
    pub fn start(
        &self,
        sample_rate: u16,
        channels: u8,
        execute_os_actions: bool,
    ) -> Result<String, String> {
        if !(8_000..=48_000).contains(&sample_rate) || !(1..=2).contains(&channels) {
            return Err(format!(
                "Định dạng âm thanh chiếu không hợp lệ: {sample_rate} Hz, {channels} kênh"
            ));
        }
        // Phiên cũ (nếu có) dừng hẳn trước khi mở phiên mới.
        self.stop();
        let generation = self.inner.generation.fetch_add(1, Ordering::SeqCst) + 1;
        {
            let mut queue = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner());
            queue.reset(sample_rate, channels);
        }
        *self.inner.config.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((sample_rate, channels));
        *self.inner.last_error.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.inner.started_at.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(Instant::now());
        self.inner.stop.store(false, Ordering::SeqCst);
        self.inner.active.store(true, Ordering::SeqCst);

        #[cfg(windows)]
        {
            if execute_os_actions {
                return self.start_wasapi(generation, sample_rate, channels);
            }
        }
        let _ = generation;
        let reason = if execute_os_actions {
            "nền tảng không phải Windows"
        } else {
            "chế độ kiểm thử"
        };
        Ok(format!(
            "Đã sẵn sàng nhận âm thanh chiếu {sample_rate} Hz, {channels} kênh ({reason}: không phát tiếng thật, chiếu hình vẫn chạy)"
        ))
    }

    #[cfg(windows)]
    fn start_wasapi(
        &self,
        generation: u64,
        sample_rate: u16,
        channels: u8,
    ) -> Result<String, String> {
        use std::sync::mpsc;
        let (init_tx, init_rx) = mpsc::channel::<Result<String, String>>();
        let inner = Arc::clone(&self.inner);
        let spawned = std::thread::Builder::new()
            .name("qlpm-broadcast-audio".to_string())
            .spawn(move || {
                win32::run_player(inner, generation, sample_rate, channels, init_tx)
            });
        let handle = match spawned {
            Ok(handle) => handle,
            Err(e) => {
                self.inner.active.store(false, Ordering::SeqCst);
                self.inner.stop.store(true, Ordering::SeqCst);
                return Err(format!(
                    "Không tạo được luồng phát âm thanh chiếu: {e}. Chiếu hình vẫn chạy, chỉ không có tiếng."
                ));
            }
        };
        *self.handle.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
        // Chờ kết quả mở thiết bị trong thời gian ngắn để ack đúng thực
        // tế (máy không có thiết bị thì báo ngay); thiết bị phản hồi
        // chậm hơn thì ack "đang khởi động" thay vì chặn vòng lệnh và
        // làm chậm khung hình.
        match init_rx.recv_timeout(std::time::Duration::from_millis(750)) {
            Ok(Ok(summary)) => Ok(summary),
            Ok(Err(err)) => {
                self.stop();
                Err(err)
            }
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(format!(
                "Đã nhận lệnh phát âm thanh chiếu {sample_rate} Hz, {channels} kênh (thiết bị phát đang khởi động)"
            )),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let err = self
                    .inner
                    .last_error
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone()
                    .unwrap_or_else(|| {
                        "Luồng phát âm thanh chiếu kết thúc bất ngờ khi khởi động. Chiếu hình vẫn chạy, chỉ không có tiếng."
                            .to_string()
                    });
                self.stop();
                Err(err)
            }
        }
    }

    /// Đẩy chunk PCM vào hàng đợi jitter. Không ack, không chặn: chỉ
    /// khóa hàng đợi trong chốc lát, đầy/quá cũ thì bỏ gói cũ.
    pub fn push_chunk(&self, seq: u64, timestamp_ms: u64, pcm_bytes: Vec<u8>) {
        if !self.inner.active.load(Ordering::SeqCst) {
            return;
        }
        let arrival_ms = self.inner.arrival_ms();
        let mut queue = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner());
        queue.push(seq, timestamp_ms, pcm_bytes, arrival_ms);
    }

    /// Dừng phát ngay và join luồng phát. Trả `true` nếu đang có phiên.
    pub fn stop(&self) -> bool {
        let was_active = self.inner.active.swap(false, Ordering::SeqCst);
        self.inner.stop.store(true, Ordering::SeqCst);
        {
            let mut queue = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner());
            queue.clear();
        }
        let handle = self
            .handle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(handle) = handle {
            // Luồng phát kiểm tra cờ dừng mỗi ~5 ms và tự Stop/Reset
            // WASAPI trước khi thoát; join ở đây bảo đảm không còn
            // tiếng chạy nền sau khi stop() trả về. Không giữ khóa nào
            // trong lúc join để tránh kẹt với push_chunk/snapshot.
            let _ = handle.join();
        }
        was_active
    }

    pub fn snapshot(&self) -> BroadcastAudioSnapshot {
        let (sample_rate, channels) = self
            .inner
            .config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .unwrap_or((qlpm_common::wire::BROADCAST_AUDIO_SAMPLE_RATE, 1));
        let queue = self.inner.queue.lock().unwrap_or_else(|e| e.into_inner());
        BroadcastAudioSnapshot {
            active: self.inner.active.load(Ordering::SeqCst),
            sample_rate,
            channels,
            queued_ms: queue.queued_ms(),
            queued_chunks: queue.chunks.len(),
            chunks_accepted: queue.chunks_accepted,
            chunks_dropped_old: queue.chunks_dropped_old,
            chunks_dropped_stale: queue.chunks_dropped_stale,
            last_seq: queue.last_seq,
            last_error: self
                .inner
                .last_error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        }
    }
}

impl Default for BroadcastAudioPlayer {
    fn default() -> Self {
        Self::new()
    }
}

pub fn shared_player() -> Arc<BroadcastAudioPlayer> {
    static PLAYER: OnceLock<Arc<BroadcastAudioPlayer>> = OnceLock::new();
    Arc::clone(PLAYER.get_or_init(|| Arc::new(BroadcastAudioPlayer::new())))
}

#[cfg(windows)]
mod win32 {
    //! WASAPI render mặc định qua FFI COM thuần (ole32), không thêm
    //! dependency. Ưu tiên shared-mode AUTOCONVERTPCM để Windows tự
    //! chuyển 22050 Hz mono sang định dạng thiết bị; nếu Initialize
    //! bị từ chối thì dự phòng bằng mix-format của thiết bị và tự
    //! chuyển mẫu bằng `AudioConverter`.

    use super::*;
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use std::sync::mpsc::Sender;
    use std::time::Duration;

    type HResult = i32;
    const S_OK: HResult = 0;
    const E_NOTFOUND: HResult = 0x8007_0490u32 as i32;
    const RPC_E_CHANGED_MODE: HResult = 0x8001_0106u32 as i32;
    const CLSCTX_ALL: u32 = 0x17;
    const COINIT_MULTITHREADED: u32 = 0x0;
    const E_RENDER: i32 = 0;
    const E_CONSOLE: i32 = 0;
    const AUDCLNT_SHAREMODE_SHARED: i32 = 0;
    const AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM: u32 = 0x8000_0000;
    const AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY: u32 = 0x0800_0000;
    /// Đệm thiết bị yêu cầu 200 ms (đơn vị 100 ns).
    const BUFFER_DURATION_100NS: i64 = 2_000_000;
    const WAVE_FORMAT_PCM: u16 = 1;
    const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
    const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    const CLSID_MM_DEVICE_ENUMERATOR: Guid = Guid {
        data1: 0xBCDE_0395,
        data2: 0xE52F,
        data3: 0x467C,
        data4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
    };
    const IID_IMM_DEVICE_ENUMERATOR: Guid = Guid {
        data1: 0xA956_64D2,
        data2: 0x9614,
        data3: 0x4F35,
        data4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
    };
    const IID_IAUDIO_CLIENT: Guid = Guid {
        data1: 0x1CB9_AD4C,
        data2: 0xDBFA,
        data3: 0x4C32,
        data4: [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2],
    };
    const IID_IAUDIO_RENDER_CLIENT: Guid = Guid {
        data1: 0xF294_ACFC,
        data2: 0x3146,
        data3: 0x4483,
        data4: [0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2],
    };

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct WaveFormatEx {
        format_tag: u16,
        channels: u16,
        samples_per_sec: u32,
        avg_bytes_per_sec: u32,
        block_align: u16,
        bits_per_sample: u16,
        cb_size: u16,
    }

    type ComMethod = unsafe extern "system" fn() -> HResult;

    #[repr(C)]
    struct IUnknownVtbl {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HResult,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
    }

    #[repr(C)]
    struct IMMDeviceEnumeratorVtbl {
        base: IUnknownVtbl,
        enum_audio_endpoints: ComMethod,
        get_default_audio_endpoint:
            unsafe extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> HResult,
        get_device: ComMethod,
        register_endpoint_notification_callback: ComMethod,
        unregister_endpoint_notification_callback: ComMethod,
    }

    #[repr(C)]
    struct IMMDeviceVtbl {
        base: IUnknownVtbl,
        activate: unsafe extern "system" fn(
            *mut c_void,
            *const Guid,
            u32,
            *const c_void,
            *mut *mut c_void,
        ) -> HResult,
        open_property_store: ComMethod,
        get_id: ComMethod,
        get_state: ComMethod,
    }

    #[repr(C)]
    struct IAudioClientVtbl {
        base: IUnknownVtbl,
        initialize: unsafe extern "system" fn(
            *mut c_void,
            i32,
            u32,
            i64,
            i64,
            *const WaveFormatEx,
            *const Guid,
        ) -> HResult,
        get_buffer_size: unsafe extern "system" fn(*mut c_void, *mut u32) -> HResult,
        get_stream_latency: ComMethod,
        get_current_padding: unsafe extern "system" fn(*mut c_void, *mut u32) -> HResult,
        is_format_supported: ComMethod,
        get_mix_format:
            unsafe extern "system" fn(*mut c_void, *mut *mut WaveFormatEx) -> HResult,
        get_device_period: ComMethod,
        start: unsafe extern "system" fn(*mut c_void) -> HResult,
        stop: unsafe extern "system" fn(*mut c_void) -> HResult,
        reset: unsafe extern "system" fn(*mut c_void) -> HResult,
        set_event_handle: ComMethod,
        get_service:
            unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HResult,
    }

    #[repr(C)]
    struct IAudioRenderClientVtbl {
        base: IUnknownVtbl,
        get_buffer: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u8) -> HResult,
        release_buffer: unsafe extern "system" fn(*mut c_void, u32, u32) -> HResult,
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, co_init: u32) -> HResult;
        fn CoUninitialize();
        fn CoCreateInstance(
            clsid: *const Guid,
            outer: *mut c_void,
            cls_context: u32,
            iid: *const Guid,
            out: *mut *mut c_void,
        ) -> HResult;
        fn CoTaskMemFree(ptr: *mut c_void);
    }

    fn check(hr: HResult, what: &str) -> Result<(), String> {
        if hr < 0 {
            Err(format!("{what} thất bại (HRESULT 0x{:08X})", hr as u32))
        } else {
            Ok(())
        }
    }

    unsafe fn release(ptr: *mut c_void) {
        if !ptr.is_null() {
            let vtbl = *(ptr as *const *const IUnknownVtbl);
            ((*vtbl).release)(ptr);
        }
    }

    struct WasapiClient {
        enumerator: *mut c_void,
        device: *mut c_void,
        client: *mut c_void,
        render: *mut c_void,
        buffer_frames: u32,
        converter: AudioConverter,
        started: bool,
    }

    impl WasapiClient {
        fn empty(converter: AudioConverter) -> Self {
            Self {
                enumerator: null_mut(),
                device: null_mut(),
                client: null_mut(),
                render: null_mut(),
                buffer_frames: 0,
                converter,
                started: false,
            }
        }

        unsafe fn client_vtbl(&self) -> *const IAudioClientVtbl {
            *(self.client as *const *const IAudioClientVtbl)
        }

        unsafe fn render_vtbl(&self) -> *const IAudioRenderClientVtbl {
            *(self.render as *const *const IAudioRenderClientVtbl)
        }

        /// Dừng tiếng ngay: Stop + Reset xóa phần đệm còn trong thiết
        /// bị để không phát nốt phần đã ghi sau lệnh dừng.
        fn close(&mut self) {
            unsafe {
                if !self.client.is_null() && self.started {
                    let vtbl = self.client_vtbl();
                    let _ = ((*vtbl).stop)(self.client);
                    let _ = ((*vtbl).reset)(self.client);
                    self.started = false;
                }
            }
        }
    }

    impl Drop for WasapiClient {
        fn drop(&mut self) {
            self.close();
            unsafe {
                release(self.render);
                release(self.client);
                release(self.device);
                release(self.enumerator);
            }
        }
    }

    /// Đọc mix-format của thiết bị (có thể là WAVEFORMATEXTENSIBLE).
    /// Trả (tần số, kênh, định dạng mẫu, block_align).
    unsafe fn parse_mix_format(
        fmt: *const WaveFormatEx,
    ) -> Result<(u32, u8, DstSampleFormat, usize), String> {
        if fmt.is_null() {
            return Err("Thiết bị phát không trả mix-format".to_string());
        }
        let format_tag = std::ptr::read_unaligned(std::ptr::addr_of!((*fmt).format_tag));
        let channels = std::ptr::read_unaligned(std::ptr::addr_of!((*fmt).channels));
        let rate = std::ptr::read_unaligned(std::ptr::addr_of!((*fmt).samples_per_sec));
        let block_align = std::ptr::read_unaligned(std::ptr::addr_of!((*fmt).block_align));
        let bits = std::ptr::read_unaligned(std::ptr::addr_of!((*fmt).bits_per_sample));
        let cb_size = std::ptr::read_unaligned(std::ptr::addr_of!((*fmt).cb_size));
        let effective_tag = if format_tag == WAVE_FORMAT_EXTENSIBLE && cb_size >= 22 {
            // SubFormat GUID nằm sau WAVEFORMATEX (18 byte) + Samples
            // (2 byte) + ChannelMask (4 byte); data1 = 1 PCM / 3 float.
            let sub_data1 =
                std::ptr::read_unaligned((fmt as *const u8).add(24) as *const u32);
            match sub_data1 {
                1 => WAVE_FORMAT_PCM,
                3 => WAVE_FORMAT_IEEE_FLOAT,
                _ => format_tag,
            }
        } else {
            format_tag
        };
        let sample_format = match (effective_tag, bits) {
            (WAVE_FORMAT_PCM, 16) => DstSampleFormat::I16,
            (WAVE_FORMAT_PCM, 32) => DstSampleFormat::I32,
            (WAVE_FORMAT_IEEE_FLOAT, 32) => DstSampleFormat::F32,
            _ => {
                return Err(format!(
                    "Định dạng mix của thiết bị phát chưa hỗ trợ (tag {format_tag}, {bits} bit, {channels} kênh, {rate} Hz)"
                ))
            }
        };
        if !(1..=8).contains(&channels) || !(8_000..=192_000).contains(&rate) {
            return Err(format!(
                "Mix-format thiết bị phát không hợp lệ ({channels} kênh, {rate} Hz)"
            ));
        }
        let packed = usize::from(channels) * sample_format.bytes();
        if usize::from(block_align) < packed {
            return Err(format!(
                "Mix-format thiết bị phát có block_align {block_align} nhỏ hơn khung mẫu {packed} byte"
            ));
        }
        Ok((rate, channels as u8, sample_format, usize::from(block_align)))
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum OpenMode {
        AutoConvert,
        MixFormat,
    }

    fn open_client(
        sample_rate: u16,
        channels: u8,
        mode: OpenMode,
    ) -> Result<(WasapiClient, String), String> {
        unsafe {
            let mut wasapi = WasapiClient::empty(AudioConverter::new(
                u32::from(sample_rate),
                channels,
                u32::from(sample_rate),
                channels,
                DstSampleFormat::I16,
                usize::from(channels) * 2,
            ));
            check(
                CoCreateInstance(
                    &CLSID_MM_DEVICE_ENUMERATOR,
                    null_mut(),
                    CLSCTX_ALL,
                    &IID_IMM_DEVICE_ENUMERATOR,
                    &mut wasapi.enumerator,
                ),
                "Tạo MMDeviceEnumerator",
            )?;
            let enum_vtbl =
                *(wasapi.enumerator as *const *const IMMDeviceEnumeratorVtbl);
            let hr = ((*enum_vtbl).get_default_audio_endpoint)(
                wasapi.enumerator,
                E_RENDER,
                E_CONSOLE,
                &mut wasapi.device,
            );
            if hr == E_NOTFOUND {
                return Err(
                    "Máy không có thiết bị phát âm thanh mặc định (chưa cắm loa/tai nghe hoặc thiết bị đang tắt). Chiếu hình vẫn chạy, chỉ không có tiếng."
                        .to_string(),
                );
            }
            check(hr, "Lấy thiết bị phát âm thanh mặc định")?;
            if wasapi.device.is_null() {
                return Err(
                    "Máy không có thiết bị phát âm thanh mặc định. Chiếu hình vẫn chạy, chỉ không có tiếng."
                        .to_string(),
                );
            }
            let device_vtbl = *(wasapi.device as *const *const IMMDeviceVtbl);
            check(
                ((*device_vtbl).activate)(
                    wasapi.device,
                    &IID_IAUDIO_CLIENT,
                    CLSCTX_ALL,
                    std::ptr::null(),
                    &mut wasapi.client,
                ),
                "Kích hoạt IAudioClient trên thiết bị phát",
            )?;
            let client_vtbl = wasapi.client_vtbl();

            let summary = match mode {
                OpenMode::AutoConvert => {
                    let format = WaveFormatEx {
                        format_tag: WAVE_FORMAT_PCM,
                        channels: u16::from(channels),
                        samples_per_sec: u32::from(sample_rate),
                        avg_bytes_per_sec: u32::from(sample_rate)
                            * u32::from(channels)
                            * 2,
                        block_align: u16::from(channels) * 2,
                        bits_per_sample: 16,
                        cb_size: 0,
                    };
                    check(
                        ((*client_vtbl).initialize)(
                            wasapi.client,
                            AUDCLNT_SHAREMODE_SHARED,
                            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                            BUFFER_DURATION_100NS,
                            0,
                            &format,
                            std::ptr::null(),
                        ),
                        "Khởi tạo luồng phát WASAPI (AUTOCONVERTPCM)",
                    )?;
                    format!(
                        "Đã bắt đầu phát âm thanh chiếu {sample_rate} Hz, {channels} kênh qua thiết bị phát mặc định"
                    )
                }
                OpenMode::MixFormat => {
                    let mut mix: *mut WaveFormatEx = null_mut();
                    check(
                        ((*client_vtbl).get_mix_format)(wasapi.client, &mut mix),
                        "Đọc mix-format thiết bị phát",
                    )?;
                    let parsed = parse_mix_format(mix);
                    let init_result = match &parsed {
                        Ok(_) => check(
                            ((*client_vtbl).initialize)(
                                wasapi.client,
                                AUDCLNT_SHAREMODE_SHARED,
                                0,
                                BUFFER_DURATION_100NS,
                                0,
                                mix,
                                std::ptr::null(),
                            ),
                            "Khởi tạo luồng phát WASAPI (mix-format)",
                        ),
                        Err(_) => Ok(()),
                    };
                    CoTaskMemFree(mix as *mut c_void);
                    let (dst_rate, dst_channels, dst_format, dst_stride) = parsed?;
                    init_result?;
                    wasapi.converter = AudioConverter::new(
                        u32::from(sample_rate),
                        channels,
                        dst_rate,
                        dst_channels,
                        dst_format,
                        dst_stride,
                    );
                    format!(
                        "Đã bắt đầu phát âm thanh chiếu {sample_rate} Hz, {channels} kênh qua thiết bị phát mặc định (chuyển sang {dst_rate} Hz, {dst_channels} kênh)"
                    )
                }
            };

            check(
                ((*client_vtbl).get_buffer_size)(wasapi.client, &mut wasapi.buffer_frames),
                "Đọc kích thước đệm WASAPI",
            )?;
            if wasapi.buffer_frames == 0 {
                return Err("Đệm phát WASAPI có kích thước 0 khung".to_string());
            }
            check(
                ((*client_vtbl).get_service)(
                    wasapi.client,
                    &IID_IAUDIO_RENDER_CLIENT,
                    &mut wasapi.render,
                ),
                "Lấy IAudioRenderClient",
            )?;
            let _ = S_OK;
            Ok((wasapi, summary))
        }
    }

    fn open_with_fallback(
        sample_rate: u16,
        channels: u8,
    ) -> Result<(WasapiClient, String), String> {
        match open_client(sample_rate, channels, OpenMode::AutoConvert) {
            Ok(opened) => Ok(opened),
            Err(auto_err) => match open_client(sample_rate, channels, OpenMode::MixFormat) {
                Ok(opened) => Ok(opened),
                Err(mix_err) => Err(format!(
                    "Không mở được thiết bị phát âm thanh mặc định: {auto_err} Dự phòng mix-format cũng lỗi: {mix_err} Chiếu hình vẫn chạy, chỉ không có tiếng."
                )),
            },
        }
    }

    enum PlayOutcome {
        Stopped,
        Error(String),
    }

    fn play_loop(
        wasapi: &mut WasapiClient,
        inner: &Arc<PlayerInner>,
        generation: u64,
    ) -> PlayOutcome {
        let mut first_chunk_at: Option<Instant> = None;
        let mut frames: Vec<[i16; 2]> = Vec::new();
        loop {
            if inner.should_stop(generation) {
                wasapi.close();
                return PlayOutcome::Stopped;
            }
            if !wasapi.started {
                let queued_ms = inner
                    .queue
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .queued_ms();
                if queued_ms > 0 && first_chunk_at.is_none() {
                    first_chunk_at = Some(Instant::now());
                }
                let waited_enough = first_chunk_at
                    .map(|t| t.elapsed() >= Duration::from_millis(PREBUFFER_TIMEOUT_MS))
                    .unwrap_or(false);
                if queued_ms >= PREBUFFER_MS || (queued_ms > 0 && waited_enough) {
                    let hr = unsafe {
                        let vtbl = wasapi.client_vtbl();
                        ((*vtbl).start)(wasapi.client)
                    };
                    if let Err(e) = check(hr, "Bắt đầu luồng phát WASAPI") {
                        return PlayOutcome::Error(e);
                    }
                    wasapi.started = true;
                } else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
            }

            let mut padding: u32 = 0;
            let hr = unsafe {
                let vtbl = wasapi.client_vtbl();
                ((*vtbl).get_current_padding)(wasapi.client, &mut padding)
            };
            if let Err(e) = check(hr, "Đọc lượng đệm WASAPI đang chờ phát") {
                return PlayOutcome::Error(e);
            }
            let available = wasapi.buffer_frames.saturating_sub(padding);
            if available == 0 {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            // Ghi tối đa ~100 ms mỗi vòng để không dồn cả hàng đợi vào
            // đệm thiết bị làm tăng độ trễ.
            let max_fill = (wasapi.converter.dst_rate / 10).max(1);
            let want = available.min(max_fill) as usize;

            let needed = wasapi.converter.needed_src_frames(want);
            if wasapi.converter.buffered_frames() < needed {
                frames.clear();
                let missing = needed - wasapi.converter.buffered_frames();
                inner
                    .queue
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .pop_frames_into(&mut frames, missing, inner.arrival_ms());
                wasapi.converter.push_frames(&frames);
            }
            if !wasapi.converter.can_render() {
                // Hết mẫu (mạng thưa): để thiết bị tự im lặng, không ghi
                // đệm im lặng dài khiến chunk sau bị trễ.
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }

            let mut data: *mut u8 = null_mut();
            let hr = unsafe {
                let vtbl = wasapi.render_vtbl();
                ((*vtbl).get_buffer)(wasapi.render, want as u32, &mut data)
            };
            if let Err(e) = check(hr, "Lấy đệm ghi WASAPI") {
                return PlayOutcome::Error(e);
            }
            if data.is_null() {
                return PlayOutcome::Error(
                    "WASAPI trả đệm ghi rỗng (con trỏ null)".to_string(),
                );
            }
            let stride = wasapi.converter.dst_stride;
            let dst = unsafe { std::slice::from_raw_parts_mut(data, want * stride) };
            let rendered = wasapi.converter.render_into(dst, want);
            let hr = unsafe {
                let vtbl = wasapi.render_vtbl();
                ((*vtbl).release_buffer)(wasapi.render, rendered as u32, 0)
            };
            if let Err(e) = check(hr, "Trả đệm ghi WASAPI") {
                return PlayOutcome::Error(e);
            }
            if rendered == 0 {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    pub(super) fn run_player(
        inner: Arc<PlayerInner>,
        generation: u64,
        sample_rate: u16,
        channels: u8,
        init_tx: Sender<Result<String, String>>,
    ) {
        let co_hr = unsafe { CoInitializeEx(null_mut(), COINIT_MULTITHREADED) };
        if co_hr < 0 && co_hr != RPC_E_CHANGED_MODE {
            let err = format!(
                "Không khởi tạo được COM cho luồng phát âm thanh (HRESULT 0x{:08X}). Chiếu hình vẫn chạy, chỉ không có tiếng.",
                co_hr as u32
            );
            eprintln!("[QLPM-AI] Âm thanh chiếu không khởi động được: {err}");
            *inner.last_error.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(err.clone());
            inner.active.store(false, Ordering::SeqCst);
            let _ = init_tx.send(Err(err));
            return;
        }
        let com_initialized = co_hr >= 0;

        let mut init_tx = Some(init_tx);
        let mut failures = 0u32;
        loop {
            if inner.should_stop(generation) {
                break;
            }
            match open_with_fallback(sample_rate, channels) {
                Ok((mut wasapi, summary)) => {
                    if let Some(tx) = init_tx.take() {
                        let _ = tx.send(Ok(summary));
                    }
                    match play_loop(&mut wasapi, &inner, generation) {
                        PlayOutcome::Stopped => break,
                        PlayOutcome::Error(err) => {
                            // Thiết bị bị rút/đổi giữa chừng: thử mở lại
                            // vài lần, bỏ mẫu cũ để không phát trễ.
                            eprintln!("[QLPM-AI] Âm thanh chiếu lỗi giữa chừng: {err}");
                            *inner
                                .last_error
                                .lock()
                                .unwrap_or_else(|e| e.into_inner()) = Some(err);
                            failures += 1;
                            if failures > 2 || inner.should_stop(generation) {
                                inner.active.store(false, Ordering::SeqCst);
                                break;
                            }
                            inner
                                .queue
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .clear();
                            wait_retry(&inner, generation);
                        }
                    }
                }
                Err(err) => {
                    if let Some(tx) = init_tx.take() {
                        // Lỗi ngay lần mở đầu (thường là không có thiết
                        // bị): báo thẳng về ack, không thử lại vòng lặp.
                        // Nếu ack đã timeout trước đó thì log này là nơi
                        // ghi rõ lý do trên máy trạm.
                        eprintln!("[QLPM-AI] Âm thanh chiếu không mở được thiết bị phát: {err}");
                        *inner
                            .last_error
                            .lock()
                            .unwrap_or_else(|e| e.into_inner()) = Some(err.clone());
                        inner.active.store(false, Ordering::SeqCst);
                        let _ = tx.send(Err(err));
                        break;
                    }
                    eprintln!("[QLPM-AI] Âm thanh chiếu mở lại thiết bị lỗi: {err}");
                    *inner.last_error.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(err);
                    failures += 1;
                    if failures > 2 || inner.should_stop(generation) {
                        inner.active.store(false, Ordering::SeqCst);
                        break;
                    }
                    wait_retry(&inner, generation);
                }
            }
        }

        if com_initialized {
            unsafe { CoUninitialize() };
        }
    }

    fn wait_retry(inner: &Arc<PlayerInner>, generation: u64) {
        for _ in 0..100 {
            if inner.should_stop(generation) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm_chunk(frames: usize, value: i16) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(frames * 2);
        for _ in 0..frames {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    /// Chunk ~100 ms mono 22050 Hz.
    const CHUNK_FRAMES: usize = 2_205;

    #[test]
    fn jitter_queue_caps_at_600ms_dropping_oldest() {
        let mut queue = JitterQueue::new(22_050, 1);
        // 10 chunk x 100 ms = 1000 ms: chỉ giữ ~600 ms mới nhất.
        for seq in 1..=10u64 {
            assert!(queue.push(
                seq,
                seq * 100,
                pcm_chunk(CHUNK_FRAMES, seq as i16),
                seq * 100,
            ));
        }
        assert!(queue.queued_ms() <= MAX_JITTER_QUEUE_MS);
        assert_eq!(queue.chunks.len(), 6);
        assert_eq!(queue.chunks_dropped_old, 4);
        // Chunk cũ nhất còn lại là seq 5, thứ tự phát đúng.
        let mut out = Vec::new();
        assert_eq!(queue.pop_frames_into(&mut out, 1, 1_000), 1);
        assert_eq!(out[0], [5, 5]);
    }

    #[test]
    fn jitter_queue_drops_duplicate_and_out_of_order_seq() {
        let mut queue = JitterQueue::new(22_050, 1);
        assert!(queue.push(5, 500, pcm_chunk(CHUNK_FRAMES, 5), 0));
        assert!(!queue.push(5, 500, pcm_chunk(CHUNK_FRAMES, 5), 10));
        assert!(!queue.push(4, 400, pcm_chunk(CHUNK_FRAMES, 4), 20));
        assert!(queue.push(6, 600, pcm_chunk(CHUNK_FRAMES, 6), 30));
        assert_eq!(queue.chunks_accepted, 2);
        assert_eq!(queue.chunks_dropped_stale, 2);
        assert_eq!(queue.last_seq, Some(6));
    }

    #[test]
    fn jitter_queue_drops_stale_timestamp_and_purges_after_pause() {
        let mut queue = JitterQueue::new(22_050, 1);
        assert!(queue.push(1, 10_000, pcm_chunk(CHUNK_FRAMES, 1), 0));
        // Timestamp cũ hơn chunk mới nhất quá 600 ms: bỏ.
        assert!(!queue.push(2, 9_000, pcm_chunk(CHUNK_FRAMES, 2), 10));
        // Giáo viên tạm dừng 5 giây rồi phát tiếp: chunk chờ cũ bị bỏ
        // để tiếng bắt kịp hình, không phát nốt phần đã lỗi thời.
        assert!(queue.push(3, 15_000, pcm_chunk(CHUNK_FRAMES, 3), 5_000));
        assert_eq!(queue.chunks.len(), 1);
        assert_eq!(queue.chunks_dropped_old, 1);
        let mut out = Vec::new();
        assert_eq!(queue.pop_frames_into(&mut out, 1, 5_000), 1);
        assert_eq!(out[0], [3, 3]);
    }

    #[test]
    fn jitter_queue_trims_oversized_chunk_to_newest_600ms() {
        let mut queue = JitterQueue::new(22_050, 1);
        // Một chunk 1 giây: chỉ giữ 600 ms đuôi.
        let mut pcm = pcm_chunk(22_050 - 13_230, 1);
        pcm.extend_from_slice(&pcm_chunk(13_230, 2));
        assert!(queue.push(1, 0, pcm, 0));
        assert_eq!(queue.queued_ms(), MAX_JITTER_QUEUE_MS);
        let mut out = Vec::new();
        assert_eq!(queue.pop_frames_into(&mut out, 1, 0), 1);
        assert_eq!(out[0], [2, 2], "phần đầu quá cũ phải bị cắt");
    }

    #[test]
    fn jitter_queue_pop_partial_chunk_keeps_order_and_remainder() {
        let mut queue = JitterQueue::new(22_050, 2);
        // Stereo: L=100, R=-100 xen kẽ.
        let mut pcm = Vec::new();
        for _ in 0..10 {
            pcm.extend_from_slice(&100i16.to_le_bytes());
            pcm.extend_from_slice(&(-100i16).to_le_bytes());
        }
        assert!(queue.push(1, 0, pcm, 0));
        let mut out = Vec::new();
        assert_eq!(queue.pop_frames_into(&mut out, 4, 0), 4);
        assert!(out.iter().all(|f| *f == [100, -100]));
        assert_eq!(queue.queued_frames, 6);
        out.clear();
        assert_eq!(queue.pop_frames_into(&mut out, 100, 0), 6);
        assert_eq!(queue.queued_frames, 0);
        assert!(queue.chunks.is_empty());
    }

    #[test]
    fn jitter_queue_drops_long_waiting_chunk_when_newer_exists() {
        let mut queue = JitterQueue::new(22_050, 1);
        assert!(queue.push(1, 0, pcm_chunk(CHUNK_FRAMES, 1), 0));
        assert!(queue.push(2, 100, pcm_chunk(CHUNK_FRAMES, 2), 100));
        // Phát bị kẹt 2 giây (thiết bị bận): khi lấy mẫu, chunk chờ
        // quá lâu bị bỏ để không phát trễ dần.
        let mut out = Vec::new();
        assert_eq!(queue.pop_frames_into(&mut out, 1, 2_000), 1);
        assert_eq!(out[0], [2, 2]);
        assert_eq!(queue.chunks_dropped_old, 1);
    }

    #[test]
    fn converter_identity_mono_i16() {
        let mut conv = AudioConverter::new(22_050, 1, 22_050, 1, DstSampleFormat::I16, 2);
        conv.push_frames(&[[100, 100], [200, 200], [300, 300]]);
        let mut dst = vec![0u8; 6];
        assert_eq!(conv.render_into(&mut dst, 3), 3);
        let samples: Vec<i16> = dst
            .chunks_exact(2)
            .map(|c| i16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(samples, vec![100, 200, 300]);
    }

    #[test]
    fn converter_resamples_mono_to_stereo_float() {
        // 22050 -> 48000 Hz, mono -> stereo float32 (mix-format phổ biến).
        let mut conv = AudioConverter::new(22_050, 1, 48_000, 2, DstSampleFormat::F32, 8);
        let frames: Vec<[i16; 2]> = (0..2_205).map(|_| [16_384, 16_384]).collect();
        conv.push_frames(&frames);
        let mut dst = vec![0u8; 480 * 8];
        let rendered = conv.render_into(&mut dst, 480);
        assert_eq!(rendered, 480);
        for frame in dst.chunks_exact(8) {
            let l = f32::from_le_bytes(frame[0..4].try_into().unwrap());
            let r = f32::from_le_bytes(frame[4..8].try_into().unwrap());
            assert!((l - 0.5).abs() < 0.001, "L={l}");
            assert!((r - 0.5).abs() < 0.001, "R={r}");
        }
        // 480 khung đích ở 48 kHz tiêu thụ ~220 khung nguồn.
        assert!(conv.buffered_frames() < 2_205 - 200);
        assert!(conv.buffered_frames() > 2_205 - 240);
    }

    #[test]
    fn converter_underrun_renders_only_available() {
        let mut conv = AudioConverter::new(22_050, 1, 48_000, 2, DstSampleFormat::F32, 8);
        conv.push_frames(&[[1_000, 1_000], [2_000, 2_000]]);
        let mut dst = vec![0u8; 480 * 8];
        let rendered = conv.render_into(&mut dst, 480);
        assert!(rendered > 0 && rendered < 10, "rendered={rendered}");
    }

    #[test]
    fn headless_player_start_push_stop_and_restart() {
        let player = BroadcastAudioPlayer::new();
        // Chưa start: chunk bị bỏ, không crash.
        player.push_chunk(1, 0, pcm_chunk(CHUNK_FRAMES, 1));
        assert!(!player.snapshot().active);

        let summary = player.start(22_050, 1, false).unwrap();
        assert!(summary.contains("22050"));
        player.push_chunk(1, 0, pcm_chunk(CHUNK_FRAMES, 1));
        player.push_chunk(2, 100, pcm_chunk(CHUNK_FRAMES, 2));
        player.push_chunk(2, 100, pcm_chunk(CHUNK_FRAMES, 2)); // trùng seq
        let snap = player.snapshot();
        assert!(snap.active);
        assert_eq!(snap.chunks_accepted, 2);
        assert_eq!(snap.chunks_dropped_stale, 1);
        assert_eq!(snap.queued_chunks, 2);

        // Start trùng: phiên cũ dừng, seq đếm lại từ đầu được.
        player.start(22_050, 1, false).unwrap();
        player.push_chunk(1, 0, pcm_chunk(CHUNK_FRAMES, 1));
        assert_eq!(player.snapshot().chunks_accepted, 1);

        assert!(player.stop());
        let snap = player.snapshot();
        assert!(!snap.active);
        assert_eq!(snap.queued_chunks, 0);
        assert_eq!(snap.queued_ms, 0);
        // Sau stop chunk không vào hàng đợi nữa; stop lần nữa an toàn.
        player.push_chunk(2, 100, pcm_chunk(CHUNK_FRAMES, 2));
        assert_eq!(player.snapshot().queued_chunks, 0);
        assert!(!player.stop());

        // Định dạng không hợp lệ bị từ chối rõ ràng.
        assert!(player.start(4_000, 1, false).is_err());
        assert!(player.start(22_050, 3, false).is_err());
    }
}
