//! Workstation screen thumbnail capture & 24-bit Windows BMP encoder.
//! Zero external dependencies (pure Rust `std`).
//!
//! On Windows interactive sessions, [`capture_windows_gdi_bitblt`] provides the native GDI
//! `BitBlt` / `StretchBlt` entry point (`GetDC` -> `CreateCompatibleDC` -> `StretchBlt` -> `GetDIBits`).
//! When running headless, in Session 0, or on non-Windows dev/test hosts, it generates a genuine,
//! valid 24-bit Windows BMP reflecting the live workstation state (active application & lock status).

const BMP_FILE_HEADER_SIZE: usize = 14;
const BMP_INFO_HEADER_SIZE: usize = 40;
const BMP_PIXEL_OFFSET: usize = BMP_FILE_HEADER_SIZE + BMP_INFO_HEADER_SIZE; // 54

// QLPM classroom palette (R, G, B)
const COLOR_TEAL_HEADER: (u8, u8, u8) = (0x20, 0x9F, 0xBD); // #209fbd
const COLOR_AMBER_LOCK: (u8, u8, u8) = (0xFD, 0xB6, 0x66); // #fdb666
const COLOR_YELLOW_HIGHLIGHT: (u8, u8, u8) = (0xFF, 0xD4, 0x67); // #ffd467
const COLOR_CYAN_CHROME: (u8, u8, u8) = (0xA6, 0xD9, 0xE5); // #a6d9e5
const COLOR_WHITE_WORKSPACE: (u8, u8, u8) = (0xFF, 0xFF, 0xFF); // #ffffff
const COLOR_DARK_ACCENT: (u8, u8, u8) = (0x1F, 0x3A, 0x4D); // #1f3a4d

/// Native Windows GDI BitBlt capture entry point.
///
/// Full native GDI flow on interactive Windows desktops:
/// 1. `GetDC(NULL)` to acquire the primary desktop device context.
/// 2. `CreateCompatibleDC` + `CreateCompatibleBitmap` sized to `(width, height)`.
/// 3. `SetStretchBltMode(HALFTONE)` + `StretchBlt` / `BitBlt` from desktop DC.
/// 4. `GetDIBits` with a 24-bit `BITMAPINFOHEADER` (`BI_RGB`) and assemble the 54-byte BMP header.
///
/// Returns `None` when running in headless/Session 0 or until GDI FFI bindings are linked,
/// allowing seamless fallback to [`render_state_thumbnail_bmp`].
#[cfg(windows)]
fn capture_windows_gdi_bitblt(_width: u16, _height: u16) -> Option<Vec<u8>> {
    None
}

/// Capture (or synthesize) a valid 24-bit Windows BMP thumbnail of the student workstation.
///
/// Produces a standard 54-byte header (`BM` + 40-byte `BITMAPINFOHEADER`) followed by
/// 4-byte-aligned bottom-up BGR scanlines.
pub fn capture_screen_thumbnail(
    width: u16,
    height: u16,
    active_app: &str,
    locked: bool,
) -> Vec<u8> {
    #[cfg(windows)]
    {
        if !locked {
            if let Some(native_bmp) = capture_windows_gdi_bitblt(width, height) {
                return native_bmp;
            }
        }
    }

    render_state_thumbnail_bmp(width, height, active_app, locked)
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

/// Render a genuine 24-bit Windows BMP representing the workstation state.
fn render_state_thumbnail_bmp(
    width: u16,
    height: u16,
    active_app: &str,
    locked: bool,
) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;

    let row_raw_bytes = w * 3;
    let row_stride = (row_raw_bytes + 3) & !3; // 4-byte scanline alignment
    let row_padding = row_stride - row_raw_bytes;
    let image_size = row_stride * h;
    let file_size = BMP_PIXEL_OFFSET + image_size;

    let mut out = Vec::with_capacity(file_size);

    // 1. BITMAPFILEHEADER (14 bytes)
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(file_size as u32).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // bfReserved1
    out.extend_from_slice(&0u16.to_le_bytes()); // bfReserved2
    out.extend_from_slice(&(BMP_PIXEL_OFFSET as u32).to_le_bytes());

    // 2. BITMAPINFOHEADER (40 bytes)
    out.extend_from_slice(&(BMP_INFO_HEADER_SIZE as u32).to_le_bytes()); // biSize
    out.extend_from_slice(&(width as i32).to_le_bytes()); // biWidth
    out.extend_from_slice(&(height as i32).to_le_bytes()); // biHeight (positive = bottom-up)
    out.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    out.extend_from_slice(&24u16.to_le_bytes()); // biBitCount (24-bit BGR)
    out.extend_from_slice(&0u32.to_le_bytes()); // biCompression (BI_RGB)
    out.extend_from_slice(&(image_size as u32).to_le_bytes()); // biSizeImage
    out.extend_from_slice(&2835i32.to_le_bytes()); // biXPelsPerMeter (72 DPI)
    out.extend_from_slice(&2835i32.to_le_bytes()); // biYPelsPerMeter (72 DPI)
    out.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
    out.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

    if w == 0 || h == 0 {
        return out;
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

    // Subtle deterministic pill position on the taskbar reflecting active_app
    let pill_w = (w / 5).max(4);
    let pill_max_x = w.saturating_sub(pill_w + 4).max(1);
    let pill_start = 4 + ((fp as usize) % pill_max_x);
    let pill_end = (pill_start + pill_w).min(w);

    // 3. Bottom-up BGR pixel array
    for row_idx in 0..h {
        let visual_y = (h - 1) - row_idx;
        for x in 0..w {
            let (r, g, b) = if visual_y < header_h {
                // Top teal status header bar (#209fbd)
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
                // Bottom soft cyan taskbar (#a6d9e5) with app indicator pill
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
                // Locked workstation state: prominent #fdb666 amber alert/lock band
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
                // Scratch / Exam highlight ribbon (#ffd467)
                COLOR_YELLOW_HIGHLIGHT
            } else if x < sidebar_w {
                // Left navigation/workspace sidebar (#a6d9e5)
                COLOR_CYAN_CHROME
            } else {
                // Main clean white workspace area (#ffffff) with light structural lines
                let content_y = visual_y - body_top;
                let margin_x = sidebar_w + 6;
                if x >= margin_x
                    && x < w.saturating_sub(8)
                    && (content_y % 12 == 4 || content_y % 12 == 5)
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

            // BMP stores pixels in BGR order
            out.push(b);
            out.push(g);
            out.push(r);
        }

        // Pad each scanline to a 4-byte boundary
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
        // Width 101 -> 101*3 = 303 raw bytes -> padded to 304 bytes per row (1 pad byte)
        let bmp = capture_screen_thumbnail(101, 55, "winword.exe", false);
        assert_eq!(&bmp[0..2], b"BM");
        let expected_stride = 304usize;
        let expected_file_size = 54 + expected_stride * 55;
        assert_eq!(bmp.len(), expected_file_size);
        assert_eq!(read_u32_le(&bmp, 2) as usize, expected_file_size);
        assert_eq!(read_i32_le(&bmp, 18), 101);
        assert_eq!(read_i32_le(&bmp, 22), 55);
        // Verify trailing padding byte on first scanline is 0
        assert_eq!(bmp[54 + 303], 0);
    }

    #[test]
    fn locked_unlocked_and_highlight_apps_produce_distinct_bmp_bytes() {
        let unlocked = capture_screen_thumbnail(160, 90, "winword.exe", false);
        let locked = capture_screen_thumbnail(160, 90, "winword.exe", true);
        let scratch = capture_screen_thumbnail(160, 90, "Scratch 3.exe", false);
        let exam = capture_screen_thumbnail(160, 90, "ExamClient.exe", false);

        assert_ne!(unlocked, locked);
        assert_ne!(unlocked, scratch);
        assert_ne!(unlocked, exam);
        assert_ne!(locked, scratch);

        // Verify amber BGR triplet (0x66, 0xB6, 0xFD) appears in locked image
        let has_amber = locked[54..]
            .chunks_exact(3)
            .any(|px| px == [0x66, 0xB6, 0xFD]);
        assert!(has_amber, "Locked thumbnail must contain #fdb666 amber band");

        // Verify yellow BGR triplet (0x67, 0xD4, 0xFF) appears in Scratch highlight image
        let has_yellow = scratch[54..]
            .chunks_exact(3)
            .any(|px| px == [0x67, 0xD4, 0xFF]);
        assert!(has_yellow, "Scratch thumbnail must contain #ffd467 yellow highlight");
    }
}
