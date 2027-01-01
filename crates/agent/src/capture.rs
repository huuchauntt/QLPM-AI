//! Workstation screen capture & encoders (JPEG for live 30–50 PC streaming + 24-bit BMP compatibility).
//! Zero external dependencies (pure Rust `std` + Win32 GDI FFI on Windows).
//!
//! On Windows interactive sessions, [`capture_windows_gdi_rgb`] captures the real virtual desktop
//! via `GetDC` -> `CreateCompatibleDC` -> `SetStretchBltMode(HALFTONE)` -> `StretchBlt` -> `GetDIBits`.
//! When running headless, in Session 0, or on non-Windows dev/test hosts, it falls back cleanly
//! to [`render_state_rgb`] reflecting the live workstation state (active app & lock status).

#[cfg(windows)]
use crate::jpeg::encode_bgra_to_jpeg_into;
use crate::jpeg::encode_rgb_to_jpeg;

const BMP_FILE_HEADER_SIZE: usize = 14;
const BMP_INFO_HEADER_SIZE: usize = 40;
const BMP_PIXEL_OFFSET: usize = BMP_FILE_HEADER_SIZE + BMP_INFO_HEADER_SIZE; // 54

// QLPM-AI classroom palette (R, G, B)
const COLOR_TEAL_HEADER: (u8, u8, u8) = (0x20, 0x9F, 0xBD); // #209fbd
const COLOR_AMBER_LOCK: (u8, u8, u8) = (0xFD, 0xB6, 0x66); // #fdb666
const COLOR_YELLOW_HIGHLIGHT: (u8, u8, u8) = (0xFF, 0xD4, 0x67); // #ffd467
const COLOR_CYAN_CHROME: (u8, u8, u8) = (0xA6, 0xD9, 0xE5); // #a6d9e5
const COLOR_WHITE_WORKSPACE: (u8, u8, u8) = (0xFF, 0xFF, 0xFF); // #ffffff
const COLOR_DARK_ACCENT: (u8, u8, u8) = (0x1F, 0x3A, 0x4D); // #1f3a4d

/// Reusable Win32 GDI `CreateDIBSection` capture cache that avoids reallocating GDI handles
/// and multi-megabyte BGRA/RGB buffers on every frame.
#[cfg(windows)]
mod win_gdi {
    use std::ffi::c_void;
    use std::ptr::null_mut;
    use std::sync::{Mutex, OnceLock};

    type HWND = *mut c_void;
    type HDC = *mut c_void;
    type HBITMAP = *mut c_void;
    type HGDIOBJ = *mut c_void;

    const SM_CXSCREEN: i32 = 0;
    const SM_CYSCREEN: i32 = 1;
    const SM_XVIRTUALSCREEN: i32 = 76;
    const SM_YVIRTUALSCREEN: i32 = 77;
    const SM_CXVIRTUALSCREEN: i32 = 78;
    const SM_CYVIRTUALSCREEN: i32 = 79;
    const HALFTONE: i32 = 4;
    const SRCCOPY: u32 = 0x00CC_0020;
    const DIB_RGB_COLORS: u32 = 0;
    const BI_RGB: u32 = 0;

    #[repr(C)]
    struct BitmapInfoHeader {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[repr(C)]
    struct BitmapInfo {
        bmi_header: BitmapInfoHeader,
        bmi_colors: [u32; 1],
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetDC(hwnd: HWND) -> HDC;
        fn ReleaseDC(hwnd: HWND, hdc: HDC) -> i32;
        fn GetSystemMetrics(index: i32) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(hdc: HDC) -> HDC;
        fn DeleteDC(hdc: HDC) -> i32;
        fn CreateDIBSection(
            hdc: HDC,
            pbmi: *const BitmapInfo,
            usage: u32,
            ppv_bits: *mut *mut c_void,
            h_section: *mut c_void,
            offset: u32,
        ) -> HBITMAP;
        fn SelectObject(hdc: HDC, h: HGDIOBJ) -> HGDIOBJ;
        fn DeleteObject(ho: HGDIOBJ) -> i32;
        fn SetStretchBltMode(hdc: HDC, mode: i32) -> i32;
        fn SetBrushOrgEx(hdc: HDC, x: i32, y: i32, lppt: *mut c_void) -> i32;
        fn StretchBlt(
            hdc_dest: HDC,
            x_dest: i32,
            y_dest: i32,
            w_dest: i32,
            h_dest: i32,
            hdc_src: HDC,
            x_src: i32,
            y_src: i32,
            w_src: i32,
            h_src: i32,
            rop: u32,
        ) -> i32;
        fn GdiFlush() -> i32;
    }

    struct ScreenDcGuard(HDC);

    impl Drop for ScreenDcGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    ReleaseDC(null_mut(), self.0);
                }
            }
        }
    }

    pub struct GdiCaptureCache {
        mem_dc: HDC,
        bmp: HBITMAP,
        old_obj: HGDIOBJ,
        bits_ptr: *mut u8,
        width: u16,
        height: u16,
        pub jpeg_buf: Vec<u8>,
    }

    // SAFETY: Protected by a global `Mutex` and uses a memory DC created from the desktop DC
    // (not tied to a thread-local window DC). All GDI operations happen while holding the mutex.
    unsafe impl Send for GdiCaptureCache {}

    impl GdiCaptureCache {
        fn release_handles(&mut self) {
            unsafe {
                if !self.mem_dc.is_null() && !self.old_obj.is_null() {
                    SelectObject(self.mem_dc, self.old_obj);
                    self.old_obj = null_mut();
                }
                if !self.bmp.is_null() {
                    DeleteObject(self.bmp);
                    self.bmp = null_mut();
                }
                if !self.mem_dc.is_null() {
                    DeleteDC(self.mem_dc);
                    self.mem_dc = null_mut();
                }
            }
            self.bits_ptr = null_mut();
            self.width = 0;
            self.height = 0;
        }

        fn ensure_size(&mut self, screen_dc: HDC, width: u16, height: u16) -> bool {
            if !self.mem_dc.is_null()
                && !self.bmp.is_null()
                && !self.bits_ptr.is_null()
                && self.width == width
                && self.height == height
            {
                return true;
            }
            self.release_handles();

            let pixel_count = match (width as usize).checked_mul(height as usize) {
                Some(n) if n > 0 => n,
                _ => return false,
            };
            let byte_len = match pixel_count.checked_mul(4) {
                Some(n) if n <= u32::MAX as usize => n,
                _ => return false,
            };

            unsafe {
                let mem_dc = CreateCompatibleDC(screen_dc);
                if mem_dc.is_null() {
                    return false;
                }
                self.mem_dc = mem_dc;

                let bmi = BitmapInfo {
                    bmi_header: BitmapInfoHeader {
                        bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                        bi_width: i32::from(width),
                        bi_height: -(i32::from(height)), // negative = top-down
                        bi_planes: 1,
                        bi_bit_count: 32,
                        bi_compression: BI_RGB,
                        bi_size_image: byte_len as u32,
                        bi_x_pels_per_meter: 0,
                        bi_y_pels_per_meter: 0,
                        bi_clr_used: 0,
                        bi_clr_important: 0,
                    },
                    bmi_colors: [0],
                };
                let mut ppv_bits: *mut c_void = null_mut();
                let bmp =
                    CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut ppv_bits, null_mut(), 0);
                if bmp.is_null() || ppv_bits.is_null() {
                    if !bmp.is_null() {
                        DeleteObject(bmp);
                    }
                    self.release_handles();
                    return false;
                }
                let old_obj = SelectObject(mem_dc, bmp);
                if old_obj.is_null() {
                    DeleteObject(bmp);
                    self.release_handles();
                    return false;
                }
                SetStretchBltMode(mem_dc, HALFTONE);
                SetBrushOrgEx(mem_dc, 0, 0, null_mut());

                self.bmp = bmp;
                self.old_obj = old_obj;
                self.bits_ptr = ppv_bits as *mut u8;
                self.width = width;
                self.height = height;
                true
            }
        }
    }

    impl Drop for GdiCaptureCache {
        fn drop(&mut self) {
            self.release_handles();
        }
    }

    fn cache() -> &'static Mutex<GdiCaptureCache> {
        static CACHE: OnceLock<Mutex<GdiCaptureCache>> = OnceLock::new();
        CACHE.get_or_init(|| {
            Mutex::new(GdiCaptureCache {
                mem_dc: null_mut(),
                bmp: null_mut(),
                old_obj: null_mut(),
                bits_ptr: null_mut(),
                width: 0,
                height: 0,
                jpeg_buf: Vec::new(),
            })
        })
    }

    pub fn with_captured_bgra<R, F>(width: u16, height: u16, f: F) -> Option<R>
    where
        F: FnOnce(&[u8], &mut Vec<u8>) -> R,
    {
        if width == 0 || height == 0 {
            return None;
        }
        let byte_len = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        let mut guard = cache().lock().ok()?;

        unsafe {
            let mut src_x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let mut src_y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let mut src_w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let mut src_h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            if src_w <= 0 || src_h <= 0 {
                src_x = 0;
                src_y = 0;
                src_w = GetSystemMetrics(SM_CXSCREEN);
                src_h = GetSystemMetrics(SM_CYSCREEN);
            }
            if src_w <= 0 || src_h <= 0 {
                return None;
            }

            let screen_dc = GetDC(null_mut());
            if screen_dc.is_null() {
                return None;
            }
            let dc_guard = ScreenDcGuard(screen_dc);

            if !guard.ensure_size(screen_dc, width, height) {
                return None;
            }
            let blt_ok = StretchBlt(
                guard.mem_dc,
                0,
                0,
                i32::from(width),
                i32::from(height),
                screen_dc,
                src_x,
                src_y,
                src_w,
                src_h,
                SRCCOPY,
            );
            GdiFlush();
            drop(dc_guard);
            if blt_ok == 0 || guard.bits_ptr.is_null() {
                return None;
            }
            let bgra = std::slice::from_raw_parts(guard.bits_ptr, byte_len);
            let res = f(bgra, &mut guard.jpeg_buf);
            Some(res)
        }
    }
}

#[cfg(windows)]
fn capture_windows_gdi_rgb(width: u16, height: u16) -> Option<Vec<u8>> {
    win_gdi::with_captured_bgra(width, height, |bgra, _| {
        let mut rgb = Vec::with_capacity((width as usize) * (height as usize) * 3);
        for px in bgra.chunks_exact(4) {
            rgb.push(px[2]); // R
            rgb.push(px[1]); // G
            rgb.push(px[0]); // B
        }
        rgb
    })
}

/// Capture top-down 24-bit RGB screen buffer (real Windows desktop via GDI or synthesized state image).
pub fn capture_screen_rgb(width: u16, height: u16, active_app: &str, locked: bool) -> Vec<u8> {
    #[cfg(windows)]
    {
        if !locked {
            if let Some(rgb) = capture_windows_gdi_rgb(width, height) {
                return rgb;
            }
        }
    }
    render_state_rgb(width, height, active_app, locked)
}

/// Sàn chất lượng JPEG cho ảnh thumbnail nhỏ (≤480×270): preset mặc định
/// 320×180 q60 phóng to khi giáo viên hover xem trước bị mờ/vỡ chữ, trong
/// khi nâng q60 -> q74 chỉ thêm vài KB/khung. 40 máy gửi mỗi 2,5 giây:
/// kể cả 30 KB/khung cũng chỉ ~0,5 MB/s (~4 Mbps) vào máy giáo viên, an
/// toàn cho LAN phòng máy. Khung HD/chiếu bài mẫu (≥640) giữ nguyên
/// chất lượng máy giáo viên yêu cầu, không tự ý nâng (băng thông theo fps).
pub(crate) fn effective_jpeg_quality(width: u16, height: u16, quality: u8) -> u8 {
    if width <= 480 && height <= 270 {
        quality.max(74)
    } else {
        quality
    }
}

/// Capture screen and encode as Baseline DCT JPEG (`image/jpeg`, YCbCr 4:2:0).
/// On Windows, encodes directly from the cached `CreateDIBSection` BGRA buffer with no intermediate
/// RGB copy.
pub fn capture_screen_jpeg(
    width: u16,
    height: u16,
    active_app: &str,
    locked: bool,
    quality: u8,
) -> Vec<u8> {
    let quality = effective_jpeg_quality(width, height, quality);
    #[cfg(windows)]
    {
        if !locked {
            if let Some(bytes) = win_gdi::with_captured_bgra(width, height, |bgra, jpeg_buf| {
                encode_bgra_to_jpeg_into(width, height, bgra, quality, jpeg_buf);
                jpeg_buf.clone()
            }) {
                if !bytes.is_empty() {
                    return bytes;
                }
            }
        }
    }
    let rgb = render_state_rgb(width, height, active_app, locked);
    encode_rgb_to_jpeg(width, height, &rgb, quality)
}

/// Render synthetic workstation state image as Baseline DCT JPEG (used in dry-run / unit tests).
pub fn capture_state_jpeg(
    width: u16,
    height: u16,
    active_app: &str,
    locked: bool,
    quality: u8,
) -> Vec<u8> {
    let rgb = render_state_rgb(width, height, active_app, locked);
    encode_rgb_to_jpeg(
        width,
        height,
        &rgb,
        effective_jpeg_quality(width, height, quality),
    )
}

/// Capture (or synthesize) a valid 24-bit Windows BMP thumbnail of the student workstation.
pub fn capture_screen_thumbnail(
    width: u16,
    height: u16,
    active_app: &str,
    locked: bool,
) -> Vec<u8> {
    let rgb = capture_screen_rgb(width, height, active_app, locked);
    encode_rgb_to_bmp24(width, height, &rgb)
}

/// Compute a lightweight deterministic hash of the active app name for subtle UI variation.
fn app_fingerprint(active_app: &str) -> u32 {
    let mut h: u32 = 2166136261;
    for b in active_app.as_bytes() {
        h ^= u32::from(*b);
        h = h.wrapping_mul(16777619);
    }
    h
}

/// Render a top-down 24-bit RGB workstation preview matching the QLPM-AI palette.
fn render_state_rgb(width: u16, height: u16, active_app: &str, locked: bool) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let mut rgb = Vec::with_capacity(w * h * 3);
    if w == 0 || h == 0 {
        return rgb;
    }

    let app_lower = active_app.to_ascii_lowercase();
    let is_highlight_app = app_lower.contains("scratch") || app_lower.contains("exam");
    let fp = app_fingerprint(active_app);

    let header_h = ((h * 18) / 100).max(1);
    let taskbar_h = ((h * 12) / 100).max(1);
    let body_top = header_h;
    let body_bottom = h.saturating_sub(taskbar_h);
    let sidebar_w = ((w * 18) / 100).max(1);
    let highlight_band_end = body_top + ((body_bottom.saturating_sub(body_top)) * 24 / 100).max(1);

    let lock_band_top = body_top + (body_bottom.saturating_sub(body_top)) / 5;
    let lock_band_bottom = body_bottom.saturating_sub((body_bottom.saturating_sub(body_top)) / 5);
    let lock_box_left = w / 3;
    let lock_box_right = w.saturating_sub(w / 3);

    let pill_w = (w / 5).max(4);
    let pill_max_x = w.saturating_sub(pill_w + 4).max(1);
    let pill_start = 4 + ((fp as usize) % pill_max_x);
    let pill_end = (pill_start + pill_w).min(w);
    let line_step = (h / 8).max(6);

    for visual_y in 0..h {
        for x in 0..w {
            let (r, g, b) = if visual_y < header_h {
                if visual_y >= header_h / 3
                    && visual_y < (header_h * 2) / 3
                    && x >= w.saturating_sub(14)
                    && x < w.saturating_sub(4)
                {
                    if locked {
                        COLOR_AMBER_LOCK
                    } else if is_highlight_app {
                        COLOR_YELLOW_HIGHLIGHT
                    } else {
                        COLOR_WHITE_WORKSPACE
                    }
                } else {
                    COLOR_TEAL_HEADER
                }
            } else if visual_y >= body_bottom {
                if x >= pill_start && x < pill_end && visual_y > body_bottom {
                    if locked {
                        COLOR_AMBER_LOCK
                    } else if is_highlight_app {
                        COLOR_YELLOW_HIGHLIGHT
                    } else {
                        COLOR_TEAL_HEADER
                    }
                } else {
                    COLOR_CYAN_CHROME
                }
            } else if locked {
                if visual_y >= lock_band_top && visual_y < lock_band_bottom {
                    let on_border = visual_y == lock_band_top
                        || visual_y + 1 == lock_band_bottom
                        || (x >= lock_box_left
                            && x < lock_box_right
                            && (visual_y == (lock_band_top + lock_band_bottom) / 2));
                    if on_border {
                        COLOR_DARK_ACCENT
                    } else {
                        COLOR_AMBER_LOCK
                    }
                } else {
                    COLOR_CYAN_CHROME
                }
            } else if is_highlight_app && visual_y < highlight_band_end {
                COLOR_YELLOW_HIGHLIGHT
            } else if x < sidebar_w {
                COLOR_CYAN_CHROME
            } else {
                let content_y = visual_y - body_top;
                let margin_x = sidebar_w + 6;
                if x >= margin_x
                    && x < w.saturating_sub(8)
                    && (content_y % line_step == line_step / 3
                        || content_y % line_step == line_step / 3 + 1)
                {
                    if is_highlight_app {
                        COLOR_YELLOW_HIGHLIGHT
                    } else {
                        COLOR_CYAN_CHROME
                    }
                } else {
                    COLOR_WHITE_WORKSPACE
                }
            };
            rgb.push(r);
            rgb.push(g);
            rgb.push(b);
        }
    }
    rgb
}

fn encode_rgb_to_bmp24(width: u16, height: u16, rgb: &[u8]) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;

    let row_raw_bytes = w * 3;
    let row_stride = (row_raw_bytes + 3) & !3;
    let row_padding = row_stride - row_raw_bytes;
    let image_size = row_stride * h;
    let file_size = BMP_PIXEL_OFFSET + image_size;

    let mut out = Vec::with_capacity(file_size);
    // 1. BITMAPFILEHEADER (14 bytes)
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(BMP_PIXEL_OFFSET as u32).to_le_bytes());

    // 2. BITMAPINFOHEADER (40 bytes)
    out.extend_from_slice(&(BMP_INFO_HEADER_SIZE as u32).to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes()); // positive = bottom-up
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(image_size as u32).to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    if w == 0 || h == 0 || rgb.len() < w * h * 3 {
        return out;
    }

    // Bottom-up BGR pixel array
    for row_idx in 0..h {
        let visual_y = (h - 1) - row_idx;
        let row_off = visual_y * w * 3;
        for x in 0..w {
            let off = row_off + x * 3;
            out.push(rgb[off + 2]); // B
            out.push(rgb[off + 1]); // G
            out.push(rgb[off]); // R
        }
        for _ in 0..row_padding {
            out.push(0);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_u32_le(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ])
    }

    fn read_i32_le(bytes: &[u8], offset: usize) -> i32 {
        i32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ])
    }

    fn read_u16_le(bytes: &[u8], offset: usize) -> u16 {
        u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
    }

    #[test]
    fn bmp_header_dimensions_and_exact_file_size_are_valid() {
        let bmp = capture_screen_thumbnail(160, 90, "Desktop sạch", false);
        assert_eq!(&bmp[0..2], b"BM");

        let expected_stride = (160 * 3 + 3) & !3;
        let expected_image_size = expected_stride * 90;
        let expected_file_size = 54 + expected_image_size;

        assert_eq!(bmp.len(), expected_file_size);
        assert_eq!(read_u32_le(&bmp, 2) as usize, expected_file_size);
        assert_eq!(read_u32_le(&bmp, 10), 54);
        assert_eq!(read_u32_le(&bmp, 14), 40);
        assert_eq!(read_i32_le(&bmp, 18), 160);
        assert_eq!(read_i32_le(&bmp, 22), 90);
        assert_eq!(read_u16_le(&bmp, 26), 1);
        assert_eq!(read_u16_le(&bmp, 28), 24);
        assert_eq!(read_u32_le(&bmp, 30), 0);
        assert_eq!(read_u32_le(&bmp, 34) as usize, expected_image_size);
    }

    #[test]
    fn bmp_scanline_padding_aligns_non_multiple_of_four_widths() {
        let bmp = capture_screen_thumbnail(101, 55, "winword.exe", false);
        assert_eq!(&bmp[0..2], b"BM");
        let expected_stride = 304usize;
        let expected_file_size = 54 + expected_stride * 55;
        assert_eq!(bmp.len(), expected_file_size);
        assert_eq!(read_u32_le(&bmp, 2) as usize, expected_file_size);
        assert_eq!(read_i32_le(&bmp, 18), 101);
        assert_eq!(read_i32_le(&bmp, 22), 55);
        assert_eq!(bmp[54 + 303], 0);
    }

    #[test]
    fn locked_unlocked_and_highlight_apps_produce_distinct_bmp_bytes() {
        let unlocked =
            encode_rgb_to_bmp24(160, 90, &render_state_rgb(160, 90, "winword.exe", false));
        let locked = encode_rgb_to_bmp24(160, 90, &render_state_rgb(160, 90, "winword.exe", true));
        let scratch =
            encode_rgb_to_bmp24(160, 90, &render_state_rgb(160, 90, "Scratch 3.exe", false));
        let exam =
            encode_rgb_to_bmp24(160, 90, &render_state_rgb(160, 90, "ExamClient.exe", false));

        assert!(
            unlocked != locked,
            "unlocked and locked synthetic BMPs must differ"
        );
        assert!(
            unlocked != scratch,
            "unlocked and scratch synthetic BMPs must differ"
        );
        assert!(
            unlocked != exam,
            "unlocked and exam synthetic BMPs must differ"
        );
        assert!(
            locked != scratch,
            "locked and scratch synthetic BMPs must differ"
        );

        // Also cover the public capture path (real Windows GDI when !locked vs locked overlay).
        let live_unlocked = capture_screen_thumbnail(160, 90, "winword.exe", false);
        let live_locked = capture_screen_thumbnail(160, 90, "winword.exe", true);
        assert!(
            live_unlocked != live_locked,
            "capture_screen_thumbnail unlocked and locked frames must differ"
        );

        let has_amber = locked[54..]
            .chunks_exact(3)
            .any(|px| px == [0x66, 0xB6, 0xFD]);
        assert!(
            has_amber,
            "Locked thumbnail must contain #fdb666 amber band"
        );

        let has_yellow = scratch[54..]
            .chunks_exact(3)
            .any(|px| px == [0x67, 0xD4, 0xFF]);
        assert!(
            has_yellow,
            "Scratch thumbnail must contain #ffd467 yellow highlight"
        );
    }

    #[test]
    fn thumbnail_quality_floor_only_applies_to_small_frames() {
        // Preset thumbnail mặc định 320x180 q60 -> q74 (hover đỡ mờ).
        assert_eq!(effective_jpeg_quality(320, 180, 60), 74);
        assert_eq!(effective_jpeg_quality(480, 270, 70), 74);
        // Đã cao hơn sàn thì giữ nguyên; khung HD/chiếu không tự nâng.
        assert_eq!(effective_jpeg_quality(320, 180, 85), 85);
        assert_eq!(effective_jpeg_quality(1280, 720, 62), 62);
        assert_eq!(effective_jpeg_quality(1280, 720, 72), 72);
    }

    #[test]
    fn jpeg_capture_produces_compact_valid_jfif() {
        let jpg_thumb = capture_screen_jpeg(320, 180, "WINWORD.EXE", false, 60);
        let bmp_thumb = capture_screen_thumbnail(320, 180, "WINWORD.EXE", false);
        assert_eq!(&jpg_thumb[..2], &[0xFF, 0xD8]);
        assert_eq!(&jpg_thumb[jpg_thumb.len() - 2..], &[0xFF, 0xD9]);
        assert!(jpg_thumb.len() < bmp_thumb.len() / 3);
    }
}
