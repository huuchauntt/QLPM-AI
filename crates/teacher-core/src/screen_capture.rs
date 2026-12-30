//! Teacher multi-monitor screen capture for QLPM-AI v1.2 Broadcast:
//! JPEG (Slide/Video + dự phòng) và BGRA thô cho bộ mã hóa H.264
//! (`qlpm_common::h264`, Media Foundation trên Windows).
//! Zero external dependencies (pure Rust `std` + Win32 GDI FFI on Windows).

use qlpm_common::jpeg::encode_bgra_to_jpeg_into;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    pub index: usize,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub primary: bool,
}

pub fn compute_scaled_even_dims(src_w: i32, src_h: i32, max_w: u16, max_h: u16) -> (u16, u16) {
    let sw = src_w.max(64) as f64;
    let sh = src_h.max(64) as f64;
    let mw = max_w.max(64) as f64;
    let mh = max_h.max(64) as f64;
    let scale = (mw / sw).min(mh / sh).min(1.0);
    let mut dw = (sw * scale).round() as u16;
    let mut dh = (sh * scale).round() as u16;
    dw = (dw & !1).max(64).min(max_w.max(64));
    dh = (dh & !1).max(64).min(max_h.max(64));
    (dw, dh)
}

#[cfg(windows)]
mod win_gdi {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    type HWND = *mut c_void;
    type HDC = *mut c_void;
    type HMONITOR = *mut c_void;
    type HBITMAP = *mut c_void;
    type HGDIOBJ = *mut c_void;

    const SM_CXSCREEN: i32 = 0;
    const SM_CYSCREEN: i32 = 1;
    const HALFTONE: i32 = 4;
    const SRCCOPY: u32 = 0x00CC_0020;
    const DIB_RGB_COLORS: u32 = 0;
    const BI_RGB: u32 = 0;
    const MONITORINFOF_PRIMARY: u32 = 1;

    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct MonitorInfoWin {
        cb_size: u32,
        rc_monitor: Rect,
        rc_work: Rect,
        dw_flags: u32,
    }

    #[repr(C)]
    #[allow(dead_code)]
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
    #[allow(dead_code)]
    struct BitmapInfo {
        bmi_header: BitmapInfoHeader,
        bmi_colors: [u32; 1],
    }

    #[link(name = "user32")]
    extern "system" {
        fn EnumDisplayMonitors(
            hdc: HDC,
            lprc_clip: *const Rect,
            lpfn_enum: extern "system" fn(HMONITOR, HDC, *mut Rect, isize) -> i32,
            dw_data: isize,
        ) -> i32;
        fn GetMonitorInfoW(hmonitor: HMONITOR, lpmi: *mut MonitorInfoWin) -> i32;
        fn GetDC(hwnd: HWND) -> HDC;
        fn ReleaseDC(hwnd: HWND, hdc: HDC) -> i32;
        fn GetSystemMetrics(idx: i32) -> i32;
        fn GetCursorPos(pt: *mut Point) -> i32;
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

    extern "system" fn enum_monitor_cb(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut Rect,
        lparam: isize,
    ) -> i32 {
        unsafe {
            let list = &mut *(lparam as *mut Vec<MonitorInfo>);
            let mut info = MonitorInfoWin {
                cb_size: std::mem::size_of::<MonitorInfoWin>() as u32,
                rc_monitor: Rect {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                rc_work: Rect {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                },
                dw_flags: 0,
            };
            if GetMonitorInfoW(hmon, &mut info) != 0 {
                let w = info.rc_monitor.right - info.rc_monitor.left;
                let h = info.rc_monitor.bottom - info.rc_monitor.top;
                if w > 0 && h > 0 {
                    let primary = (info.dw_flags & MONITORINFOF_PRIMARY) != 0;
                    list.push(MonitorInfo {
                        index: 0,
                        name: String::new(),
                        x: info.rc_monitor.left,
                        y: info.rc_monitor.top,
                        width: w,
                        height: h,
                        primary,
                    });
                }
            }
            1
        }
    }

    pub fn enumerate_monitors() -> Vec<MonitorInfo> {
        let mut monitors: Vec<MonitorInfo> = Vec::new();
        unsafe {
            EnumDisplayMonitors(
                null_mut(),
                null(),
                enum_monitor_cb,
                (&mut monitors as *mut Vec<MonitorInfo>) as isize,
            );
            if monitors.is_empty() {
                let w = GetSystemMetrics(SM_CXSCREEN).max(1280);
                let h = GetSystemMetrics(SM_CYSCREEN).max(720);
                monitors.push(MonitorInfo {
                    index: 0,
                    name: String::new(),
                    x: 0,
                    y: 0,
                    width: w,
                    height: h,
                    primary: true,
                });
            }
        }
        monitors.sort_by_key(|m| (!m.primary, m.x, m.y));
        for (i, m) in monitors.iter_mut().enumerate() {
            m.index = i;
            m.name = if m.primary {
                format!("Màn hình {} (Chính) · {}×{}", i + 1, m.width, m.height)
            } else {
                format!("Màn hình {} · {}×{}", i + 1, m.width, m.height)
            };
        }
        monitors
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

    pub struct DibCache {
        mem_dc: HDC,
        bmp: HBITMAP,
        old_obj: HGDIOBJ,
        bits_ptr: *mut u8,
        width: u16,
        height: u16,
        bgra_copy: Vec<u8>,
        jpeg_buf: Vec<u8>,
    }

    unsafe impl Send for DibCache {}

    impl DibCache {
        pub fn new() -> Self {
            Self {
                mem_dc: null_mut(),
                bmp: null_mut(),
                old_obj: null_mut(),
                bits_ptr: null_mut(),
                width: 0,
                height: 0,
                bgra_copy: Vec::new(),
                jpeg_buf: Vec::new(),
            }
        }

        fn release(&mut self) {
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

        fn ensure_size(&mut self, screen_dc: HDC, w: u16, h: u16) -> bool {
            if !self.mem_dc.is_null()
                && !self.bmp.is_null()
                && !self.bits_ptr.is_null()
                && self.width == w
                && self.height == h
            {
                return true;
            }
            self.release();
            unsafe {
                let mem_dc = CreateCompatibleDC(screen_dc);
                if mem_dc.is_null() {
                    return false;
                }
                let bmi = BitmapInfo {
                    bmi_header: BitmapInfoHeader {
                        bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                        bi_width: w as i32,
                        bi_height: -(h as i32), // top-down BGRA
                        bi_planes: 1,
                        bi_bit_count: 32,
                        bi_compression: BI_RGB,
                        bi_size_image: 0,
                        bi_x_pels_per_meter: 0,
                        bi_y_pels_per_meter: 0,
                        bi_clr_used: 0,
                        bi_clr_important: 0,
                    },
                    bmi_colors: [0],
                };
                let mut bits: *mut c_void = null_mut();
                let bmp = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
                if bmp.is_null() || bits.is_null() {
                    if !bmp.is_null() {
                        DeleteObject(bmp);
                    }
                    DeleteDC(mem_dc);
                    return false;
                }
                let old_obj = SelectObject(mem_dc, bmp);
                self.mem_dc = mem_dc;
                self.bmp = bmp;
                self.old_obj = old_obj;
                self.bits_ptr = bits as *mut u8;
                self.width = w;
                self.height = h;
                true
            }
        }

        pub fn capture_jpeg(
            &mut self,
            mon: &MonitorInfo,
            max_w: u16,
            max_h: u16,
            quality: u8,
        ) -> Result<(u16, u16, Vec<u8>), String> {
            let (dst_w, dst_h) = self.capture_bgra(mon, max_w, max_h)?;
            encode_bgra_to_jpeg_into(dst_w, dst_h, &self.bgra_copy, quality, &mut self.jpeg_buf);
            if self.jpeg_buf.is_empty() {
                return Err("Nén JPEG màn hình giáo viên thất bại.".to_string());
            }
            Ok((dst_w, dst_h, self.jpeg_buf.clone()))
        }

        /// Chụp BGRA top-down vào `self.bgra_copy` (dùng cho H.264 và
        /// JPEG dự phòng từ cùng một lần chụp, không chụp hai lần).
        pub fn capture_bgra(
            &mut self,
            mon: &MonitorInfo,
            max_w: u16,
            max_h: u16,
        ) -> Result<(u16, u16), String> {
            let (dst_w, dst_h) = compute_scaled_even_dims(mon.width, mon.height, max_w, max_h);
            unsafe {
                let screen_dc = GetDC(null_mut());
                if screen_dc.is_null() {
                    return Err("Không lấy được DC màn hình giáo viên.".to_string());
                }
                let _guard = ScreenDcGuard(screen_dc);
                if !self.ensure_size(screen_dc, dst_w, dst_h) {
                    return Err("Không tạo được bộ đệm GDI chụp màn hình.".to_string());
                }
                SetStretchBltMode(self.mem_dc, HALFTONE);
                SetBrushOrgEx(self.mem_dc, 0, 0, null_mut());
                let ok = StretchBlt(
                    self.mem_dc,
                    0,
                    0,
                    dst_w as i32,
                    dst_h as i32,
                    screen_dc,
                    mon.x,
                    mon.y,
                    mon.width,
                    mon.height,
                    SRCCOPY,
                );
                if ok == 0 {
                    return Err("StretchBlt màn hình giáo viên thất bại.".to_string());
                }
                GdiFlush();

                let total_bytes = dst_w as usize * dst_h as usize * 4;
                let src = std::slice::from_raw_parts(self.bits_ptr, total_bytes);
                self.bgra_copy.resize(total_bytes, 0);
                self.bgra_copy.copy_from_slice(src);

                // Overlay a visible yellow-bordered cursor dot when inside this monitor.
                let mut pt = Point { x: 0, y: 0 };
                if GetCursorPos(&mut pt) != 0
                    && pt.x >= mon.x
                    && pt.x < mon.x + mon.width
                    && pt.y >= mon.y
                    && pt.y < mon.y + mon.height
                {
                    let cx = (((pt.x - mon.x) as f64 / mon.width as f64) * dst_w as f64) as i32;
                    let cy = (((pt.y - mon.y) as f64 / mon.height as f64) * dst_h as f64) as i32;
                    for dy in -5i32..=5 {
                        for dx in -5i32..=5 {
                            let d2 = dx * dx + dy * dy;
                            if d2 > 25 {
                                continue;
                            }
                            let px = cx + dx;
                            let py = cy + dy;
                            if px >= 0 && py >= 0 && px < dst_w as i32 && py < dst_h as i32 {
                                let off = (py as usize * dst_w as usize + px as usize) * 4;
                                if d2 <= 9 {
                                    // Dark center
                                    self.bgra_copy[off] = 0x1E;
                                    self.bgra_copy[off + 1] = 0x29;
                                    self.bgra_copy[off + 2] = 0x3B;
                                } else {
                                    // QLPM yellow highlight ring (#ffd467 -> BGR)
                                    self.bgra_copy[off] = 0x67;
                                    self.bgra_copy[off + 1] = 0xD4;
                                    self.bgra_copy[off + 2] = 0xFF;
                                }
                            }
                        }
                    }
                }
            }
            Ok((dst_w, dst_h))
        }

        pub fn bgra(&self) -> &[u8] {
            &self.bgra_copy
        }
    }

    impl Drop for DibCache {
        fn drop(&mut self) {
            self.release();
        }
    }
}

pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    #[cfg(windows)]
    {
        return win_gdi::enumerate_monitors();
    }
    #[cfg(not(windows))]
    {
        vec![MonitorInfo {
            index: 0,
            name: "Màn hình 1 (Chính) · 1280×720".to_string(),
            x: 0,
            y: 0,
            width: 1280,
            height: 720,
            primary: true,
        }]
    }
}

pub struct TeacherScreenCapturer {
    #[cfg(windows)]
    inner: win_gdi::DibCache,
    #[cfg(not(windows))]
    frame_idx: u64,
}

impl Default for TeacherScreenCapturer {
    fn default() -> Self {
        Self::new()
    }
}

impl TeacherScreenCapturer {
    pub fn new() -> Self {
        Self {
            #[cfg(windows)]
            inner: win_gdi::DibCache::new(),
            #[cfg(not(windows))]
            frame_idx: 0,
        }
    }

    /// Chụp một khung BGRA top-down (kích thước chẵn, tối đa
    /// `max_w`x`max_h`) cho bộ mã hóa H.264; cùng khung này nén JPEG
    /// dự phòng bằng `qlpm_common::jpeg::encode_bgra_to_jpeg_into`.
    pub fn capture_monitor_bgra(
        &mut self,
        monitor_index: usize,
        max_w: u16,
        max_h: u16,
    ) -> Result<(u16, u16, Vec<u8>), String> {
        let monitors = enumerate_monitors();
        let mon = monitors
            .get(monitor_index)
            .or_else(|| monitors.first())
            .ok_or_else(|| "Không tìm thấy màn hình nào.".to_string())?;
        #[cfg(windows)]
        {
            let (w, h) = self.inner.capture_bgra(mon, max_w, max_h)?;
            return Ok((w, h, self.inner.bgra().to_vec()));
        }
        #[cfg(not(windows))]
        {
            let (dst_w, dst_h) = compute_scaled_even_dims(mon.width, mon.height, max_w, max_h);
            Ok((dst_w, dst_h, self.synthetic_bgra(dst_w, dst_h)))
        }
    }

    #[cfg(not(windows))]
    fn synthetic_bgra(&mut self, dst_w: u16, dst_h: u16) -> Vec<u8> {
        let w = dst_w as usize;
        let h = dst_h as usize;
        let mut bgra = vec![0u8; w * h * 4];
        let bar_x = ((self.frame_idx * 12) as usize) % w.max(1);
        self.frame_idx = self.frame_idx.wrapping_add(1);
        for y in 0..h {
            for x in 0..w {
                let off = (y * w + x) * 4;
                if y < (h / 12).max(16) {
                    bgra[off] = 0x94;
                    bgra[off + 1] = 0x7A;
                    bgra[off + 2] = 0x15;
                } else if x >= bar_x && x < bar_x + 24 {
                    bgra[off] = 0x67;
                    bgra[off + 1] = 0xD4;
                    bgra[off + 2] = 0xFF;
                } else {
                    bgra[off] = 0xF9;
                    bgra[off + 1] = 0xF7;
                    bgra[off + 2] = 0xF3;
                }
                bgra[off + 3] = 255;
            }
        }
        bgra
    }

    pub fn capture_monitor_jpeg(
        &mut self,
        monitor_index: usize,
        max_w: u16,
        max_h: u16,
        quality: u8,
    ) -> Result<(u16, u16, Vec<u8>), String> {
        let monitors = enumerate_monitors();
        let mon = monitors
            .get(monitor_index)
            .or_else(|| monitors.first())
            .ok_or_else(|| "Không tìm thấy màn hình nào.".to_string())?;
        #[cfg(windows)]
        {
            return self.inner.capture_jpeg(mon, max_w, max_h, quality);
        }
        #[cfg(not(windows))]
        {
            let (dst_w, dst_h) = compute_scaled_even_dims(mon.width, mon.height, max_w, max_h);
            let bgra = self.synthetic_bgra(dst_w, dst_h);
            let mut jpeg = Vec::new();
            encode_bgra_to_jpeg_into(dst_w, dst_h, &bgra, quality, &mut jpeg);
            Ok((dst_w, dst_h, jpeg))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qlpm_common::jpeg::decode_jpeg_to_bgra;

    #[test]
    fn enumerate_and_capture_produces_decodable_jpeg() {
        let mons = enumerate_monitors();
        assert!(!mons.is_empty());
        assert_eq!(mons[0].index, 0);
        let mut cap = TeacherScreenCapturer::new();
        let (w, h, jpeg) = cap.capture_monitor_jpeg(0, 320, 180, 65).unwrap();
        assert_eq!(w % 2, 0);
        assert_eq!(h % 2, 0);
        assert!(!jpeg.is_empty());
        let decoded = decode_jpeg_to_bgra(&jpeg).unwrap();
        assert_eq!(decoded.width, w);
        assert_eq!(decoded.height, h);
    }

    #[test]
    fn capture_bgra_has_even_dims_and_full_buffer() {
        let mut cap = TeacherScreenCapturer::new();
        let (w, h, bgra) = cap.capture_monitor_bgra(0, 1280, 720).unwrap();
        assert_eq!(w % 2, 0);
        assert_eq!(h % 2, 0);
        assert_eq!(bgra.len(), usize::from(w) * usize::from(h) * 4);
    }
}
