//! Workstation screen capture & encoders (JPEG for live 30–50 PC streaming + 24-bit BMP compatibility).
//! Zero external dependencies (pure Rust `std` + Win32 GDI FFI on Windows).
//!
//! On Windows interactive sessions, [`capture_windows_gdi_rgb`] captures the real virtual desktop
//! via `GetDC` -> `CreateCompatibleDC` -> `SetStretchBltMode(HALFTONE)` -> `StretchBlt` -> `GetDIBits`.
//! When running headless, in Session 0, or on non-Windows dev/test hosts, it falls back cleanly
//! to [`render_state_rgb`] reflecting the live workstation state (active app & lock status).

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

/// Native Windows GDI BitBlt/StretchBlt desktop capture returning top-down 24-bit RGB bytes.
#[cfg(windows)]
fn capture_windows_gdi_rgb(width: u16, height: u16) -> Option<Vec<u8>> {
    use std::ffi::c_void;
    use std::ptr::null_mut;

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
        fn CreateCompatibleBitmap(hdc: HDC, cx: i32, cy: i32) -> HBITMAP;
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
        fn GetDIBits(
            hdc: HDC,
            hbm: HBITMAP,
            start: u32,
            lines: u32,
            lpv_bits: *mut c_void,
            lpbmi: *mut BitmapInfo,
            usage: u32,
        ) -> i32;
    }

    if width == 0 || height == 0 {
        return None;
    }

    struct GdiGuard {
        screen_dc: HDC,
        mem_dc: HDC,
        bmp: HBITMAP,
        old_obj: HGDIOBJ,
    }

    impl Drop for GdiGuard {
        fn drop(&mut self) {
            unsafe {
                if !self.mem_dc.is_null() && !self.old_obj.is_null() {
                    SelectObject(self.mem_dc, self.old_obj);
                }
                if !self.bmp.is_null() {
                    DeleteObject(self.bmp);
                }
                if !self.mem_dc.is_null() {
                    DeleteDC(self.mem_dc);
                }
                if !self.screen_dc.is_null() {
                    ReleaseDC(null_mut(), self.screen_dc);
                }
            }
        }
    }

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
        let mut guard = GdiGuard {
            screen_dc,
            mem_dc: null_mut(),
            bmp: null_mut(),
            old_obj: null_mut(),
        };

        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            return None;
        }
        guard.mem_dc = mem_dc;

        let bmp = CreateCompatibleBitmap(screen_dc, i32::from(width), i32::from(height));
        if bmp.is_null() {
            return None;
        }
        guard.bmp = bmp;

        let old_obj = SelectObject(mem_dc, bmp);
        if old_obj.is_null() {
            return None;
        }
        guard.old_obj = old_obj;

        SetStretchBltMode(mem_dc, HALFTONE);
        SetBrushOrgEx(mem_dc, 0, 0, null_mut());

        let blt_ok = StretchBlt(
            mem_dc,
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
        if blt_ok == 0 {
            return None;
        }

        let pixel_count = (width as usize) * (height as usize);
        let mut bgra = vec![0u8; pixel_count * 4];
        let mut bmi = BitmapInfo {
            bmi_header: BitmapInfoHeader {
                bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                bi_width: i32::from(width),
                bi_height: -(i32::from(height)), // negative = top-down
                bi_planes: 1,
                bi_bit_count: 32,
                bi_compression: BI_RGB,
                bi_size_image: (pixel_count * 4) as u32,
                bi_x_pels_per_meter: 0,
                bi_y_pels_per_meter: 0,
                bi_clr_used: 0,
                bi_clr_important: 0,
            },
            bmi_colors: [0],
        };

        let copied = GetDIBits(
            mem_dc,
            bmp,
            0,
            u32::from(height),
            bgra.as_mut_ptr() as *mut c_void,
            &mut bmi,
            DIB_RGB_COLORS,
        );
        if copied <= 0 {
            return None;
        }

        let mut rgb = Vec::with_capacity(pixel_count * 3);
        for px in bgra.chunks_exact(4) {
            rgb.push(px[2]); // R
            rgb.push(px[1]); // G
            rgb.push(px[0]); // B
        }
        Some(rgb)
    }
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

/// Capture screen and encode as Baseline DCT JPEG (`image/jpeg`).
pub fn capture_screen_jpeg(
    width: u16,
    height: u16,
    active_app: &str,
    locked: bool,
    quality: u8,
) -> Vec<u8> {
    let rgb = capture_screen_rgb(width, height, active_app, locked);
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
    encode_rgb_to_jpeg(width, height, &rgb, quality)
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
            out.push(rgb[off]);     // R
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
        let unlocked = encode_rgb_to_bmp24(160, 90, &render_state_rgb(160, 90, "winword.exe", false));
        let locked = encode_rgb_to_bmp24(160, 90, &render_state_rgb(160, 90, "winword.exe", true));
        let scratch = encode_rgb_to_bmp24(160, 90, &render_state_rgb(160, 90, "Scratch 3.exe", false));
        let exam = encode_rgb_to_bmp24(160, 90, &render_state_rgb(160, 90, "ExamClient.exe", false));

        assert!(unlocked != locked, "unlocked and locked synthetic BMPs must differ");
        assert!(unlocked != scratch, "unlocked and scratch synthetic BMPs must differ");
        assert!(unlocked != exam, "unlocked and exam synthetic BMPs must differ");
        assert!(locked != scratch, "locked and scratch synthetic BMPs must differ");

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
        assert!(has_amber, "Locked thumbnail must contain #fdb666 amber band");

        let has_yellow = scratch[54..]
            .chunks_exact(3)
            .any(|px| px == [0x67, 0xD4, 0xFF]);
        assert!(has_yellow, "Scratch thumbnail must contain #ffd467 yellow highlight");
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
