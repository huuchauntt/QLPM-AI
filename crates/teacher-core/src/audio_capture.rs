//! Thu tiếng đầu ra máy giáo viên cho chiếu kèm âm thanh (QLPM-AI v1.2).
//!
//! - Windows: WASAPI loopback FFI thuần (COM qua `ole32`, không thêm
//!   dependency): lấy thiết bị render mặc định, mở `IAudioClient` ở chế
//!   độ shared + `AUDCLNT_STREAMFLAGS_LOOPBACK`, đọc gói qua
//!   `IAudioCaptureClient`.
//! - Mix format của thiết bị có thể là float32 / int16 / int32, đa kênh,
//!   sample rate bất kỳ (thường 44100/48000 Hz): toàn bộ được trộn về
//!   mono, resample tuyến tính về 22050 Hz và đóng gói PCM16 little-endian
//!   thành từng chunk ~100 ms (2205 mẫu) kèm `timestamp_ms` tính từ đầu
//!   phiên thu (theo số mẫu đã phát, nên không trôi theo đồng hồ hệ thống).
//! - Khi máy giáo viên không phát tiếng, WASAPI loopback có thể không
//!   giao gói nào; luồng thu tự chèn chunk im lặng để dòng tiếng phía
//!   học sinh không bị đói và mốc thời gian vẫn liên tục.
//! - Non-Windows / không có thiết bị / format không hỗ trợ: trả `Err`
//!   với thông điệp rõ ràng; phía chiếu hình vẫn chạy bình thường, lỗi
//!   chỉ hiện ở trạng thái âm thanh.

use std::sync::atomic::AtomicBool;
#[cfg(windows)]
use std::sync::atomic::Ordering;

/// Sample rate đích trên dây (khớp `BROADCAST_AUDIO_SAMPLE_RATE` của
/// `qlpm-common`): PCM16 mono 22050 Hz ≈ 0,35 Mbps mỗi máy.
pub const TARGET_SAMPLE_RATE: u32 = 22_050;
/// Số mẫu mỗi chunk (~100 ms ở 22050 Hz).
pub const CHUNK_SAMPLES: usize = (TARGET_SAMPLE_RATE / 10) as usize;

/// Định dạng mẫu của mix format thiết bị đầu ra.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleFormat {
    Float32,
    Int16,
    Int32,
}

impl SampleFormat {
    pub fn bytes_per_sample(self) -> usize {
        match self {
            Self::Float32 | Self::Int32 => 4,
            Self::Int16 => 2,
        }
    }
}

/// Giải mã một khối mẫu interleaved đa kênh thành mono `f32` trong
/// khoảng [-1, 1] (trung bình các kênh, kẹp biên). `silent` là cờ
/// `AUDCLNT_BUFFERFLAGS_SILENT`: nội dung buffer không xác định, coi
/// như im lặng tuyệt đối. Byte thừa cuối khối (không đủ một frame) bị
/// bỏ qua thay vì gây lỗi.
pub fn decode_interleaved_to_mono(
    bytes: &[u8],
    format: SampleFormat,
    channels: usize,
    silent: bool,
) -> Vec<f32> {
    let channels = channels.max(1);
    let frame_bytes = format.bytes_per_sample() * channels;
    let frames = bytes.len() / frame_bytes;
    if silent {
        return vec![0.0; frames];
    }
    let mut out = Vec::with_capacity(frames);
    for frame in 0..frames {
        let base = frame * frame_bytes;
        let mut sum = 0.0f32;
        for ch in 0..channels {
            let off = base + ch * format.bytes_per_sample();
            let sample = match format {
                SampleFormat::Float32 => {
                    f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap_or([0; 4]))
                }
                SampleFormat::Int16 => {
                    f32::from(i16::from_le_bytes(
                        bytes[off..off + 2].try_into().unwrap_or([0; 2]),
                    )) / 32_768.0
                }
                SampleFormat::Int32 => {
                    i32::from_le_bytes(bytes[off..off + 4].try_into().unwrap_or([0; 4])) as f32
                        / 2_147_483_648.0
                }
            };
            sum += if sample.is_finite() { sample } else { 0.0 };
        }
        out.push((sum / channels as f32).clamp(-1.0, 1.0));
    }
    out
}

/// Resample tuyến tính streaming từ `src_rate` về [`TARGET_SAMPLE_RATE`].
/// Giữ vị trí đọc phân số giữa các lần `push` nên chunk biên không bị
/// giật/đứt mẫu; bộ đệm chỉ giữ phần chưa tiêu thụ.
pub struct MonoResampler {
    src_rate: u32,
    pending: Vec<f32>,
    /// Vị trí đọc (theo mẫu nguồn) trong `pending`.
    pos: f64,
}

impl MonoResampler {
    pub fn new(src_rate: u32) -> Self {
        Self {
            src_rate: src_rate.max(1),
            pending: Vec::new(),
            pos: 0.0,
        }
    }

    /// Nạp mẫu mono nguồn, trả các mẫu PCM16 đích đã đủ dữ liệu để nội suy.
    pub fn push(&mut self, mono: &[f32]) -> Vec<i16> {
        self.pending.extend_from_slice(mono);
        let step = f64::from(self.src_rate) / f64::from(TARGET_SAMPLE_RATE);
        let mut out = Vec::new();
        while self.pos + 1.0 < self.pending.len() as f64 {
            let idx = self.pos.floor() as usize;
            let frac = (self.pos - idx as f64) as f32;
            let a = self.pending[idx];
            let b = self.pending[idx + 1];
            out.push(f32_to_pcm16(a + (b - a) * frac));
            self.pos += step;
        }
        let consumed = (self.pos.floor() as usize).min(self.pending.len());
        if consumed > 0 {
            self.pending.drain(..consumed);
            self.pos -= consumed as f64;
        }
        out
    }
}

pub fn f32_to_pcm16(sample: f32) -> i16 {
    if !sample.is_finite() {
        return 0;
    }
    (sample.clamp(-1.0, 1.0) * 32_767.0).round() as i16
}

/// Đóng gói PCM16 thành byte little-endian trên dây.
pub fn pcm16_to_le_bytes(samples: &[i16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Chuyển đổi một khối hoàn chỉnh (dùng cho test và đường dự phòng):
/// decode -> trộn mono -> resample -> PCM16 LE.
pub fn convert_to_pcm16_mono_22050(
    bytes: &[u8],
    format: SampleFormat,
    channels: usize,
    src_rate: u32,
) -> Vec<u8> {
    let mono = decode_interleaved_to_mono(bytes, format, channels, false);
    let mut resampler = MonoResampler::new(src_rate);
    pcm16_to_le_bytes(&resampler.push(&mono))
}

/// Gom mẫu PCM16 thành chunk đúng [`CHUNK_SAMPLES`] mẫu kèm timestamp
/// (ms từ đầu phiên, theo số mẫu đã phát trước chunk).
pub struct ChunkEmitter {
    buffer: Vec<i16>,
    emitted_samples: u64,
}

impl ChunkEmitter {
    pub fn new() -> Self {
        Self {
            buffer: Vec::with_capacity(CHUNK_SAMPLES * 2),
            emitted_samples: 0,
        }
    }

    pub fn emitted_samples(&self) -> u64 {
        self.emitted_samples
    }

    /// Nạp mẫu; gọi `sink(timestamp_ms, pcm_bytes)` cho mỗi chunk đủ 100 ms.
    pub fn push(&mut self, samples: &[i16], sink: &mut dyn FnMut(u64, Vec<u8>)) {
        self.buffer.extend_from_slice(samples);
        while self.buffer.len() >= CHUNK_SAMPLES {
            let chunk: Vec<i16> = self.buffer.drain(..CHUNK_SAMPLES).collect();
            let timestamp_ms = self.emitted_samples * 1_000 / u64::from(TARGET_SAMPLE_RATE);
            self.emitted_samples += CHUNK_SAMPLES as u64;
            sink(timestamp_ms, pcm16_to_le_bytes(&chunk));
        }
    }

    /// Chèn im lặng cho đủ `samples` mẫu (khi thiết bị không giao gói).
    pub fn push_silence(&mut self, samples: usize, sink: &mut dyn FnMut(u64, Vec<u8>)) {
        if samples > 0 {
            self.push(&vec![0i16; samples], sink);
        }
    }
}

impl Default for ChunkEmitter {
    fn default() -> Self {
        Self::new()
    }
}

/// Thu loopback cho tới khi `stop` bật. `on_ready` được gọi một lần khi
/// thiết bị đã mở và bắt đầu thu (phía gọi gửi `BroadcastAudioStart` tại
/// thời điểm này, tránh báo có tiếng khi thiết bị lỗi). `sink` nhận
/// từng chunk PCM16 LE ~100 ms kèm timestamp_ms từ đầu phiên thu.
///
/// Trả `Err(thông điệp)` khi không mở được thiết bị / format không hỗ
/// trợ / lỗi giữa chừng; trả `Ok(())` khi dừng theo `stop`.
pub fn capture_loopback(
    stop: &AtomicBool,
    on_ready: &mut dyn FnMut(),
    sink: &mut dyn FnMut(u64, Vec<u8>),
) -> Result<(), String> {
    #[cfg(windows)]
    {
        win_wasapi::capture_loopback(stop, on_ready, sink)
    }
    #[cfg(not(windows))]
    {
        let _ = (stop, on_ready, sink);
        Err(
            "Âm thanh kèm hình chiếu chỉ thu được trên máy giáo viên chạy Windows \
             (WASAPI loopback); hệ điều hành hiện tại không hỗ trợ, hình chiếu vẫn chạy không tiếng."
                .to_string(),
        )
    }
}

#[cfg(windows)]
mod win_wasapi {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::time::{Duration, Instant};

    type HResult = i32;
    const S_OK: HResult = 0;
    const COINIT_MULTITHREADED: u32 = 0x0;
    const CLSCTX_ALL: u32 = 0x17;
    const E_RENDER: u32 = 0;
    const E_CONSOLE: u32 = 0;
    const AUDCLNT_SHAREMODE_SHARED: u32 = 0;
    const AUDCLNT_STREAMFLAGS_LOOPBACK: u32 = 0x0002_0000;
    const AUDCLNT_BUFFERFLAGS_SILENT: u32 = 0x2;
    const WAVE_FORMAT_PCM: u16 = 1;
    const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
    const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Eq)]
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
    const IID_IAUDIO_CAPTURE_CLIENT: Guid = Guid {
        data1: 0xC8AD_BD64,
        data2: 0xE71E,
        data3: 0x48A0,
        data4: [0xA4, 0xDE, 0x18, 0x5C, 0x39, 0x5C, 0xD3, 0x17],
    };
    /// KSDATAFORMAT_SUBTYPE_PCM / _IEEE_FLOAT (chỉ khác data1).
    fn subtype_guid(data1: u32) -> Guid {
        Guid {
            data1,
            data2: 0x0000,
            data3: 0x0010,
            data4: [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
        }
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *const c_void, co_init: u32) -> HResult;
        fn CoUninitialize();
        fn CoCreateInstance(
            clsid: *const Guid,
            outer: *mut c_void,
            cls_context: u32,
            iid: *const Guid,
            interface: *mut *mut c_void,
        ) -> HResult;
        fn CoTaskMemFree(mem: *mut c_void);
    }

    /// Gọi phương thức COM theo chỉ số vtable. Mọi interface WASAPI dùng
    /// ở đây đều bắt đầu bằng IUnknown (QueryInterface/AddRef/Release ở
    /// 0/1/2); chỉ số từng phương thức ghi tại điểm gọi.
    unsafe fn vtbl_fn<F: Copy>(interface: *mut c_void, index: usize) -> F {
        let vtbl = *(interface as *const *const usize);
        std::mem::transmute_copy(&*vtbl.add(index))
    }

    unsafe fn release(interface: *mut c_void) {
        if !interface.is_null() {
            let f: unsafe extern "system" fn(*mut c_void) -> u32 = vtbl_fn(interface, 2);
            f(interface);
        }
    }

    fn hr_err(context: &str, hr: HResult) -> String {
        format!("{context} (mã lỗi Windows 0x{:08X}).", hr as u32)
    }

    /// Đọc mix format: trả (định dạng mẫu, số kênh, sample rate).
    /// WAVEFORMATEX: tag(0) kênh(2) rate(4) avgBytes(8) blockAlign(12)
    /// bitsPerSample(14) cbSize(16); WAVEFORMATEXTENSIBLE thêm
    /// Samples(18) dwChannelMask(22) SubFormat GUID(24).
    unsafe fn parse_mix_format(fmt: *const u8) -> Result<(SampleFormat, usize, u32), String> {
        if fmt.is_null() {
            return Err("Thiết bị âm thanh không trả định dạng mix.".to_string());
        }
        let read_u16 = |off: usize| u16::from_le_bytes([*fmt.add(off), *fmt.add(off + 1)]);
        let read_u32 = |off: usize| {
            u32::from_le_bytes([
                *fmt.add(off),
                *fmt.add(off + 1),
                *fmt.add(off + 2),
                *fmt.add(off + 3),
            ])
        };
        let tag = read_u16(0);
        let channels = usize::from(read_u16(2));
        let sample_rate = read_u32(4);
        let bits = read_u16(14);
        if channels == 0 || channels > 32 || sample_rate == 0 {
            return Err(format!(
                "Định dạng âm thanh thiết bị không hợp lệ ({channels} kênh, {sample_rate} Hz)."
            ));
        }
        let is_float = match tag {
            WAVE_FORMAT_IEEE_FLOAT => true,
            WAVE_FORMAT_PCM => false,
            WAVE_FORMAT_EXTENSIBLE => {
                let sub = std::ptr::read_unaligned(fmt.add(24) as *const Guid);
                if sub == subtype_guid(3) {
                    true
                } else if sub == subtype_guid(1) {
                    false
                } else {
                    return Err(
                        "Định dạng âm thanh mở rộng của thiết bị không được hỗ trợ.".to_string(),
                    );
                }
            }
            _ => {
                return Err(format!(
                    "Định dạng âm thanh thiết bị (mã {tag}) không được hỗ trợ."
                ))
            }
        };
        let format = match (is_float, bits) {
            (true, 32) => SampleFormat::Float32,
            (false, 16) => SampleFormat::Int16,
            (false, 32) => SampleFormat::Int32,
            _ => {
                return Err(format!(
                    "Định dạng mẫu âm thanh {bits} bit{} không được hỗ trợ (cần float32/int16/int32).",
                    if is_float { " float" } else { "" }
                ))
            }
        };
        Ok((format, channels, sample_rate))
    }

    pub fn capture_loopback(
        stop: &AtomicBool,
        on_ready: &mut dyn FnMut(),
        sink: &mut dyn FnMut(u64, Vec<u8>),
    ) -> Result<(), String> {
        unsafe {
            let hr = CoInitializeEx(null(), COINIT_MULTITHREADED);
            // S_FALSE (1): COM đã khởi tạo trên luồng này, vẫn dùng được
            // và vẫn phải CoUninitialize cân bằng.
            if hr < 0 {
                return Err(hr_err("Không khởi tạo được COM để thu âm thanh", hr));
            }
            let result = capture_inner(stop, on_ready, sink);
            CoUninitialize();
            result
        }
    }

    unsafe fn capture_inner(
        stop: &AtomicBool,
        on_ready: &mut dyn FnMut(),
        sink: &mut dyn FnMut(u64, Vec<u8>),
    ) -> Result<(), String> {
        let mut enumerator: *mut c_void = null_mut();
        let hr = CoCreateInstance(
            &CLSID_MM_DEVICE_ENUMERATOR,
            null_mut(),
            CLSCTX_ALL,
            &IID_IMM_DEVICE_ENUMERATOR,
            &mut enumerator,
        );
        if hr != S_OK || enumerator.is_null() {
            return Err(hr_err(
                "Không mở được danh sách thiết bị âm thanh Windows",
                hr,
            ));
        }
        // IMMDeviceEnumerator::GetDefaultAudioEndpoint (vtable 4)
        let mut device: *mut c_void = null_mut();
        let get_default: unsafe extern "system" fn(
            *mut c_void,
            u32,
            u32,
            *mut *mut c_void,
        ) -> HResult = vtbl_fn(enumerator, 4);
        let hr = get_default(enumerator, E_RENDER, E_CONSOLE, &mut device);
        release(enumerator);
        if hr != S_OK || device.is_null() {
            return Err(hr_err(
                "Không tìm thấy thiết bị phát tiếng mặc định trên máy giáo viên \
                 (kiểm tra loa/tai nghe và thiết bị đầu ra mặc định của Windows)",
                hr,
            ));
        }
        // IMMDevice::Activate (vtable 3) -> IAudioClient
        let mut client: *mut c_void = null_mut();
        let activate: unsafe extern "system" fn(
            *mut c_void,
            *const Guid,
            u32,
            *mut c_void,
            *mut *mut c_void,
        ) -> HResult = vtbl_fn(device, 3);
        let hr = activate(
            device,
            &IID_IAUDIO_CLIENT,
            CLSCTX_ALL,
            null_mut(),
            &mut client,
        );
        release(device);
        if hr != S_OK || client.is_null() {
            return Err(hr_err("Không mở được phiên thu tiếng WASAPI", hr));
        }
        let result = run_client(client, stop, on_ready, sink);
        release(client);
        result
    }

    unsafe fn run_client(
        client: *mut c_void,
        stop: &AtomicBool,
        on_ready: &mut dyn FnMut(),
        sink: &mut dyn FnMut(u64, Vec<u8>),
    ) -> Result<(), String> {
        // IAudioClient::GetMixFormat (vtable 8)
        let mut mix_format: *mut u8 = null_mut();
        let get_mix: unsafe extern "system" fn(*mut c_void, *mut *mut u8) -> HResult =
            vtbl_fn(client, 8);
        let hr = get_mix(client, &mut mix_format);
        if hr != S_OK || mix_format.is_null() {
            return Err(hr_err("Không đọc được định dạng tiếng của thiết bị", hr));
        }
        let parsed = parse_mix_format(mix_format);
        let (format, channels, sample_rate) = match parsed {
            Ok(v) => v,
            Err(e) => {
                CoTaskMemFree(mix_format as *mut c_void);
                return Err(e);
            }
        };
        // IAudioClient::Initialize (vtable 3): shared + loopback, đệm
        // 200 ms (đơn vị 100 ns) đủ hấp thụ giật lịch trình mà không
        // thêm độ trễ đáng kể.
        let initialize: unsafe extern "system" fn(
            *mut c_void,
            u32,
            u32,
            i64,
            i64,
            *const u8,
            *const Guid,
        ) -> HResult = vtbl_fn(client, 3);
        let hr = initialize(
            client,
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            2_000_000,
            0,
            mix_format,
            null(),
        );
        CoTaskMemFree(mix_format as *mut c_void);
        if hr != S_OK {
            return Err(hr_err(
                "Không khởi tạo được thu tiếng đầu ra (loopback) trên thiết bị mặc định",
                hr,
            ));
        }
        // IAudioClient::GetService (vtable 14) -> IAudioCaptureClient
        let mut capture: *mut c_void = null_mut();
        let get_service: unsafe extern "system" fn(
            *mut c_void,
            *const Guid,
            *mut *mut c_void,
        ) -> HResult = vtbl_fn(client, 14);
        let hr = get_service(client, &IID_IAUDIO_CAPTURE_CLIENT, &mut capture);
        if hr != S_OK || capture.is_null() {
            return Err(hr_err("Không mở được kênh đọc gói tiếng WASAPI", hr));
        }
        // IAudioClient::Start (vtable 10)
        let start: unsafe extern "system" fn(*mut c_void) -> HResult = vtbl_fn(client, 10);
        let hr = start(client);
        if hr != S_OK {
            release(capture);
            return Err(hr_err("Không bắt đầu thu được tiếng đầu ra", hr));
        }
        on_ready();
        let result = pump_packets(capture, format, channels, sample_rate, stop, sink);
        // IAudioClient::Stop (vtable 11)
        let stop_client: unsafe extern "system" fn(*mut c_void) -> HResult = vtbl_fn(client, 11);
        let _ = stop_client(client);
        release(capture);
        result
    }

    unsafe fn pump_packets(
        capture: *mut c_void,
        format: SampleFormat,
        channels: usize,
        sample_rate: u32,
        stop: &AtomicBool,
        sink: &mut dyn FnMut(u64, Vec<u8>),
    ) -> Result<(), String> {
        // IAudioCaptureClient: GetBuffer 3, ReleaseBuffer 4, GetNextPacketSize 5
        let get_buffer: unsafe extern "system" fn(
            *mut c_void,
            *mut *mut u8,
            *mut u32,
            *mut u32,
            *mut u64,
            *mut u64,
        ) -> HResult = vtbl_fn(capture, 3);
        let release_buffer: unsafe extern "system" fn(*mut c_void, u32) -> HResult =
            vtbl_fn(capture, 4);
        let next_packet: unsafe extern "system" fn(*mut c_void, *mut u32) -> HResult =
            vtbl_fn(capture, 5);
        let frame_bytes = format.bytes_per_sample() * channels;
        let mut resampler = MonoResampler::new(sample_rate);
        let mut emitter = ChunkEmitter::new();
        let started = Instant::now();
        let mut last_packet_at = Instant::now();
        while !stop.load(Ordering::SeqCst) {
            let mut packet_frames: u32 = 0;
            let hr = next_packet(capture, &mut packet_frames);
            if hr != S_OK {
                return Err(hr_err(
                    "Mất kết nối tới thiết bị phát tiếng khi đang thu (thiết bị có thể đã bị rút/đổi)",
                    hr,
                ));
            }
            if packet_frames == 0 {
                // Không có gói: nếu đã lâu không nhận dữ liệu (máy không
                // phát tiếng, loopback ngừng giao gói) thì chèn im lặng
                // theo thời gian thực để dòng tiếng không bị đói.
                if last_packet_at.elapsed() > Duration::from_millis(150) {
                    let expected = (started.elapsed().as_millis() as u64)
                        * u64::from(TARGET_SAMPLE_RATE)
                        / 1_000;
                    let emitted = emitter.emitted_samples();
                    if expected > emitted + CHUNK_SAMPLES as u64 {
                        let fill = (expected - emitted) as usize;
                        emitter.push_silence(fill, sink);
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
            let mut data: *mut u8 = null_mut();
            let mut frames: u32 = 0;
            let mut flags: u32 = 0;
            let hr = get_buffer(
                capture,
                &mut data,
                &mut frames,
                &mut flags,
                null_mut(),
                null_mut(),
            );
            if hr != S_OK {
                return Err(hr_err("Không đọc được gói tiếng từ thiết bị", hr));
            }
            last_packet_at = Instant::now();
            if frames > 0 && !data.is_null() {
                let bytes = std::slice::from_raw_parts(data, frames as usize * frame_bytes);
                let mono = decode_interleaved_to_mono(
                    bytes,
                    format,
                    channels,
                    flags & AUDCLNT_BUFFERFLAGS_SILENT != 0,
                );
                let pcm = resampler.push(&mono);
                emitter.push(&pcm, sink);
            }
            let hr = release_buffer(capture, frames);
            if hr != S_OK {
                return Err(hr_err("Không giải phóng được gói tiếng WASAPI", hr));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f32_stereo_bytes(frames: &[(f32, f32)]) -> Vec<u8> {
        let mut out = Vec::new();
        for (l, r) in frames {
            out.extend_from_slice(&l.to_le_bytes());
            out.extend_from_slice(&r.to_le_bytes());
        }
        out
    }

    #[test]
    fn decode_float32_stereo_mixes_to_mono_and_clamps() {
        let bytes = f32_stereo_bytes(&[(1.0, 0.0), (-1.0, -1.0), (2.0, 2.0), (f32::NAN, 0.5)]);
        let mono = decode_interleaved_to_mono(&bytes, SampleFormat::Float32, 2, false);
        assert_eq!(mono, vec![0.5, -1.0, 1.0, 0.25]);
        let silent = decode_interleaved_to_mono(&bytes, SampleFormat::Float32, 2, true);
        assert_eq!(silent, vec![0.0; 4]);
    }

    #[test]
    fn decode_int16_and_int32_scale_to_unit_range() {
        let mut b16 = Vec::new();
        for v in [i16::MAX, i16::MIN, 0] {
            b16.extend_from_slice(&v.to_le_bytes());
        }
        let mono16 = decode_interleaved_to_mono(&b16, SampleFormat::Int16, 1, false);
        assert!((mono16[0] - 0.99997).abs() < 0.001);
        assert_eq!(mono16[1], -1.0);
        assert_eq!(mono16[2], 0.0);

        let mut b32 = Vec::new();
        for v in [i32::MAX, i32::MIN] {
            b32.extend_from_slice(&v.to_le_bytes());
        }
        let mono32 = decode_interleaved_to_mono(&b32, SampleFormat::Int32, 1, false);
        assert!((mono32[0] - 1.0).abs() < 0.001);
        assert_eq!(mono32[1], -1.0);
    }

    #[test]
    fn resample_48000_to_22050_halves_sample_count_approx() {
        // 4800 mẫu ở 48 kHz = 100 ms -> ~2205 mẫu ở 22050 Hz.
        let mono = vec![0.5f32; 4800];
        let mut r = MonoResampler::new(48_000);
        let out = r.push(&mono);
        assert!(
            (2190..=2210).contains(&out.len()),
            "expected ~2205 samples, got {}",
            out.len()
        );
        assert!(out.iter().all(|&s| (16_000..=16_767).contains(&s)));
    }

    #[test]
    fn resample_same_rate_is_near_identity_and_streaming_keeps_phase() {
        let mut r = MonoResampler::new(TARGET_SAMPLE_RATE);
        let mut total = 0usize;
        for _ in 0..10 {
            total += r.push(&vec![0.25f32; 220]).len();
        }
        // 2200 mẫu vào, giữ lại tối đa 1 mẫu chờ nội suy.
        assert!((2198..=2200).contains(&total), "got {total}");
    }

    #[test]
    fn resample_upsamples_8000_to_22050() {
        let mut r = MonoResampler::new(8_000);
        let out = r.push(&vec![0.0f32; 800]);
        assert!((2190..=2210).contains(&out.len()), "got {}", out.len());
    }

    #[test]
    fn convert_pipeline_produces_pcm16_le_mono() {
        // 44100 Hz stereo float32, 4410 frame = 100 ms -> ~2205 mẫu mono.
        let bytes = f32_stereo_bytes(&vec![(1.0, 1.0); 4410]);
        let pcm = convert_to_pcm16_mono_22050(&bytes, SampleFormat::Float32, 2, 44_100);
        assert_eq!(pcm.len() % 2, 0);
        let samples = pcm.len() / 2;
        assert!((2190..=2210).contains(&samples), "got {samples}");
        assert_eq!(&pcm[0..2], &32_767i16.to_le_bytes());
    }

    #[test]
    fn chunk_emitter_emits_100ms_chunks_with_timestamps() {
        let mut emitter = ChunkEmitter::new();
        let chunks = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink_chunks = std::rc::Rc::clone(&chunks);
        let mut sink = move |ts: u64, bytes: Vec<u8>| {
            sink_chunks.borrow_mut().push((ts, bytes.len()))
        };
        emitter.push(&vec![100i16; CHUNK_SAMPLES - 1], &mut sink);
        assert!(chunks.borrow().is_empty());
        emitter.push(&vec![100i16; CHUNK_SAMPLES + 1], &mut sink);
        assert_eq!(
            *chunks.borrow(),
            vec![(0, CHUNK_SAMPLES * 2), (100, CHUNK_SAMPLES * 2)]
        );
        emitter.push_silence(CHUNK_SAMPLES, &mut sink);
        assert_eq!(chunks.borrow().len(), 3);
        assert_eq!(chunks.borrow()[2].0, 200);
    }

    #[test]
    fn non_windows_capture_reports_clear_error() {
        #[cfg(not(windows))]
        {
            let stop = AtomicBool::new(true);
            let mut ready = || panic!("must not become ready");
            let mut sink = |_: u64, _: Vec<u8>| panic!("must not emit");
            let err = capture_loopback(&stop, &mut ready, &mut sink).unwrap_err();
            assert!(err.contains("Windows"), "{err}");
        }
    }
}
