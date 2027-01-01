//! H.264 thật cho chiếu màn hình giáo viên (QLPM-AI v1.2, hồ sơ H.264
//! 24–30 fps), dùng bộ mã hóa/giải mã **Media Foundation có sẵn trong
//! Windows** (`CLSID_CMSH264EncoderMFT` / `CLSID_CMSH264DecoderMFT`,
//! FFI COM thuần qua `ole32`/`mfplat`, không thêm dependency, không
//! đóng gói codec của bên thứ ba).
//!
//! - Máy giáo viên: BGRA (GDI StretchBlt) -> NV12 (BT.601 limited,
//!   chuyển đổi thuần Rust ở đây) -> H.264 Baseline Annex-B, độ trễ
//!   thấp (một khung vào cho một khung ra, không B-frame sắp xếp lại),
//!   GOP khoảng 2 giây và ép khung khóa (IDR) khi máy mới vào hoặc
//!   máy nào đó lỡ khung.
//! - Máy học sinh: Annex-B -> NV12 (Media Foundation) -> BGRA để vẽ
//!   bằng đúng đường vẽ hiện tại của viewer.
//! - Ngoài Windows hoặc Windows thiếu Media Foundation (bản N chưa cài
//!   Media Feature Pack, MFT bị gỡ...): tạo bộ mã hóa/giải mã trả lỗi
//!   rõ ràng, phía gọi rơi về JPEG Slide/Video như cũ. Agent chỉ quảng
//!   bá `AGENT_CAP_BROADCAST_H264` khi dò thấy bộ giải mã thật.
//! - Giấy phép: QLPM-AI không kèm binary codec H.264 nào; việc mã
//!   hóa/giải mã do thành phần của chính Windows (đã có bản quyền hệ
//!   điều hành) thực hiện. Tài liệu không tuyên bố miễn trừ mọi nghĩa
//!   vụ cấp phép H.264 ngoài phạm vi đó.
//!
//! Phần logic thuần (NV12, Annex-B, cổng khung khóa theo `seq`) chạy
//! và kiểm thử được trên mọi hệ điều hành; phần Media Foundation chỉ
//! biên dịch trên Windows và **chưa được kiểm chứng trên máy Windows
//! thật** cho tới vòng thử một máy cô lập.

/// Trần một khung H.264 trên dây (khung khóa 720p thường 40–200 KB;
/// 2 MiB là trần chống gói rác, khớp trần JPEG hiện tại).
pub const MAX_BROADCAST_H264_BYTES: usize = 2 * 1024 * 1024;
/// Trần blob SPS/PPS (`MF_MT_MPEG_SEQUENCE_HEADER`, Annex-B) trên dây.
pub const MAX_BROADCAST_H264_SEQUENCE_HEADER_BYTES: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct H264Config {
    pub width: u16,
    pub height: u16,
    pub fps: u8,
    pub bitrate_kbps: u32,
}

impl H264Config {
    pub fn validate(&self) -> Result<(), String> {
        if self.width < 64 || self.height < 64 || self.width % 2 != 0 || self.height % 2 != 0 {
            return Err(format!(
                "Kích thước H.264 phải chẵn và >= 64, nhận {}x{}",
                self.width, self.height
            ));
        }
        if !(1..=30).contains(&self.fps) {
            return Err(format!("fps H.264 phải trong 1..=30, nhận {}", self.fps));
        }
        if !(100..=20_000).contains(&self.bitrate_kbps) {
            return Err(format!(
                "Bitrate H.264 phải trong 100..=20000 kbps, nhận {}",
                self.bitrate_kbps
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedH264Frame {
    /// Annex-B (start code 00 00 00 01), khung khóa đã kèm SPS/PPS.
    pub data: Vec<u8>,
    pub keyframe: bool,
    pub timestamp_ms: u64,
}

// ---------------------------------------------------------------------------
// Logic thuần: chuyển đổi màu NV12 <-> BGRA (BT.601, dải limited)
// ---------------------------------------------------------------------------

/// BGRA top-down (stride = width*4) -> NV12 (mặt Y rồi mặt UV xen kẽ,
/// stride = width). Kích thước phải chẵn. Hệ số BT.601 limited khớp
/// mặc định của bộ mã hóa Media Foundation khi không khai báo ma trận
/// màu khác, để màu phía học sinh không lệch tông.
pub fn bgra_to_nv12_into(width: u16, height: u16, bgra: &[u8], out: &mut Vec<u8>) {
    let w = usize::from(width);
    let h = usize::from(height);
    out.clear();
    if w == 0 || h == 0 || w % 2 != 0 || h % 2 != 0 || bgra.len() < w * h * 4 {
        return;
    }
    out.resize(w * h * 3 / 2, 0);
    let (y_plane, uv_plane) = out.split_at_mut(w * h);
    for row in 0..h {
        for col in 0..w {
            let off = (row * w + col) * 4;
            let b = i32::from(bgra[off]);
            let g = i32::from(bgra[off + 1]);
            let r = i32::from(bgra[off + 2]);
            // Y = 16 + (65.481R + 128.553G + 24.966B)/255 (x1000, làm tròn)
            let y = 16 + (66 * r + 129 * g + 25 * b + 128) / 256;
            y_plane[row * w + col] = y.clamp(16, 235) as u8;
        }
    }
    for row in (0..h).step_by(2) {
        for col in (0..w).step_by(2) {
            // Trung bình 2x2 rồi mới tính U/V: giảm nhiễu màu chữ nhỏ.
            let (mut r_sum, mut g_sum, mut b_sum) = (0i32, 0i32, 0i32);
            for dy in 0..2 {
                for dx in 0..2 {
                    let off = ((row + dy) * w + col + dx) * 4;
                    b_sum += i32::from(bgra[off]);
                    g_sum += i32::from(bgra[off + 1]);
                    r_sum += i32::from(bgra[off + 2]);
                }
            }
            let (r, g, b) = (r_sum / 4, g_sum / 4, b_sum / 4);
            let u = 128 + (-38 * r - 74 * g + 112 * b + 128) / 256;
            let v = 128 + (112 * r - 94 * g - 18 * b + 128) / 256;
            let uv_off = (row / 2) * w + col;
            uv_plane[uv_off] = u.clamp(16, 240) as u8;
            uv_plane[uv_off + 1] = v.clamp(16, 240) as u8;
        }
    }
}

/// NV12 -> BGRA top-down. `stride` là bước dòng của cả mặt Y và mặt UV
/// trong buffer Media Foundation (có thể lớn hơn `width` do đệm căn
/// chỉnh); stride nhỏ hơn width hoặc buffer quá ngắn thì trả `false`
/// và không ghi dở dang vào `out` (giữ khung cũ đang hiện).
pub fn nv12_to_bgra_into(
    width: u16,
    height: u16,
    stride: usize,
    nv12: &[u8],
    out: &mut Vec<u8>,
) -> bool {
    let w = usize::from(width);
    let h = usize::from(height);
    if w == 0 || h == 0 || w % 2 != 0 || h % 2 != 0 || stride < w {
        return false;
    }
    let need = stride * h + stride * (h / 2);
    if nv12.len() < need {
        // Một số MFT trả buffer đóng gói chặt (stride = width) dù media
        // type khai stride đệm; chỉ chấp nhận khi đủ đúng kích thước chặt.
        if stride != w && nv12.len() >= w * h * 3 / 2 {
            return nv12_to_bgra_into(width, height, w, nv12, out);
        }
        return false;
    }
    out.resize(w * h * 4, 0);
    let uv_base = stride * h;
    for row in 0..h {
        for col in 0..w {
            let y = i32::from(nv12[row * stride + col]) - 16;
            let uv_off = uv_base + (row / 2) * stride + (col & !1);
            let u = i32::from(nv12[uv_off]) - 128;
            let v = i32::from(nv12[uv_off + 1]) - 128;
            // BT.601 limited -> RGB (x256): R=1.164Y+1.596V,
            // G=1.164Y-0.813V-0.391U, B=1.164Y+2.018U.
            let r = (298 * y + 409 * v + 128) / 256;
            let g = (298 * y - 208 * v - 100 * u + 128) / 256;
            let b = (298 * y + 516 * u + 128) / 256;
            let off = (row * w + col) * 4;
            out[off] = b.clamp(0, 255) as u8;
            out[off + 1] = g.clamp(0, 255) as u8;
            out[off + 2] = r.clamp(0, 255) as u8;
            out[off + 3] = 255;
        }
    }
    true
}

// ---------------------------------------------------------------------------
// Logic thuần: Annex-B / AVCC
// ---------------------------------------------------------------------------

/// Liệt kê (loại NAL, vị trí bắt đầu start code, vị trí byte đầu NAL)
/// của một luồng Annex-B. Trả rỗng nếu không có start code hợp lệ.
fn annexb_nals(data: &[u8]) -> Vec<(u8, usize, usize)> {
    let mut starts: Vec<(usize, usize)> = Vec::new(); // (start_code_pos, nal_pos)
    let mut i = 0usize;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push((i, i + 3));
            i += 3;
        } else if i + 4 <= data.len()
            && data[i] == 0
            && data[i + 1] == 0
            && data[i + 2] == 0
            && data[i + 3] == 1
        {
            starts.push((i, i + 4));
            i += 4;
        } else {
            i += 1;
        }
    }
    starts
        .into_iter()
        .filter(|&(_, nal_pos)| nal_pos < data.len())
        .map(|(sc_pos, nal_pos)| (data[nal_pos] & 0x1F, sc_pos, nal_pos))
        .collect()
}

/// Khung có chứa slice IDR (NAL loại 5) hay không.
pub fn annexb_is_keyframe(data: &[u8]) -> bool {
    annexb_nals(data).iter().any(|&(kind, _, _)| kind == 5)
}

/// Trích SPS (7) + PPS (8) dạng Annex-B từ một khung/blob, theo đúng
/// thứ tự xuất hiện, mỗi loại lấy bản đầu tiên. Rỗng nếu thiếu một
/// trong hai (không gửi sequence header dở dang cho máy học sinh).
pub fn annexb_extract_sps_pps(data: &[u8]) -> Vec<u8> {
    let nals = annexb_nals(data);
    let mut out = Vec::new();
    let (mut have_sps, mut have_pps) = (false, false);
    for (idx, &(kind, sc_pos, _)) in nals.iter().enumerate() {
        if (kind == 7 && !have_sps) || (kind == 8 && !have_pps) {
            let end = nals
                .get(idx + 1)
                .map(|&(_, next_sc, _)| next_sc)
                .unwrap_or(data.len());
            out.extend_from_slice(&data[sc_pos..end]);
            if kind == 7 {
                have_sps = true;
            } else {
                have_pps = true;
            }
        }
    }
    if have_sps && have_pps {
        out
    } else {
        Vec::new()
    }
}

/// Chuẩn hóa đầu ra bộ mã hóa về Annex-B: đã là Annex-B thì giữ
/// nguyên; dạng AVCC (mỗi NAL tiền tố độ dài 4 byte big-endian) thì
/// đổi tiền tố thành start code. Dữ liệu không nhận diện được trả
/// `None` để phía gọi bỏ khung thay vì gửi rác cho 40 máy.
pub fn normalize_to_annexb(data: &[u8]) -> Option<Vec<u8>> {
    if data.is_empty() {
        return None;
    }
    if !annexb_nals(data).is_empty() {
        // Start code phải nằm ở đầu (cho phép byte 0 đệm dẫn trước).
        let first_sc = annexb_nals(data)[0].1;
        if data[..first_sc].iter().all(|&b| b == 0) {
            return Some(data.to_vec());
        }
        return None;
    }
    // Thử AVCC: đọc tuần tự [len u32 BE][NAL] cho tới hết buffer.
    let mut out = Vec::with_capacity(data.len() + 16);
    let mut pos = 0usize;
    while pos + 4 <= data.len() {
        let len =
            u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        if len == 0 || pos + 4 + len > data.len() {
            return None;
        }
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(&data[pos + 4..pos + 4 + len]);
        pos += 4 + len;
    }
    if pos == data.len() && !out.is_empty() {
        Some(out)
    } else {
        None
    }
}

/// Đảm bảo khung khóa mang SPS/PPS ở đầu (máy mới vào / máy vừa lỡ
/// khung giải mã được ngay từ khung khóa này mà không cần chờ gói
/// cấu hình riêng). Khung thường hoặc đã có SPS/PPS thì giữ nguyên.
pub fn ensure_keyframe_has_sps_pps(frame: &[u8], sequence_header: &[u8]) -> Vec<u8> {
    if sequence_header.is_empty()
        || !annexb_is_keyframe(frame)
        || !annexb_extract_sps_pps(frame).is_empty()
    {
        return frame.to_vec();
    }
    let mut out = Vec::with_capacity(sequence_header.len() + frame.len());
    out.extend_from_slice(sequence_header);
    out.extend_from_slice(frame);
    out
}

// ---------------------------------------------------------------------------
// Logic thuần: cổng khung khóa phía nhận
// ---------------------------------------------------------------------------

/// Máy trạng thái chống vỡ hình khi lỡ khung P: H.264 khung thường
/// phụ thuộc khung trước, nên một `seq` bị mất (mạng chậm, mailbox bị
/// thay, máy bị bỏ qua tạm thời) làm mọi khung thường tiếp theo không
/// giải mã đúng được cho tới khung khóa kế tiếp. Cổng này bỏ các
/// khung thường đó (giữ nguyên khung tốt cuối cùng trên màn hình) và
/// chỉ mở lại ở khung khóa.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct H264Gate {
    last_seq: Option<u64>,
    waiting_keyframe: bool,
    pub dropped_waiting_keyframe: u64,
}

impl H264Gate {
    pub fn new() -> Self {
        Self {
            last_seq: None,
            waiting_keyframe: true,
            dropped_waiting_keyframe: 0,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    pub fn waiting_keyframe(&self) -> bool {
        self.waiting_keyframe
    }

    /// Đánh dấu chuỗi đã đứt (mailbox bị thay khung, giải mã lỗi...):
    /// khung thường tiếp theo sẽ bị bỏ cho tới khung khóa.
    pub fn break_chain(&mut self) {
        self.waiting_keyframe = true;
    }

    /// `true` nếu khung này được phép đưa vào bộ giải mã.
    pub fn accept(&mut self, seq: u64, keyframe: bool) -> bool {
        if let Some(last) = self.last_seq {
            if seq <= last {
                self.dropped_waiting_keyframe = self.dropped_waiting_keyframe.saturating_add(1);
                return false;
            }
            if seq > last + 1 {
                // Lỡ ít nhất một khung: chuỗi tham chiếu đã đứt.
                self.waiting_keyframe = true;
            }
        }
        self.last_seq = Some(seq);
        if keyframe {
            self.waiting_keyframe = false;
            return true;
        }
        if self.waiting_keyframe {
            self.dropped_waiting_keyframe = self.dropped_waiting_keyframe.saturating_add(1);
            return false;
        }
        true
    }
}

// ---------------------------------------------------------------------------
// Media Foundation (chỉ Windows)
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod win_mf {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    type HResult = i32;
    const S_OK: HResult = 0;
    const COINIT_MULTITHREADED: u32 = 0x0;
    const CLSCTX_INPROC_SERVER: u32 = 0x1;
    const RPC_E_CHANGED_MODE: HResult = 0x8001_0106u32 as HResult;
    const MF_VERSION: u32 = 131_184;
    const MF_E_TRANSFORM_NEED_MORE_INPUT: HResult = 0xC00D_6D72u32 as HResult;
    const MF_E_TRANSFORM_STREAM_CHANGE: HResult = 0xC00D_6D61u32 as HResult;
    const MF_E_NOTACCEPTING: HResult = 0xC00D_36B5u32 as HResult;
    const MFT_MESSAGE_COMMAND_FLUSH: u32 = 0;
    const MFT_MESSAGE_NOTIFY_BEGIN_STREAMING: u32 = 0x1000_0000;
    const MFT_MESSAGE_NOTIFY_START_OF_STREAM: u32 = 0x1000_0003;
    const MFT_OUTPUT_STREAM_PROVIDES_SAMPLES: u32 = 0x100;
    const MFT_OUTPUT_DATA_BUFFER_INCOMPLETE: u32 = 0x0100_0000;
    const MF_VIDEO_INTERLACE_PROGRESSIVE: u32 = 2;
    const VT_BOOL: u16 = 11;
    const VT_UI4: u16 = 19;

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Eq)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    const fn guid(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> Guid {
        Guid {
            data1,
            data2,
            data3,
            data4,
        }
    }

    // CLSID/IID và GUID thuộc tính Media Foundation (đối chiếu với
    // mfapi.h/mftransform.h/codecapi.h qua bộ binding `windows`).
    const CLSID_CMS_H264_ENCODER_MFT: Guid = guid(
        0x6CA5_0344,
        0x051A,
        0x4DED,
        [0x97, 0x79, 0xA4, 0x33, 0x05, 0x16, 0x5E, 0x35],
    );
    const CLSID_CMS_H264_DECODER_MFT: Guid = guid(
        0x62CE_7E72,
        0x4C71,
        0x4D20,
        [0xB1, 0x5D, 0x45, 0x28, 0x31, 0xA8, 0x7D, 0x9D],
    );
    const IID_IMF_TRANSFORM: Guid = guid(
        0xBF94_C121,
        0x5B05,
        0x4E6F,
        [0x80, 0x00, 0xBA, 0x59, 0x89, 0x61, 0x41, 0x4D],
    );
    const IID_ICODEC_API: Guid = guid(
        0x901D_B4C7,
        0x31CE,
        0x41A2,
        [0x85, 0xDC, 0x8F, 0xA0, 0xBF, 0x41, 0xB8, 0xDA],
    );
    const MF_MT_MAJOR_TYPE: Guid = guid(
        0x48EB_A18E,
        0xF8C9,
        0x4687,
        [0xBF, 0x11, 0x0A, 0x74, 0xC9, 0xF9, 0x6A, 0x8F],
    );
    const MF_MT_SUBTYPE: Guid = guid(
        0xF7E3_4C9A,
        0x42E8,
        0x4714,
        [0xB7, 0x4B, 0xCB, 0x29, 0xD7, 0x2C, 0x35, 0xE5],
    );
    const MF_MEDIA_TYPE_VIDEO: Guid = guid(
        0x7364_6976,
        0x0000,
        0x0010,
        [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
    );
    const MF_VIDEO_FORMAT_H264: Guid = guid(
        0x3436_3248,
        0x0000,
        0x0010,
        [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
    );
    const MF_VIDEO_FORMAT_NV12: Guid = guid(
        0x3231_564E,
        0x0000,
        0x0010,
        [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
    );
    const MF_MT_AVG_BITRATE: Guid = guid(
        0x2033_2624,
        0xFB0D,
        0x4D9E,
        [0xBD, 0x0D, 0xCB, 0xF6, 0x78, 0x6C, 0x10, 0x2E],
    );
    const MF_MT_FRAME_SIZE: Guid = guid(
        0x1652_C33D,
        0xD6B2,
        0x4012,
        [0xB8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xA3, 0x7D],
    );
    const MF_MT_FRAME_RATE: Guid = guid(
        0xC459_A2E8,
        0x3D2C,
        0x4E44,
        [0xB1, 0x32, 0xFE, 0xE5, 0x15, 0x6C, 0x7B, 0xB0],
    );
    const MF_MT_INTERLACE_MODE: Guid = guid(
        0xE272_4BB8,
        0xE676,
        0x4806,
        [0xB4, 0xB2, 0xA8, 0xD6, 0xEF, 0xB4, 0x4C, 0xCD],
    );
    const MF_MT_PIXEL_ASPECT_RATIO: Guid = guid(
        0xC637_6A1E,
        0x8D0A,
        0x4027,
        [0xBE, 0x45, 0x6D, 0x9A, 0x0A, 0xD3, 0x9B, 0xB6],
    );
    const MF_MT_MPEG2_PROFILE: Guid = guid(
        0xAD76_A80B,
        0x2D5C,
        0x4E0B,
        [0xB3, 0x75, 0x64, 0xE5, 0x20, 0x13, 0x70, 0x36],
    );
    const MF_MT_MPEG_SEQUENCE_HEADER: Guid = guid(
        0x3C03_6DE7,
        0x3AD0,
        0x4C9E,
        [0x92, 0x16, 0xEE, 0x6D, 0x6A, 0xC2, 0x1C, 0xB3],
    );
    const MF_MT_DEFAULT_STRIDE: Guid = guid(
        0x644B_4E48,
        0x1E02,
        0x4516,
        [0xB0, 0xEB, 0xC0, 0x1C, 0xA9, 0xD4, 0x9A, 0xC6],
    );
    const MF_MT_FIXED_SIZE_SAMPLES: Guid = guid(
        0xB8EB_EFAF,
        0xB718,
        0x4E04,
        [0xB0, 0xA9, 0x11, 0x67, 0x75, 0xE3, 0x32, 0x1B],
    );
    const MF_MT_SAMPLE_SIZE: Guid = guid(
        0xDAD3_AB78,
        0x1990,
        0x408B,
        [0xBC, 0xE2, 0xEB, 0xA6, 0x73, 0xDA, 0xCC, 0x10],
    );
    /// `MF_LOW_LATENCY` và `CODECAPI_AVLowLatencyMode` dùng chung GUID.
    const MF_LOW_LATENCY: Guid = guid(
        0x9C27_891A,
        0xED7A,
        0x40E1,
        [0x88, 0xE8, 0xB2, 0x27, 0x27, 0xA0, 0x24, 0xEE],
    );
    const CODECAPI_RATE_CONTROL_MODE: Guid = guid(
        0x1C06_08E9,
        0x370C,
        0x4710,
        [0x8A, 0x58, 0xCB, 0x61, 0x81, 0xC4, 0x24, 0x23],
    );
    const CODECAPI_MEAN_BITRATE: Guid = guid(
        0xF722_2374,
        0x2144,
        0x4815,
        [0xB5, 0x50, 0xA3, 0x7F, 0x8E, 0x12, 0xEE, 0x52],
    );
    const CODECAPI_MAX_BITRATE: Guid = guid(
        0x9651_EAE4,
        0x39B9,
        0x4EBF,
        [0x85, 0xEF, 0xD7, 0xF4, 0x44, 0xEC, 0x74, 0x65],
    );
    const CODECAPI_GOP_SIZE: Guid = guid(
        0x95F3_1B26,
        0x95A4,
        0x41AA,
        [0x93, 0x03, 0x24, 0x6A, 0x7F, 0xC6, 0xEE, 0xF1],
    );
    const CODECAPI_FORCE_KEY_FRAME: Guid = guid(
        0x398C_1B98,
        0x8353,
        0x475A,
        [0x9E, 0xF2, 0x8F, 0x26, 0x5D, 0x26, 0x03, 0x45],
    );
    const CODECAPI_CABAC_ENABLE: Guid = guid(
        0xEE6C_AD62,
        0xD305,
        0x4248,
        [0xA5, 0x0E, 0xE1, 0xB2, 0x55, 0xF7, 0xCA, 0xF8],
    );
    const CODECAPI_B_PICTURE_COUNT: Guid = guid(
        0x8D39_0AAC,
        0xDC5C,
        0x4200,
        [0xB5, 0x7F, 0x81, 0x4D, 0x04, 0xBA, 0xBA, 0xB2],
    );
    const CODECAPI_REAL_TIME: Guid = guid(
        0x143A_0FF6,
        0xA131,
        0x43DA,
        [0xB8, 0x1E, 0x98, 0xFB, 0xB8, 0xEC, 0x37, 0x8E],
    );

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

    #[link(name = "mfplat")]
    extern "system" {
        fn MFStartup(version: u32, flags: u32) -> HResult;
        fn MFCreateMediaType(media_type: *mut *mut c_void) -> HResult;
        fn MFCreateSample(sample: *mut *mut c_void) -> HResult;
        fn MFCreateMemoryBuffer(max_length: u32, buffer: *mut *mut c_void) -> HResult;
    }

    /// Chỉ số vtable (IUnknown 0/1/2 đứng đầu mọi interface):
    /// IMFAttributes: GetUINT32=7 GetGUID=10 GetAllocatedBlob=16
    /// SetUINT32=21 SetUINT64=22 SetGUID=24 SetBlob=26.
    /// IMFTransform: GetOutputStreamInfo=7 GetAttributes=8
    /// GetOutputAvailableType=14 SetInputType=15 SetOutputType=16
    /// GetOutputCurrentType=18 ProcessMessage=23 ProcessInput=24
    /// ProcessOutput=25.
    /// IMFSample (kế thừa IMFAttributes): SetSampleTime=36
    /// SetSampleDuration=38 ConvertToContiguousBuffer=41 AddBuffer=42.
    /// IMFMediaBuffer: Lock=3 Unlock=4 SetCurrentLength=6.
    /// ICodecAPI: SetValue=9.
    unsafe fn vtbl_fn<F: Copy>(interface: *mut c_void, index: usize) -> F {
        let vtbl = *(interface as *const *const usize);
        std::mem::transmute_copy(&*vtbl.add(index))
    }

    struct ComPtr(*mut c_void);
    impl ComPtr {
        fn null() -> Self {
            Self(null_mut())
        }
        #[allow(dead_code)]
        fn is_null(&self) -> bool {
            self.0.is_null()
        }
        fn as_ptr(&self) -> *mut c_void {
            self.0
        }
        unsafe fn query_interface(&self, iid: &Guid) -> Option<ComPtr> {
            let mut out: *mut c_void = null_mut();
            let f: unsafe extern "system" fn(
                *mut c_void,
                *const Guid,
                *mut *mut c_void,
            ) -> HResult = vtbl_fn(self.0, 0);
            if f(self.0, iid, &mut out) == S_OK && !out.is_null() {
                Some(ComPtr(out))
            } else {
                None
            }
        }
    }
    impl Drop for ComPtr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let f: unsafe extern "system" fn(*mut c_void) -> u32 = vtbl_fn(self.0, 2);
                    f(self.0);
                }
                self.0 = null_mut();
            }
        }
    }

    fn hr_err(context: &str, hr: HResult) -> String {
        format!("{context} (mã lỗi Windows 0x{:08X}).", hr as u32)
    }

    /// COM cho đúng luồng đang dùng bộ mã hóa/giải mã. Media
    /// Foundation khởi động một lần cho cả tiến trình và không
    /// MFShutdown theo từng bộ mã hóa/giải mã: MFShutdown trong lúc
    /// transform khác còn sống (dò khả năng, đổi cấu hình, nhiều
    /// luồng) có thể làm hỏng các transform đó; hệ điều hành thu hồi
    /// khi tiến trình kết thúc.
    struct MfSession {
        com_initialized: bool,
    }
    impl MfSession {
        fn new() -> Result<Self, String> {
            unsafe {
                let hr = CoInitializeEx(null(), COINIT_MULTITHREADED);
                // RPC_E_CHANGED_MODE: luồng đã ở STA (vd luồng giao
                // diện) — COM vẫn dùng được, chỉ không tự CoUninitialize.
                if hr < 0 && hr != RPC_E_CHANGED_MODE {
                    return Err(hr_err("Không khởi tạo được COM cho Media Foundation", hr));
                }
                let com_initialized = hr >= 0;
                static MF_STARTED: std::sync::OnceLock<Result<(), String>> =
                    std::sync::OnceLock::new();
                let started = MF_STARTED.get_or_init(|| {
                    let hr = MFStartup(MF_VERSION, 0);
                    if hr == S_OK {
                        Ok(())
                    } else {
                        Err(hr_err(
                            "Không khởi động được Media Foundation (Windows bản N cần cài Media Feature Pack)",
                            hr,
                        ))
                    }
                });
                if let Err(err) = started {
                    if com_initialized {
                        CoUninitialize();
                    }
                    return Err(err.clone());
                }
                Ok(Self { com_initialized })
            }
        }
    }
    impl Drop for MfSession {
        fn drop(&mut self) {
            if self.com_initialized {
                unsafe { CoUninitialize() };
            }
        }
    }

    unsafe fn create_transform(clsid: &Guid, what: &str) -> Result<ComPtr, String> {
        let mut out: *mut c_void = null_mut();
        let hr = CoCreateInstance(
            clsid,
            null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_IMF_TRANSFORM,
            &mut out,
        );
        if hr != S_OK || out.is_null() {
            return Err(hr_err(
                &format!("Windows không có bộ {what} H.264 Media Foundation"),
                hr,
            ));
        }
        Ok(ComPtr(out))
    }

    pub fn probe_encoder() -> bool {
        let Ok(_session) = MfSession::new() else {
            return false;
        };
        unsafe { create_transform(&CLSID_CMS_H264_ENCODER_MFT, "mã hóa").is_ok() }
    }

    pub fn probe_decoder() -> bool {
        let Ok(_session) = MfSession::new() else {
            return false;
        };
        unsafe { create_transform(&CLSID_CMS_H264_DECODER_MFT, "giải mã").is_ok() }
    }

    unsafe fn attr_set_guid(obj: &ComPtr, key: &Guid, value: &Guid) -> HResult {
        let f: unsafe extern "system" fn(*mut c_void, *const Guid, *const Guid) -> HResult =
            vtbl_fn(obj.as_ptr(), 24);
        f(obj.as_ptr(), key, value)
    }
    unsafe fn attr_set_u32(obj: &ComPtr, key: &Guid, value: u32) -> HResult {
        let f: unsafe extern "system" fn(*mut c_void, *const Guid, u32) -> HResult =
            vtbl_fn(obj.as_ptr(), 21);
        f(obj.as_ptr(), key, value)
    }
    unsafe fn attr_set_u64(obj: &ComPtr, key: &Guid, value: u64) -> HResult {
        let f: unsafe extern "system" fn(*mut c_void, *const Guid, u64) -> HResult =
            vtbl_fn(obj.as_ptr(), 22);
        f(obj.as_ptr(), key, value)
    }
    unsafe fn attr_get_u32(obj: &ComPtr, key: &Guid) -> Option<u32> {
        let mut value = 0u32;
        let f: unsafe extern "system" fn(*mut c_void, *const Guid, *mut u32) -> HResult =
            vtbl_fn(obj.as_ptr(), 7);
        if f(obj.as_ptr(), key, &mut value) == S_OK {
            Some(value)
        } else {
            None
        }
    }
    unsafe fn attr_set_blob(obj: &ComPtr, key: &Guid, blob: &[u8]) -> HResult {
        let f: unsafe extern "system" fn(*mut c_void, *const Guid, *const u8, u32) -> HResult =
            vtbl_fn(obj.as_ptr(), 26);
        f(obj.as_ptr(), key, blob.as_ptr(), blob.len() as u32)
    }
    unsafe fn attr_get_allocated_blob(obj: &ComPtr, key: &Guid) -> Option<Vec<u8>> {
        let mut ptr: *mut u8 = null_mut();
        let mut len = 0u32;
        let f: unsafe extern "system" fn(
            *mut c_void,
            *const Guid,
            *mut *mut u8,
            *mut u32,
        ) -> HResult = vtbl_fn(obj.as_ptr(), 16);
        if f(obj.as_ptr(), key, &mut ptr, &mut len) != S_OK || ptr.is_null() {
            return None;
        }
        let out = std::slice::from_raw_parts(ptr, len as usize).to_vec();
        CoTaskMemFree(ptr as *mut c_void);
        Some(out)
    }

    #[repr(C)]
    struct Variant {
        vt: u16,
        reserved: [u16; 3],
        value: u64,
        pad: u64,
    }
    impl Variant {
        fn bool(v: bool) -> Self {
            Self {
                vt: VT_BOOL,
                reserved: [0; 3],
                // VARIANT_BOOL: -1 = true.
                value: if v { 0xFFFF } else { 0 },
                pad: 0,
            }
        }
        fn ui4(v: u32) -> Self {
            Self {
                vt: VT_UI4,
                reserved: [0; 3],
                value: u64::from(v),
                pad: 0,
            }
        }
    }

    unsafe fn codec_api_set(api: &ComPtr, key: &Guid, value: &Variant) -> HResult {
        let f: unsafe extern "system" fn(*mut c_void, *const Guid, *const Variant) -> HResult =
            vtbl_fn(api.as_ptr(), 9);
        f(api.as_ptr(), key, value)
    }

    unsafe fn make_media_type(subtype: &Guid, config: &H264Config) -> Result<ComPtr, String> {
        let mut out: *mut c_void = null_mut();
        let hr = MFCreateMediaType(&mut out);
        if hr != S_OK || out.is_null() {
            return Err(hr_err("Không tạo được media type Media Foundation", hr));
        }
        let media_type = ComPtr(out);
        let frame_size = (u64::from(config.width) << 32) | u64::from(config.height);
        let frame_rate = (u64::from(config.fps) << 32) | 1;
        let par = (1u64 << 32) | 1;
        for (key, hr) in [
            (
                &MF_MT_MAJOR_TYPE,
                attr_set_guid(&media_type, &MF_MT_MAJOR_TYPE, &MF_MEDIA_TYPE_VIDEO),
            ),
            (
                &MF_MT_SUBTYPE,
                attr_set_guid(&media_type, &MF_MT_SUBTYPE, subtype),
            ),
        ] {
            let _ = key;
            if hr != S_OK {
                return Err(hr_err("Không đặt được loại media H.264/NV12", hr));
            }
        }
        attr_set_u64(&media_type, &MF_MT_FRAME_SIZE, frame_size);
        attr_set_u64(&media_type, &MF_MT_FRAME_RATE, frame_rate);
        attr_set_u64(&media_type, &MF_MT_PIXEL_ASPECT_RATIO, par);
        attr_set_u32(
            &media_type,
            &MF_MT_INTERLACE_MODE,
            MF_VIDEO_INTERLACE_PROGRESSIVE,
        );
        Ok(media_type)
    }

    unsafe fn set_transform_type(transform: &ComPtr, output: bool, media_type: &ComPtr) -> HResult {
        let index = if output { 16 } else { 15 };
        let f: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, u32) -> HResult =
            vtbl_fn(transform.as_ptr(), index);
        f(transform.as_ptr(), 0, media_type.as_ptr(), 0)
    }

    unsafe fn process_message(transform: &ComPtr, message: u32) {
        let f: unsafe extern "system" fn(*mut c_void, u32, usize) -> HResult =
            vtbl_fn(transform.as_ptr(), 23);
        let _ = f(transform.as_ptr(), message, 0);
    }

    unsafe fn make_sample(bytes: &[u8], timestamp_ms: u64, fps: u8) -> Result<ComPtr, String> {
        let mut buffer_ptr: *mut c_void = null_mut();
        let hr = MFCreateMemoryBuffer(bytes.len().max(1) as u32, &mut buffer_ptr);
        if hr != S_OK || buffer_ptr.is_null() {
            return Err(hr_err("Không tạo được bộ đệm Media Foundation", hr));
        }
        let buffer = ComPtr(buffer_ptr);
        let mut data: *mut u8 = null_mut();
        let mut max_len = 0u32;
        let mut cur_len = 0u32;
        let lock: unsafe extern "system" fn(
            *mut c_void,
            *mut *mut u8,
            *mut u32,
            *mut u32,
        ) -> HResult = vtbl_fn(buffer.as_ptr(), 3);
        let hr = lock(buffer.as_ptr(), &mut data, &mut max_len, &mut cur_len);
        if hr != S_OK || data.is_null() || (max_len as usize) < bytes.len() {
            return Err(hr_err("Không khóa được bộ đệm Media Foundation", hr));
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len());
        let unlock: unsafe extern "system" fn(*mut c_void) -> HResult = vtbl_fn(buffer.as_ptr(), 4);
        unlock(buffer.as_ptr());
        let set_len: unsafe extern "system" fn(*mut c_void, u32) -> HResult =
            vtbl_fn(buffer.as_ptr(), 6);
        set_len(buffer.as_ptr(), bytes.len() as u32);

        let mut sample_ptr: *mut c_void = null_mut();
        let hr = MFCreateSample(&mut sample_ptr);
        if hr != S_OK || sample_ptr.is_null() {
            return Err(hr_err("Không tạo được mẫu Media Foundation", hr));
        }
        let sample = ComPtr(sample_ptr);
        let add_buffer: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HResult =
            vtbl_fn(sample.as_ptr(), 42);
        let hr = add_buffer(sample.as_ptr(), buffer.as_ptr());
        if hr != S_OK {
            return Err(hr_err("Không gắn được bộ đệm vào mẫu Media Foundation", hr));
        }
        let set_time: unsafe extern "system" fn(*mut c_void, i64) -> HResult =
            vtbl_fn(sample.as_ptr(), 36);
        set_time(
            sample.as_ptr(),
            (timestamp_ms as i64).saturating_mul(10_000),
        );
        let set_duration: unsafe extern "system" fn(*mut c_void, i64) -> HResult =
            vtbl_fn(sample.as_ptr(), 38);
        set_duration(sample.as_ptr(), 10_000_000 / i64::from(fps.max(1)));
        Ok(sample)
    }

    #[repr(C)]
    struct MftOutputStreamInfo {
        flags: u32,
        size: u32,
        alignment: u32,
    }
    #[repr(C)]
    struct MftOutputDataBuffer {
        stream_id: u32,
        sample: *mut c_void,
        status: u32,
        events: *mut c_void,
    }

    unsafe fn output_stream_info(transform: &ComPtr) -> (bool, u32) {
        let mut info = MftOutputStreamInfo {
            flags: 0,
            size: 0,
            alignment: 0,
        };
        let f: unsafe extern "system" fn(*mut c_void, u32, *mut MftOutputStreamInfo) -> HResult =
            vtbl_fn(transform.as_ptr(), 7);
        if f(transform.as_ptr(), 0, &mut info) == S_OK {
            (
                info.flags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES != 0,
                info.size,
            )
        } else {
            (false, 0)
        }
    }

    enum OutputOutcome {
        Sample { bytes: Vec<u8>, incomplete: bool },
        NeedMoreInput,
        StreamChange,
    }

    unsafe fn process_output(
        transform: &ComPtr,
        provides_samples: bool,
        alloc_size: u32,
    ) -> Result<OutputOutcome, String> {
        let mut owned_sample = ComPtr::null();
        if !provides_samples {
            let empty = vec![0u8; alloc_size.max(64 * 1024) as usize];
            owned_sample = make_sample(&empty, 0, 30)?;
            // Mẫu cấp sẵn phải có độ dài hiện tại 0 để MFT ghi vào.
            let mut buffer_ptr: *mut c_void = null_mut();
            let get_buffer: unsafe extern "system" fn(
                *mut c_void,
                u32,
                *mut *mut c_void,
            ) -> HResult = vtbl_fn(owned_sample.as_ptr(), 40);
            if get_buffer(owned_sample.as_ptr(), 0, &mut buffer_ptr) == S_OK
                && !buffer_ptr.is_null()
            {
                let buffer = ComPtr(buffer_ptr);
                let set_len: unsafe extern "system" fn(*mut c_void, u32) -> HResult =
                    vtbl_fn(buffer.as_ptr(), 6);
                set_len(buffer.as_ptr(), 0);
            }
        }
        let mut out = MftOutputDataBuffer {
            stream_id: 0,
            sample: owned_sample.as_ptr(),
            status: 0,
            events: null_mut(),
        };
        let mut status = 0u32;
        let f: unsafe extern "system" fn(
            *mut c_void,
            u32,
            u32,
            *mut MftOutputDataBuffer,
            *mut u32,
        ) -> HResult = vtbl_fn(transform.as_ptr(), 25);
        let hr = f(transform.as_ptr(), 0, 1, &mut out, &mut status);
        // MFT có thể trả sự kiện kèm theo; giải phóng để không rò rỉ.
        if !out.events.is_null() {
            drop(ComPtr(out.events));
        }
        if hr == MF_E_TRANSFORM_NEED_MORE_INPUT {
            if provides_samples && !out.sample.is_null() {
                drop(ComPtr(out.sample));
            }
            return Ok(OutputOutcome::NeedMoreInput);
        }
        if hr == MF_E_TRANSFORM_STREAM_CHANGE {
            if provides_samples && !out.sample.is_null() {
                drop(ComPtr(out.sample));
            }
            return Ok(OutputOutcome::StreamChange);
        }
        if hr != S_OK {
            if provides_samples && !out.sample.is_null() {
                drop(ComPtr(out.sample));
            }
            return Err(hr_err("Media Foundation xử lý đầu ra thất bại", hr));
        }
        if out.sample.is_null() {
            return Ok(OutputOutcome::NeedMoreInput);
        }
        let sample = if provides_samples {
            ComPtr(out.sample)
        } else {
            // Mẫu do ta cấp; MFT ghi vào đúng mẫu đó.
            std::mem::replace(&mut owned_sample, ComPtr::null())
        };
        let incomplete = out.status & MFT_OUTPUT_DATA_BUFFER_INCOMPLETE != 0;
        let mut buffer_ptr: *mut c_void = null_mut();
        let convert: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HResult =
            vtbl_fn(sample.as_ptr(), 41);
        let hr = convert(sample.as_ptr(), &mut buffer_ptr);
        if hr != S_OK || buffer_ptr.is_null() {
            return Err(hr_err("Không đọc được mẫu đầu ra Media Foundation", hr));
        }
        let buffer = ComPtr(buffer_ptr);
        let mut data: *mut u8 = null_mut();
        let mut max_len = 0u32;
        let mut cur_len = 0u32;
        let lock: unsafe extern "system" fn(
            *mut c_void,
            *mut *mut u8,
            *mut u32,
            *mut u32,
        ) -> HResult = vtbl_fn(buffer.as_ptr(), 3);
        let hr = lock(buffer.as_ptr(), &mut data, &mut max_len, &mut cur_len);
        if hr != S_OK || data.is_null() {
            return Err(hr_err("Không khóa được mẫu đầu ra Media Foundation", hr));
        }
        let bytes = std::slice::from_raw_parts(data, cur_len as usize).to_vec();
        let unlock: unsafe extern "system" fn(*mut c_void) -> HResult = vtbl_fn(buffer.as_ptr(), 4);
        unlock(buffer.as_ptr());
        Ok(OutputOutcome::Sample { bytes, incomplete })
    }

    unsafe fn process_input(transform: &ComPtr, sample: &ComPtr) -> HResult {
        let f: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, u32) -> HResult =
            vtbl_fn(transform.as_ptr(), 24);
        f(transform.as_ptr(), 0, sample.as_ptr(), 0)
    }

    unsafe fn set_low_latency(transform: &ComPtr, decoder: bool) {
        if let Ok(attrs) = get_attributes(transform) {
            attr_set_u32(&attrs, &MF_LOW_LATENCY, 1);
        }
        if let Some(api) = transform.query_interface(&IID_ICODEC_API) {
            // Bộ giải mã Microsoft dùng VT_UI4, bộ mã hóa dùng VT_BOOL
            // cho CODECAPI_AVLowLatencyMode (tài liệu Microsoft).
            let value = if decoder {
                Variant::ui4(1)
            } else {
                Variant::bool(true)
            };
            codec_api_set(&api, &MF_LOW_LATENCY, &value);
        }
    }

    unsafe fn get_attributes(transform: &ComPtr) -> Result<ComPtr, String> {
        let mut out: *mut c_void = null_mut();
        let f: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HResult =
            vtbl_fn(transform.as_ptr(), 8);
        let hr = f(transform.as_ptr(), &mut out);
        if hr != S_OK || out.is_null() {
            return Err(hr_err("Không đọc được thuộc tính Media Foundation", hr));
        }
        Ok(ComPtr(out))
    }

    pub struct WinEncoder {
        transform: ComPtr,
        codec_api: Option<ComPtr>,
        config: H264Config,
        provides_samples: bool,
        output_alloc_size: u32,
        sequence_header: Vec<u8>,
        nv12: Vec<u8>,
        force_keyframe_next: bool,
        // Khai báo cuối: hủy sau transform/codec_api.
        _session: MfSession,
    }

    impl WinEncoder {
        pub fn new(config: H264Config) -> Result<Self, String> {
            config.validate()?;
            let session = MfSession::new()?;
            unsafe {
                let transform = create_transform(&CLSID_CMS_H264_ENCODER_MFT, "mã hóa")?;
                set_low_latency(&transform, false);
                let codec_api = transform.query_interface(&IID_ICODEC_API);
                if let Some(api) = &codec_api {
                    // LowDelayVBR (4): bitrate trung bình + trần, độ trễ
                    // thấp; không B-frame để không sắp xếp lại khung.
                    codec_api_set(api, &CODECAPI_RATE_CONTROL_MODE, &Variant::ui4(4));
                    codec_api_set(
                        api,
                        &CODECAPI_MEAN_BITRATE,
                        &Variant::ui4(config.bitrate_kbps * 1000),
                    );
                    codec_api_set(
                        api,
                        &CODECAPI_MAX_BITRATE,
                        &Variant::ui4(config.bitrate_kbps * 1500),
                    );
                    codec_api_set(
                        api,
                        &CODECAPI_GOP_SIZE,
                        &Variant::ui4(u32::from(config.fps) * 2),
                    );
                    codec_api_set(api, &CODECAPI_B_PICTURE_COUNT, &Variant::ui4(0));
                    codec_api_set(api, &CODECAPI_CABAC_ENABLE, &Variant::bool(false));
                    codec_api_set(api, &CODECAPI_REAL_TIME, &Variant::bool(true));
                }
                // Bộ mã hóa yêu cầu đặt loại đầu ra trước loại đầu vào.
                let output_type = make_media_type(&MF_VIDEO_FORMAT_H264, &config)?;
                attr_set_u32(&output_type, &MF_MT_AVG_BITRATE, config.bitrate_kbps * 1000);
                // Baseline (66): giải mã nhẹ nhất cho máy yếu, không B-frame.
                attr_set_u32(&output_type, &MF_MT_MPEG2_PROFILE, 66);
                let hr = set_transform_type(&transform, true, &output_type);
                if hr != S_OK {
                    return Err(hr_err(
                        "Bộ mã hóa H.264 không nhận cấu hình đầu ra (độ phân giải/fps/bitrate)",
                        hr,
                    ));
                }
                let input_type = make_media_type(&MF_VIDEO_FORMAT_NV12, &config)?;
                attr_set_u32(&input_type, &MF_MT_DEFAULT_STRIDE, u32::from(config.width));
                attr_set_u32(&input_type, &MF_MT_FIXED_SIZE_SAMPLES, 1);
                attr_set_u32(
                    &input_type,
                    &MF_MT_SAMPLE_SIZE,
                    u32::from(config.width) * u32::from(config.height) * 3 / 2,
                );
                let hr = set_transform_type(&transform, false, &input_type);
                if hr != S_OK {
                    return Err(hr_err("Bộ mã hóa H.264 không nhận đầu vào NV12", hr));
                }
                let (provides_samples, output_alloc_size) = output_stream_info(&transform);
                process_message(&transform, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING);
                process_message(&transform, MFT_MESSAGE_NOTIFY_START_OF_STREAM);
                let sequence_header = read_sequence_header(&transform);
                Ok(Self {
                    transform,
                    codec_api,
                    config,
                    provides_samples,
                    output_alloc_size,
                    sequence_header,
                    nv12: Vec::new(),
                    force_keyframe_next: true,
                    _session: session,
                })
            }
        }

        pub fn sequence_header(&self) -> &[u8] {
            &self.sequence_header
        }

        pub fn force_keyframe(&mut self) {
            self.force_keyframe_next = true;
        }

        pub fn set_bitrate_kbps(&mut self, bitrate_kbps: u32) -> Result<(), String> {
            if bitrate_kbps == self.config.bitrate_kbps {
                return Ok(());
            }
            let Some(api) = &self.codec_api else {
                return Err("Bộ mã hóa H.264 không hỗ trợ đổi bitrate trực tiếp".to_string());
            };
            unsafe {
                let hr = codec_api_set(
                    api,
                    &CODECAPI_MEAN_BITRATE,
                    &Variant::ui4(bitrate_kbps * 1000),
                );
                if hr != S_OK {
                    return Err(hr_err("Không đổi được bitrate H.264 trực tiếp", hr));
                }
                codec_api_set(
                    api,
                    &CODECAPI_MAX_BITRATE,
                    &Variant::ui4(bitrate_kbps * 1500),
                );
            }
            self.config.bitrate_kbps = bitrate_kbps;
            Ok(())
        }

        pub fn encode_bgra(
            &mut self,
            bgra: &[u8],
            timestamp_ms: u64,
        ) -> Result<Vec<EncodedH264Frame>, String> {
            bgra_to_nv12_into(self.config.width, self.config.height, bgra, &mut self.nv12);
            if self.nv12.is_empty() {
                return Err("Khung BGRA chụp màn hình không đúng kích thước H.264".to_string());
            }
            unsafe {
                if self.force_keyframe_next {
                    if let Some(api) = &self.codec_api {
                        codec_api_set(api, &CODECAPI_FORCE_KEY_FRAME, &Variant::ui4(1));
                    }
                    self.force_keyframe_next = false;
                }
                let sample = make_sample(&self.nv12, timestamp_ms, self.config.fps)?;
                let mut hr = process_input(&self.transform, &sample);
                let mut frames = Vec::new();
                if hr == MF_E_NOTACCEPTING {
                    // Đầu ra còn tồn: rút hết rồi nạp lại một lần.
                    frames.extend(self.drain_output(timestamp_ms)?);
                    hr = process_input(&self.transform, &sample);
                }
                if hr != S_OK {
                    return Err(hr_err("Bộ mã hóa H.264 từ chối khung hình", hr));
                }
                frames.extend(self.drain_output(timestamp_ms)?);
                Ok(frames)
            }
        }

        unsafe fn drain_output(
            &mut self,
            timestamp_ms: u64,
        ) -> Result<Vec<EncodedH264Frame>, String> {
            let mut frames = Vec::new();
            for _ in 0..8 {
                match process_output(
                    &self.transform,
                    self.provides_samples,
                    self.output_alloc_size.max(256 * 1024),
                )? {
                    OutputOutcome::NeedMoreInput => break,
                    OutputOutcome::StreamChange => {
                        let header = read_sequence_header(&self.transform);
                        if !header.is_empty() {
                            self.sequence_header = header;
                        }
                    }
                    OutputOutcome::Sample { bytes, incomplete } => {
                        if let Some(annexb) = normalize_to_annexb(&bytes) {
                            let extracted = annexb_extract_sps_pps(&annexb);
                            if !extracted.is_empty() {
                                self.sequence_header = extracted;
                            }
                            let keyframe = annexb_is_keyframe(&annexb);
                            let data = ensure_keyframe_has_sps_pps(&annexb, &self.sequence_header);
                            if !data.is_empty() && data.len() <= MAX_BROADCAST_H264_BYTES {
                                frames.push(EncodedH264Frame {
                                    data,
                                    keyframe,
                                    timestamp_ms,
                                });
                            }
                        }
                        if !incomplete {
                            // Chế độ độ trễ thấp: một khung vào, tối đa
                            // một khung ra; vẫn vòng tiếp để rút khung
                            // tồn nếu MFT trả thêm.
                            continue;
                        }
                    }
                }
            }
            Ok(frames)
        }
    }

    unsafe fn read_sequence_header(transform: &ComPtr) -> Vec<u8> {
        let mut out: *mut c_void = null_mut();
        let f: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HResult =
            vtbl_fn(transform.as_ptr(), 18);
        if f(transform.as_ptr(), 0, &mut out) != S_OK || out.is_null() {
            return Vec::new();
        }
        let current = ComPtr(out);
        match attr_get_allocated_blob(&current, &MF_MT_MPEG_SEQUENCE_HEADER) {
            Some(blob) => {
                let normalized = normalize_to_annexb(&blob).unwrap_or(blob);
                annexb_extract_sps_pps(&normalized)
            }
            None => Vec::new(),
        }
    }

    pub struct WinDecoder {
        transform: ComPtr,
        config: H264Config,
        provides_samples: bool,
        output_alloc_size: u32,
        output_stride: usize,
        // Khai báo cuối: hủy sau transform.
        _session: MfSession,
    }

    impl WinDecoder {
        pub fn new(config: H264Config, sequence_header: &[u8]) -> Result<Self, String> {
            config.validate()?;
            let session = MfSession::new()?;
            unsafe {
                let transform = create_transform(&CLSID_CMS_H264_DECODER_MFT, "giải mã")?;
                set_low_latency(&transform, true);
                // Bộ giải mã: đặt loại đầu vào (H.264 Annex-B) trước.
                let input_type = make_media_type(&MF_VIDEO_FORMAT_H264, &config)?;
                if !sequence_header.is_empty() {
                    attr_set_blob(&input_type, &MF_MT_MPEG_SEQUENCE_HEADER, sequence_header);
                }
                let hr = set_transform_type(&transform, false, &input_type);
                if hr != S_OK {
                    return Err(hr_err("Bộ giải mã H.264 không nhận cấu hình đầu vào", hr));
                }
                let output_type = make_media_type(&MF_VIDEO_FORMAT_NV12, &config)?;
                attr_set_u32(&output_type, &MF_MT_DEFAULT_STRIDE, u32::from(config.width));
                let hr = set_transform_type(&transform, true, &output_type);
                if hr != S_OK {
                    // Thử loại đầu ra NV12 mà MFT tự đề xuất.
                    let mut accepted = false;
                    for index in 0..16u32 {
                        let mut out: *mut c_void = null_mut();
                        let get_available: unsafe extern "system" fn(
                            *mut c_void,
                            u32,
                            u32,
                            *mut *mut c_void,
                        )
                            -> HResult = vtbl_fn(transform.as_ptr(), 14);
                        if get_available(transform.as_ptr(), 0, index, &mut out) != S_OK
                            || out.is_null()
                        {
                            break;
                        }
                        let candidate = ComPtr(out);
                        let mut subtype = Guid {
                            data1: 0,
                            data2: 0,
                            data3: 0,
                            data4: [0; 8],
                        };
                        let get_guid: unsafe extern "system" fn(
                            *mut c_void,
                            *const Guid,
                            *mut Guid,
                        )
                            -> HResult = vtbl_fn(candidate.as_ptr(), 10);
                        if get_guid(candidate.as_ptr(), &MF_MT_SUBTYPE, &mut subtype) == S_OK
                            && subtype == MF_VIDEO_FORMAT_NV12
                            && set_transform_type(&transform, true, &candidate) == S_OK
                        {
                            accepted = true;
                            break;
                        }
                    }
                    if !accepted {
                        return Err(hr_err("Bộ giải mã H.264 không cho đầu ra NV12", hr));
                    }
                }
                let (provides_samples, output_alloc_size) = output_stream_info(&transform);
                let output_stride = read_output_stride(&transform, config.width);
                process_message(&transform, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING);
                process_message(&transform, MFT_MESSAGE_NOTIFY_START_OF_STREAM);
                Ok(Self {
                    transform,
                    config,
                    provides_samples,
                    output_alloc_size,
                    output_stride,
                    _session: session,
                })
            }
        }

        pub fn reset(&mut self) {
            unsafe {
                process_message(&self.transform, MFT_MESSAGE_COMMAND_FLUSH);
                process_message(&self.transform, MFT_MESSAGE_NOTIFY_START_OF_STREAM);
            }
        }

        pub fn decode(
            &mut self,
            annexb: &[u8],
            timestamp_ms: u64,
        ) -> Result<Vec<(u16, u16, Vec<u8>)>, String> {
            unsafe {
                let sample = make_sample(annexb, timestamp_ms, self.config.fps)?;
                let mut hr = process_input(&self.transform, &sample);
                let mut frames = Vec::new();
                if hr == MF_E_NOTACCEPTING {
                    frames.extend(self.drain_output()?);
                    hr = process_input(&self.transform, &sample);
                }
                if hr != S_OK {
                    return Err(hr_err("Bộ giải mã H.264 từ chối khung hình", hr));
                }
                frames.extend(self.drain_output()?);
                Ok(frames)
            }
        }

        unsafe fn drain_output(&mut self) -> Result<Vec<(u16, u16, Vec<u8>)>, String> {
            let mut frames = Vec::new();
            for _ in 0..8 {
                let alloc = self
                    .output_alloc_size
                    .max(u32::from(self.config.width) * u32::from(self.config.height) * 3 / 2);
                match process_output(&self.transform, self.provides_samples, alloc)? {
                    OutputOutcome::NeedMoreInput => break,
                    OutputOutcome::StreamChange => {
                        // MFT đổi định dạng đầu ra (vd stride đệm): nhận
                        // loại NV12 đầu tiên nó đề xuất rồi rút tiếp.
                        let mut accepted = false;
                        for index in 0..16u32 {
                            let mut out: *mut c_void = null_mut();
                            let get_available: unsafe extern "system" fn(
                                *mut c_void,
                                u32,
                                u32,
                                *mut *mut c_void,
                            )
                                -> HResult = vtbl_fn(self.transform.as_ptr(), 14);
                            if get_available(self.transform.as_ptr(), 0, index, &mut out) != S_OK
                                || out.is_null()
                            {
                                break;
                            }
                            let candidate = ComPtr(out);
                            if set_transform_type(&self.transform, true, &candidate) == S_OK {
                                accepted = true;
                                break;
                            }
                        }
                        if !accepted {
                            return Err("Bộ giải mã H.264 đổi định dạng đầu ra không tương thích"
                                .to_string());
                        }
                        self.output_stride = read_output_stride(&self.transform, self.config.width);
                        let (provides, size) = output_stream_info(&self.transform);
                        self.provides_samples = provides;
                        self.output_alloc_size = size;
                    }
                    OutputOutcome::Sample { bytes, incomplete } => {
                        let mut bgra = Vec::new();
                        if nv12_to_bgra_into(
                            self.config.width,
                            self.config.height,
                            self.output_stride,
                            &bytes,
                            &mut bgra,
                        ) {
                            frames.push((self.config.width, self.config.height, bgra));
                        }
                        if !incomplete {
                            continue;
                        }
                    }
                }
            }
            Ok(frames)
        }
    }

    unsafe fn read_output_stride(transform: &ComPtr, width: u16) -> usize {
        let mut out: *mut c_void = null_mut();
        let f: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HResult =
            vtbl_fn(transform.as_ptr(), 18);
        if f(transform.as_ptr(), 0, &mut out) != S_OK || out.is_null() {
            return usize::from(width);
        }
        let current = ComPtr(out);
        match attr_get_u32(&current, &MF_MT_DEFAULT_STRIDE) {
            Some(stride) if (stride as i32) >= i32::from(width) => stride as usize,
            _ => usize::from(width),
        }
    }
}

// ---------------------------------------------------------------------------
// Giao diện công khai (Windows: Media Foundation thật; nơi khác: lỗi rõ)
// ---------------------------------------------------------------------------

#[cfg_attr(windows, allow(dead_code))]
fn unsupported(what: &str) -> String {
    format!(
        "H.264 chỉ dùng bộ {what} Media Foundation trên Windows; hệ điều hành hiện tại không hỗ trợ, tự rơi về JPEG"
    )
}

/// Dò bộ mã hóa H.264 của Windows (kết quả nhớ đệm theo tiến trình).
pub fn h264_encoder_available() -> bool {
    #[cfg(windows)]
    {
        use std::sync::OnceLock;
        static AVAILABLE: OnceLock<bool> = OnceLock::new();
        *AVAILABLE.get_or_init(win_mf::probe_encoder)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Dò bộ giải mã H.264 của Windows (kết quả nhớ đệm theo tiến trình).
/// Agent chỉ quảng bá khả năng H.264 khi hàm này đúng, để máy thiếu
/// Media Foundation nhận JPEG ngay từ đầu thay vì đứng hình.
pub fn h264_decoder_available() -> bool {
    #[cfg(windows)]
    {
        use std::sync::OnceLock;
        static AVAILABLE: OnceLock<bool> = OnceLock::new();
        *AVAILABLE.get_or_init(win_mf::probe_decoder)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub struct H264Encoder {
    config: H264Config,
    #[cfg(windows)]
    inner: win_mf::WinEncoder,
}

impl H264Encoder {
    pub fn new(config: H264Config) -> Result<Self, String> {
        config.validate()?;
        #[cfg(windows)]
        {
            Ok(Self {
                config,
                inner: win_mf::WinEncoder::new(config)?,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = config;
            Err(unsupported("mã hóa"))
        }
    }

    pub fn config(&self) -> H264Config {
        self.config
    }

    pub fn sequence_header(&self) -> Vec<u8> {
        #[cfg(windows)]
        {
            self.inner.sequence_header().to_vec()
        }
        #[cfg(not(windows))]
        {
            Vec::new()
        }
    }

    pub fn force_keyframe(&mut self) {
        #[cfg(windows)]
        self.inner.force_keyframe();
    }

    pub fn set_bitrate_kbps(&mut self, bitrate_kbps: u32) -> Result<(), String> {
        #[cfg(windows)]
        {
            self.inner.set_bitrate_kbps(bitrate_kbps)?;
            self.config.bitrate_kbps = bitrate_kbps;
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let _ = bitrate_kbps;
            Err(unsupported("mã hóa"))
        }
    }

    /// Mã hóa một khung BGRA; trả 0..n khung Annex-B (thường đúng 1 ở
    /// chế độ độ trễ thấp; 0 khi bộ mã hóa còn đang nạp khung đầu).
    pub fn encode_bgra(
        &mut self,
        bgra: &[u8],
        timestamp_ms: u64,
    ) -> Result<Vec<EncodedH264Frame>, String> {
        #[cfg(windows)]
        {
            self.inner.encode_bgra(bgra, timestamp_ms)
        }
        #[cfg(not(windows))]
        {
            let _ = (bgra, timestamp_ms);
            Err(unsupported("mã hóa"))
        }
    }
}

pub struct H264Decoder {
    config: H264Config,
    #[cfg(windows)]
    inner: win_mf::WinDecoder,
}

impl H264Decoder {
    pub fn new(config: H264Config, sequence_header: &[u8]) -> Result<Self, String> {
        config.validate()?;
        if sequence_header.len() > MAX_BROADCAST_H264_SEQUENCE_HEADER_BYTES {
            return Err("Sequence header H.264 (SPS/PPS) vượt giới hạn".to_string());
        }
        #[cfg(windows)]
        {
            Ok(Self {
                config,
                inner: win_mf::WinDecoder::new(config, sequence_header)?,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = sequence_header;
            Err(unsupported("giải mã"))
        }
    }

    pub fn config(&self) -> H264Config {
        self.config
    }

    /// Xóa trạng thái tham chiếu sau khi lỡ khung; khung khóa kế tiếp
    /// giải mã lại từ đầu.
    pub fn reset(&mut self) {
        #[cfg(windows)]
        self.inner.reset();
    }

    /// Giải mã một khung Annex-B thành 0..n khung BGRA (thường đúng 1;
    /// 0 khi bộ giải mã cần thêm khung đầu vào).
    pub fn decode(
        &mut self,
        annexb: &[u8],
        timestamp_ms: u64,
    ) -> Result<Vec<(u16, u16, Vec<u8>)>, String> {
        if annexb.is_empty() || annexb.len() > MAX_BROADCAST_H264_BYTES {
            return Err("Khung H.264 rỗng hoặc vượt giới hạn".to_string());
        }
        #[cfg(windows)]
        {
            self.inner.decode(annexb, timestamp_ms)
        }
        #[cfg(not(windows))]
        {
            let _ = (annexb, timestamp_ms);
            Err(unsupported("giải mã"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nal(kind: u8, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![0, 0, 0, 1, 0x60 | kind];
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn bgra_nv12_roundtrip_keeps_colors_approximately() {
        // 4x2: đỏ, xanh lá, xanh dương, trắng / đen, vàng, xám, cam.
        let pixels: [[u8; 4]; 8] = [
            [0, 0, 255, 255],
            [0, 255, 0, 255],
            [255, 0, 0, 255],
            [255, 255, 255, 255],
            [0, 0, 0, 255],
            [0, 255, 255, 255],
            [128, 128, 128, 255],
            [0, 128, 255, 255],
        ];
        let bgra: Vec<u8> = pixels.concat();
        let mut nv12 = Vec::new();
        bgra_to_nv12_into(4, 2, &bgra, &mut nv12);
        assert_eq!(nv12.len(), 4 * 2 * 3 / 2);
        let mut back = Vec::new();
        assert!(nv12_to_bgra_into(4, 2, 4, &nv12, &mut back));
        // Trắng/đen/xám (không màu) phải gần như nguyên vẹn; màu bão
        // hòa lệch do lấy mẫu màu 4:2:0 nhưng vẫn đúng tông trội.
        assert!(
            back[12] > 235 && back[13] > 235 && back[14] > 235,
            "trắng: {:?}",
            &back[12..16]
        );
        assert!(
            back[16] < 20 && back[17] < 20 && back[18] < 20,
            "đen: {:?}",
            &back[16..20]
        );
        // Khối 2x2 đỏ/lục/lam/trắng bị lấy mẫu màu 4:2:0 trộn mạnh;
        // kiểm tra tông màu trên vùng đỏ đồng nhất riêng.
        let red: Vec<u8> = [0, 0, 255, 255].repeat(8);
        let mut nv12_red = Vec::new();
        bgra_to_nv12_into(4, 2, &red, &mut nv12_red);
        let mut back_red = Vec::new();
        assert!(nv12_to_bgra_into(4, 2, 4, &nv12_red, &mut back_red));
        assert!(
            back_red[2] > 200 && back_red[1] < 60 && back_red[0] < 60,
            "đỏ: {:?}",
            &back_red[0..4]
        );
    }

    #[test]
    fn nv12_stride_padding_is_respected() {
        // 2x2 trắng với stride đệm 4: Y=235, UV=128.
        let mut nv12 = vec![0u8; 4 * 2 + 4];
        for row in 0..2 {
            nv12[row * 4] = 235;
            nv12[row * 4 + 1] = 235;
        }
        nv12[8] = 128;
        nv12[9] = 128;
        let mut bgra = Vec::new();
        assert!(nv12_to_bgra_into(2, 2, 4, &nv12, &mut bgra));
        assert!(bgra.iter().step_by(4).all(|&b| b > 235));
        // Buffer quá ngắn: từ chối, không ghi dở.
        let mut keep = vec![9u8; 16];
        assert!(!nv12_to_bgra_into(2, 2, 4, &nv12[..5], &mut keep));
        assert_eq!(keep, vec![9u8; 16]);
    }

    #[test]
    fn annexb_keyframe_and_sps_pps_extraction() {
        let mut frame = nal(7, &[0x42, 0x00, 0x1e]);
        frame.extend(nal(8, &[0xce, 0x38]));
        frame.extend(nal(5, &[0x88, 0x84]));
        assert!(annexb_is_keyframe(&frame));
        let header = annexb_extract_sps_pps(&frame);
        assert_eq!(header.len(), frame.len() - nal(5, &[0x88, 0x84]).len());
        let p_frame = nal(1, &[0x9a, 0x22]);
        assert!(!annexb_is_keyframe(&p_frame));
        assert!(annexb_extract_sps_pps(&p_frame).is_empty());
        // Khung khóa thiếu SPS/PPS được chèn sequence header; khung
        // thường thì không.
        let bare_idr = nal(5, &[0x88]);
        let joined = ensure_keyframe_has_sps_pps(&bare_idr, &header);
        assert!(joined.starts_with(&header));
        assert_eq!(ensure_keyframe_has_sps_pps(&p_frame, &header), p_frame);
    }

    #[test]
    fn avcc_is_normalized_to_annexb_and_garbage_rejected() {
        let mut avcc = Vec::new();
        for payload in [&[0x67u8, 0x42][..], &[0x68, 0xce][..], &[0x65, 0x88][..]] {
            avcc.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            avcc.extend_from_slice(payload);
        }
        let annexb = normalize_to_annexb(&avcc).expect("avcc hợp lệ");
        assert!(annexb_is_keyframe(&annexb));
        assert!(!annexb_extract_sps_pps(&annexb).is_empty());
        assert!(normalize_to_annexb(&[]).is_none());
        assert!(normalize_to_annexb(&[0, 0, 0, 99, 1, 2]).is_none());
        assert!(normalize_to_annexb(b"not a video frame at all").is_none());
    }

    #[test]
    fn gate_drops_p_frames_after_gap_until_keyframe() {
        let mut gate = H264Gate::new();
        // Chưa có khung khóa: khung thường đầu tiên bị bỏ.
        assert!(!gate.accept(1, false));
        assert!(gate.accept(2, true));
        assert!(gate.accept(3, false));
        assert!(gate.accept(4, false));
        // Lỡ seq 5: seq 6,7 thường bị bỏ, seq 8 khóa mở lại.
        assert!(!gate.accept(6, false));
        assert!(!gate.accept(7, false));
        assert!(gate.waiting_keyframe());
        assert!(gate.accept(8, true));
        assert!(gate.accept(9, false));
        // Trùng/lùi seq bị bỏ.
        assert!(!gate.accept(9, false));
        assert!(!gate.accept(3, true));
        assert!(gate.dropped_waiting_keyframe >= 4);
    }

    #[test]
    fn config_validation_bounds() {
        assert!(H264Config {
            width: 1280,
            height: 720,
            fps: 30,
            bitrate_kbps: 3000
        }
        .validate()
        .is_ok());
        assert!(H264Config {
            width: 1279,
            height: 720,
            fps: 30,
            bitrate_kbps: 3000
        }
        .validate()
        .is_err());
        assert!(H264Config {
            width: 1280,
            height: 720,
            fps: 31,
            bitrate_kbps: 3000
        }
        .validate()
        .is_err());
    }

    /// Vòng tròn thật qua Media Foundation trên Windows (CI Windows
    /// chạy test này): mã hóa khung BGRA tổng hợp, khung khóa phải
    /// kèm SPS/PPS và giải mã lại đúng kích thước. Máy Windows không
    /// có bộ mã hóa/giải mã thì bỏ qua (đường JPEG dự phòng đã có
    /// test riêng), không coi là lỗi.
    #[cfg(windows)]
    #[test]
    fn windows_media_foundation_encode_decode_roundtrip() {
        if !h264_encoder_available() || !h264_decoder_available() {
            return;
        }
        let config = H264Config {
            width: 640,
            height: 360,
            fps: 24,
            bitrate_kbps: 1200,
        };
        let mut encoder = H264Encoder::new(config).expect("tạo bộ mã hóa H.264");
        let mut keyframe = None;
        for i in 0..60u64 {
            let mut bgra = vec![0u8; 640 * 360 * 4];
            for (idx, px) in bgra.chunks_exact_mut(4).enumerate() {
                px[0] = ((idx / 640) % 256) as u8;
                px[1] = ((idx % 640) % 256) as u8;
                px[2] = ((i * 4) % 256) as u8;
                px[3] = 255;
            }
            for frame in encoder.encode_bgra(&bgra, i * 42).expect("mã hóa H.264") {
                if frame.keyframe {
                    keyframe = Some(frame);
                }
            }
            if keyframe.is_some() {
                break;
            }
        }
        let keyframe = keyframe.expect("bộ mã hóa phải trả khung khóa");
        assert!(annexb_is_keyframe(&keyframe.data));
        assert!(
            !annexb_extract_sps_pps(&keyframe.data).is_empty(),
            "khung khóa phải kèm SPS/PPS"
        );
        let mut decoder =
            H264Decoder::new(config, &encoder.sequence_header()).expect("tạo bộ giải mã H.264");
        let mut decoded = Vec::new();
        for i in 0..10u64 {
            decoded = decoder
                .decode(&keyframe.data, i * 42)
                .expect("giải mã H.264");
            if !decoded.is_empty() {
                break;
            }
        }
        assert!(!decoded.is_empty(), "bộ giải mã phải trả khung BGRA");
        let (w, h, bgra) = &decoded[0];
        assert_eq!((*w, *h), (640, 360));
        assert_eq!(bgra.len(), 640 * 360 * 4);
    }

    #[cfg(not(windows))]
    #[test]
    fn non_windows_encoder_decoder_fail_clearly_for_jpeg_fallback() {
        let config = H264Config {
            width: 1280,
            height: 720,
            fps: 24,
            bitrate_kbps: 2400,
        };
        assert!(!h264_encoder_available());
        assert!(!h264_decoder_available());
        let err = H264Encoder::new(config).err().expect("encoder phải lỗi");
        assert!(err.contains("JPEG"), "{err}");
        let err = H264Decoder::new(config, &[])
            .err()
            .expect("decoder phải lỗi");
        assert!(err.contains("JPEG"), "{err}");
    }
}
