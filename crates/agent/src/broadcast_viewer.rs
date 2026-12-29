//! Student-side screen broadcast & exhibit viewer (`QLPM-AI v1.2`).
//!
//! Two teacher-selected display modes:
//! - Mode 1 (`BROADCAST_MODE_LOCKED`): fullscreen topmost window with low-level
//!   keyboard + mouse hooks blocking student input; `Ctrl+Alt+Shift+U` opens the
//!   rate-limited teacher password prompt (reusing `ScreenLockController`).
//! - Mode 2 (`BROADCAST_MODE_WINDOW`): resizable window without a close button
//!   (`WM_CLOSE` / `SC_CLOSE` ignored) until the teacher stops broadcasting or
//!   the session disconnects.
//!
//! Pure-Rust JPEG decoding reuses `qlpm_common::jpeg::decode_jpeg_to_bgra_into`
//! with a 1-slot pending mailbox so slow machines drop stale frames instead of
//! accumulating latency.

use qlpm_common::jpeg::decode_jpeg_to_bgra_into;
use qlpm_common::wire::{BROADCAST_MODE_LOCKED, BROADCAST_MODE_WINDOW};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

pub type EmergencyStopCallback = Arc<dyn Fn() + Send + Sync + 'static>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BroadcastSnapshot {
    pub active: bool,
    pub mode: u8,
    pub label: String,
    pub frames_decoded: u64,
    pub frames_dropped: u64,
    pub last_width: u16,
    pub last_height: u16,
}

struct PendingJpeg {
    seq: u64,
    width: u16,
    height: u16,
    jpeg_bytes: Vec<u8>,
}

struct DecodedFrame {
    width: u16,
    height: u16,
    bgra: Vec<u8>,
}

struct ViewerState {
    active: bool,
    mode: u8,
    label: String,
    last_seq: u64,
    frames_decoded: u64,
    frames_dropped: u64,
    last_width: u16,
    last_height: u16,
    on_emergency_stop: Option<EmergencyStopCallback>,
}

struct ViewerInner {
    execute_os_actions: AtomicBool,
    decode_started: AtomicBool,
    state: Mutex<ViewerState>,
    pending: Mutex<Option<PendingJpeg>>,
    pending_cv: Condvar,
    decoded: Mutex<DecodedFrame>,
}

#[derive(Clone)]
pub struct BroadcastViewer {
    inner: Arc<ViewerInner>,
}

impl BroadcastViewer {
    pub fn new(execute_os_actions: bool) -> Self {
        Self {
            inner: Arc::new(ViewerInner {
                execute_os_actions: AtomicBool::new(execute_os_actions),
                decode_started: AtomicBool::new(false),
                state: Mutex::new(ViewerState {
                    active: false,
                    mode: BROADCAST_MODE_LOCKED,
                    label: String::new(),
                    last_seq: 0,
                    frames_decoded: 0,
                    frames_dropped: 0,
                    last_width: 0,
                    last_height: 0,
                    on_emergency_stop: None,
                }),
                pending: Mutex::new(None),
                pending_cv: Condvar::new(),
                decoded: Mutex::new(DecodedFrame {
                    width: 0,
                    height: 0,
                    bgra: Vec::new(),
                }),
            }),
        }
    }

    pub fn configure(&self, execute_os_actions: bool) {
        self.inner
            .execute_os_actions
            .store(execute_os_actions, Ordering::SeqCst);
    }

    pub fn start(
        &self,
        mode: u8,
        label: &str,
        fps: u8,
        on_emergency_stop: Option<EmergencyStopCallback>,
    ) -> Result<(), String> {
        let _ = fps.clamp(1, 30);
        if mode != BROADCAST_MODE_LOCKED && mode != BROADCAST_MODE_WINDOW {
            return Err(format!("Chế độ chiếu không hợp lệ: {mode}"));
        }
        let clean_label: String = label.trim().chars().take(120).collect();
        let display_label = if clean_label.is_empty() {
            "Màn hình giáo viên".to_string()
        } else {
            clean_label
        };

        if mode == BROADCAST_MODE_LOCKED && self.inner.execute_os_actions.load(Ordering::SeqCst) {
            crate::remote_input::release_all_inputs_if_held();
        }

        {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            st.active = true;
            st.mode = mode;
            st.label = display_label;
            st.last_seq = 0;
            st.frames_decoded = 0;
            st.frames_dropped = 0;
            st.last_width = 0;
            st.last_height = 0;
            st.on_emergency_stop = on_emergency_stop;
        }
        {
            let mut pend = self.inner.pending.lock().unwrap_or_else(|e| e.into_inner());
            *pend = None;
        }
        {
            let mut dec = self.inner.decoded.lock().unwrap_or_else(|e| e.into_inner());
            dec.width = 0;
            dec.height = 0;
            dec.bgra.clear();
        }

        if self.inner.execute_os_actions.load(Ordering::SeqCst) {
            self.ensure_decode_thread();
            #[cfg(windows)]
            win32::ensure_ui_and_sync(Arc::clone(&self.inner));
        }
        Ok(())
    }

    pub fn push_frame(&self, seq: u64, width: u16, height: u16, jpeg_bytes: Vec<u8>) {
        if jpeg_bytes.is_empty() || width == 0 || height == 0 {
            return;
        }
        {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            if !st.active || (seq != 0 && seq <= st.last_seq) {
                return;
            }
            st.last_seq = seq;
        }

        if self.inner.execute_os_actions.load(Ordering::SeqCst) {
            self.ensure_decode_thread();
            let mut pend = self.inner.pending.lock().unwrap_or_else(|e| e.into_inner());
            let replaced = pend
                .replace(PendingJpeg {
                    seq,
                    width,
                    height,
                    jpeg_bytes,
                })
                .is_some();
            drop(pend);
            if replaced {
                let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
                st.frames_dropped = st.frames_dropped.saturating_add(1);
            }
            self.inner.pending_cv.notify_one();
        } else {
            // Headless unit test mode: decode deterministically inline.
            let mut scratch = Vec::new();
            Self::decode_and_store(&self.inner, &jpeg_bytes, &mut scratch);
        }
    }

    pub fn stop(&self) {
        // Dừng viewer (BroadcastStop / mất kết nối / khóa màn hình) là
        // dừng cả âm thanh chiếu ngay, kể cả khi giáo viên chưa gửi
        // BroadcastAudioStop riêng.
        crate::broadcast_audio::shared_player().stop();
        let was_active = {
            let mut st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            let prev = st.active;
            st.active = false;
            st.on_emergency_stop = None;
            prev
        };
        {
            let mut pend = self.inner.pending.lock().unwrap_or_else(|e| e.into_inner());
            *pend = None;
        }
        self.inner.pending_cv.notify_all();
        if was_active {
            #[cfg(windows)]
            win32::sync_existing();
        }
    }

    pub fn snapshot(&self) -> BroadcastSnapshot {
        let st = self.inner.state.lock().unwrap_or_else(|e| e.into_inner());
        BroadcastSnapshot {
            active: st.active,
            mode: st.mode,
            label: st.label.clone(),
            frames_decoded: st.frames_decoded,
            frames_dropped: st.frames_dropped,
            last_width: st.last_width,
            last_height: st.last_height,
        }
    }

    fn ensure_decode_thread(&self) {
        if self
            .inner
            .decode_started
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let inner = Arc::clone(&self.inner);
        let spawned = std::thread::Builder::new()
            .name("qlpm-broadcast-decode".to_string())
            .spawn(move || {
                let mut scratch = Vec::new();
                loop {
                    let frame = {
                        let mut guard = inner.pending.lock().unwrap_or_else(|e| e.into_inner());
                        while guard.is_none() {
                            guard = inner
                                .pending_cv
                                .wait(guard)
                                .unwrap_or_else(|e| e.into_inner());
                        }
                        guard.take()
                    };
                    if let Some(pending) = frame {
                        let still_active = inner
                            .state
                            .lock()
                            .map(|s| s.active)
                            .unwrap_or(false);
                        if !still_active {
                            continue;
                        }
                        let _ = (pending.seq, pending.width, pending.height);
                        Self::decode_and_store(&inner, &pending.jpeg_bytes, &mut scratch);
                    }
                }
            });
        if spawned.is_err() {
            self.inner.decode_started.store(false, Ordering::SeqCst);
        }
    }

    fn decode_and_store(inner: &Arc<ViewerInner>, jpeg_bytes: &[u8], scratch: &mut Vec<u8>) {
        let Ok((w, h)) = decode_jpeg_to_bgra_into(jpeg_bytes, scratch) else {
            return;
        };
        {
            let mut dec = inner.decoded.lock().unwrap_or_else(|e| e.into_inner());
            let mut st = inner.state.lock().unwrap_or_else(|e| e.into_inner());
            if !st.active {
                return;
            }
            dec.width = w;
            dec.height = h;
            std::mem::swap(&mut dec.bgra, scratch);
            st.frames_decoded = st.frames_decoded.saturating_add(1);
            st.last_width = w;
            st.last_height = h;
        }
        #[cfg(windows)]
        win32::notify_new_frame();
    }
}

pub fn shared_viewer() -> Arc<BroadcastViewer> {
    static VIEWER: OnceLock<Arc<BroadcastViewer>> = OnceLock::new();
    Arc::clone(VIEWER.get_or_init(|| Arc::new(BroadcastViewer::new(false))))
}

#[cfg(windows)]
#[allow(clashing_extern_declarations)]
mod win32 {
    use super::*;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::AtomicIsize;

    type HWND = *mut c_void;
    type HDC = *mut c_void;
    type HINSTANCE = *mut c_void;
    type HHOOK = *mut c_void;
    type HBRUSH = *mut c_void;
    type HFONT = *mut c_void;
    type HGDIOBJ = *mut c_void;
    type LPARAM = isize;
    type WPARAM = usize;
    type LRESULT = isize;

    const WM_DESTROY: u32 = 0x0002;
    const WM_CLOSE: u32 = 0x0010;
    const WM_PAINT: u32 = 0x000F;
    const WM_ERASEBKGND: u32 = 0x0014;
    const WM_COMMAND: u32 = 0x0111;
    const WM_SYSCOMMAND: u32 = 0x0112;
    const WM_KEYDOWN: u32 = 0x0100;
    const WM_KEYUP: u32 = 0x0101;
    const WM_SYSKEYDOWN: u32 = 0x0104;
    const WM_SYSKEYUP: u32 = 0x0105;
    const WM_APP_SYNC: u32 = 0x8001;
    const WM_APP_NEW_FRAME: u32 = 0x8002;
    const WM_APP_EMERGENCY: u32 = 0x8003;
    const WM_APP_UNLOCK_RESULT: u32 = 0x8004;

    const SC_CLOSE: usize = 0xF060;
    const WH_KEYBOARD_LL: i32 = 13;
    const WH_MOUSE_LL: i32 = 14;
    const LLKHF_ALTDOWN: u32 = 0x20;
    const VK_SHIFT: i32 = 0x10;
    const VK_CONTROL: i32 = 0x11;
    const VK_MENU: i32 = 0x12;
    const VK_LSHIFT: u32 = 0xA0;
    const VK_RSHIFT: u32 = 0xA1;
    const VK_LCONTROL: u32 = 0xA2;
    const VK_RCONTROL: u32 = 0xA3;
    const VK_LMENU: u32 = 0xA4;
    const VK_RMENU: u32 = 0xA5;
    const VK_U: u32 = 0x55;

    const WS_POPUP: u32 = 0x8000_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const WS_OVERLAPPED: u32 = 0x0000_0000;
    const WS_CAPTION: u32 = 0x00C0_0000;
    const WS_THICKFRAME: u32 = 0x0004_0000;
    const WS_MINIMIZEBOX: u32 = 0x0002_0000;
    const WS_MAXIMIZEBOX: u32 = 0x0001_0000;
    const WS_CHILD: u32 = 0x4000_0000;
    const WS_BORDER: u32 = 0x0080_0000;
    const WS_TABSTOP: u32 = 0x0001_0000;
    const ES_PASSWORD: u32 = 0x0020;
    const ES_AUTOHSCROLL: u32 = 0x0080;
    const BS_DEFPUSHBUTTON: u32 = 0x0001;

    const WS_EX_TOPMOST: u32 = 0x0000_0008;
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
    const WS_EX_DLGMODALFRAME: u32 = 0x0000_0001;

    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    const HWND_TOPMOST: HWND = -1isize as HWND;
    const HWND_NOTOPMOST: HWND = -2isize as HWND;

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
    const TRANSPARENT: i32 = 1;
    const DT_VCENTER: u32 = 0x0004;
    const DT_SINGLELINE: u32 = 0x0020;
    const DT_END_ELLIPSIS: u32 = 0x8000;
    const DT_LEFT: u32 = 0x0000;

    const GWL_STYLE: i32 = -16;
    const GWL_EXSTYLE: i32 = -20;

    const ID_EDIT_PWD: isize = 2001;
    const ID_BTN_OK: isize = 2002;
    const ID_BTN_CANCEL: isize = 2003;
    const ID_LABEL_STATUS: isize = 2004;

    #[repr(C)]
    #[allow(dead_code)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct Msg {
        hwnd: HWND,
        message: u32,
        w_param: WPARAM,
        l_param: LPARAM,
        time: u32,
        pt: Point,
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct WndClassW {
        style: u32,
        lpfn_wnd_proc: extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: HINSTANCE,
        h_icon: *mut c_void,
        h_cursor: *mut c_void,
        hbr_background: HBRUSH,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct PaintStruct {
        hdc: HDC,
        f_erase: i32,
        rc_paint: Rect,
        f_restore: i32,
        f_inc_update: i32,
        rgb_reserved: [u8; 32],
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

    #[repr(C)]
    #[allow(dead_code)]
    struct KbdLlHookStruct {
        vk_code: u32,
        scan_code: u32,
        flags: u32,
        time: u32,
        dw_extra_info: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> HINSTANCE;
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(wc: *const WndClassW) -> u16;
        fn CreateWindowExW(
            ex_style: u32,
            class_name: *const u16,
            window_name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: HWND,
            menu: *mut c_void,
            inst: HINSTANCE,
            param: *mut c_void,
        ) -> HWND;
        fn DefWindowProcW(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT;
        fn GetMessageW(msg: *mut Msg, hwnd: HWND, min: u32, max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn IsDialogMessageW(dlg: HWND, msg: *mut Msg) -> i32;
        fn PostMessageW(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> i32;
        fn ShowWindow(hwnd: HWND, cmd: i32) -> i32;
        fn DestroyWindow(hwnd: HWND) -> i32;
        fn SetWindowTextW(hwnd: HWND, text: *const u16) -> i32;
        fn GetWindowTextW(hwnd: HWND, buf: *mut u16, max: i32) -> i32;
        fn GetDlgItem(dlg: HWND, id: i32) -> HWND;
        fn EnableWindow(hwnd: HWND, enable: i32) -> i32;
        fn SetFocus(hwnd: HWND) -> HWND;
        fn SetForegroundWindow(hwnd: HWND) -> i32;
        fn SetWindowPos(hwnd: HWND, after: HWND, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
        fn SetWindowLongW(hwnd: HWND, idx: i32, val: i32) -> i32;
        fn GetClientRect(hwnd: HWND, rect: *mut Rect) -> i32;
        fn InvalidateRect(hwnd: HWND, rect: *const Rect, erase: i32) -> i32;
        fn BeginPaint(hwnd: HWND, ps: *mut PaintStruct) -> HDC;
        fn EndPaint(hwnd: HWND, ps: *const PaintStruct) -> i32;
        fn FillRect(hdc: HDC, rc: *const Rect, brush: HBRUSH) -> i32;
        fn DrawTextW(hdc: HDC, text: *const u16, count: i32, rc: *mut Rect, fmt: u32) -> i32;
        fn GetSystemMetrics(idx: i32) -> i32;
        fn GetAsyncKeyState(vk: i32) -> i16;
        fn SetWindowsHookExW(
            id_hook: i32,
            lpfn: extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT,
            hmod: HINSTANCE,
            thread_id: u32,
        ) -> HHOOK;
        fn UnhookWindowsHookEx(hhk: HHOOK) -> i32;
        fn CallNextHookEx(hhk: HHOOK, code: i32, w: WPARAM, l: LPARAM) -> LRESULT;
        fn LoadCursorW(inst: HINSTANCE, name: *const u16) -> *mut c_void;
        fn SendMessageW(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateSolidBrush(color: u32) -> HBRUSH;
        fn DeleteObject(obj: HGDIOBJ) -> i32;
        fn CreateFontW(
            h: i32,
            w: i32,
            esc: i32,
            orient: i32,
            weight: i32,
            italic: u32,
            underline: u32,
            strike: u32,
            charset: u32,
            out_prec: u32,
            clip_prec: u32,
            quality: u32,
            pitch: u32,
            face: *const u16,
        ) -> HFONT;
        fn SelectObject(hdc: HDC, obj: HGDIOBJ) -> HGDIOBJ;
        fn SetBkMode(hdc: HDC, mode: i32) -> i32;
        fn SetTextColor(hdc: HDC, color: u32) -> u32;
        fn SetStretchBltMode(hdc: HDC, mode: i32) -> i32;
        fn SetBrushOrgEx(hdc: HDC, x: i32, y: i32, pt: *mut Point) -> i32;
        fn StretchDIBits(
            hdc: HDC,
            x_dest: i32,
            y_dest: i32,
            dest_w: i32,
            dest_h: i32,
            x_src: i32,
            y_src: i32,
            src_w: i32,
            src_h: i32,
            lp_bits: *const c_void,
            lpbmi: *const BitmapInfo,
            usage: u32,
            rop: u32,
        ) -> i32;
    }

    struct UiGlobals {
        inner: Arc<ViewerInner>,
        prompt_hwnd: isize,
        kbd_hook: isize,
        mouse_hook: isize,
        current_mode: u8,
        verify_in_flight: bool,
        last_verify_ok: bool,
        last_verify_msg: String,
    }

    static UI_STATE: OnceLock<Mutex<UiGlobals>> = OnceLock::new();
    static UI_STARTED: AtomicBool = AtomicBool::new(false);
    static VIEWER_HWND_ATOMIC: AtomicIsize = AtomicIsize::new(0);
    static PROMPT_OPEN_ATOMIC: AtomicBool = AtomicBool::new(false);
    static ALLOW_CLOSE_ATOMIC: AtomicBool = AtomicBool::new(false);
    static MOD_CTRL: AtomicBool = AtomicBool::new(false);
    static MOD_ALT: AtomicBool = AtomicBool::new(false);
    static MOD_SHIFT: AtomicBool = AtomicBool::new(false);
    static VERIFY_OK_ATOMIC: AtomicBool = AtomicBool::new(false);
    static VERIFY_WAIT_SECS: AtomicIsize = AtomicIsize::new(0);

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub(super) fn ensure_ui_and_sync(inner: Arc<ViewerInner>) {
        if UI_STARTED
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            let _ = UI_STATE.set(Mutex::new(UiGlobals {
                inner,
                prompt_hwnd: 0,
                kbd_hook: 0,
                mouse_hook: 0,
                current_mode: 0,
                verify_in_flight: false,
                last_verify_ok: false,
                last_verify_msg: String::new(),
            }));
            let spawned = std::thread::Builder::new()
                .name("qlpm-broadcast-ui".to_string())
                .spawn(|| unsafe { run_ui_thread() });
            if spawned.is_err() {
                UI_STARTED.store(false, Ordering::SeqCst);
            }
        } else {
            sync_existing();
        }
    }

    pub(super) fn sync_existing() {
        let hwnd = VIEWER_HWND_ATOMIC.load(Ordering::SeqCst);
        if hwnd != 0 {
            unsafe {
                PostMessageW(hwnd as HWND, WM_APP_SYNC, 0, 0);
            }
        }
    }

    pub(super) fn notify_new_frame() {
        let hwnd = VIEWER_HWND_ATOMIC.load(Ordering::SeqCst);
        if hwnd != 0 {
            unsafe {
                PostMessageW(hwnd as HWND, WM_APP_NEW_FRAME, 0, 0);
            }
        }
    }

    unsafe fn run_ui_thread() {
        let hinst = GetModuleHandleW(null());
        let viewer_cls = to_wide("QLPM_BroadcastViewerClass");
        let wc_viewer = WndClassW {
            style: 0,
            lpfn_wnd_proc: viewer_wnd_proc,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: hinst,
            h_icon: null_mut(),
            h_cursor: LoadCursorW(null_mut(), 32512usize as *const u16),
            hbr_background: null_mut(),
            lpsz_menu_name: null(),
            lpsz_class_name: viewer_cls.as_ptr(),
        };
        RegisterClassW(&wc_viewer);

        let prompt_cls = to_wide("QLPM_BroadcastUnlockClass");
        let wc_prompt = WndClassW {
            style: 0,
            lpfn_wnd_proc: prompt_wnd_proc,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: hinst,
            h_icon: null_mut(),
            h_cursor: LoadCursorW(null_mut(), 32512usize as *const u16),
            hbr_background: CreateSolidBrush(0x00F6_F2E9),
            lpsz_menu_name: null(),
            lpsz_class_name: prompt_cls.as_ptr(),
        };
        RegisterClassW(&wc_prompt);

        let title = to_wide("QLPM-AI — Chiếu màn hình");
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            viewer_cls.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            800,
            600,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        );
        if hwnd.is_null() {
            return;
        }
        VIEWER_HWND_ATOMIC.store(hwnd as isize, Ordering::SeqCst);
        sync_viewer_window(hwnd);

        let mut msg: Msg = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            let prompt = UI_STATE
                .get()
                .and_then(|c| c.lock().ok().map(|g| g.prompt_hwnd))
                .unwrap_or(0);
            if prompt != 0 && IsDialogMessageW(prompt as HWND, &mut msg) != 0 {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    extern "system" fn kbd_hook_proc(code: i32, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
        unsafe {
            if code >= 0 && !PROMPT_OPEN_ATOMIC.load(Ordering::SeqCst) {
                let is_down = w_param == WM_KEYDOWN as usize || w_param == WM_SYSKEYDOWN as usize;
                let is_up = w_param == WM_KEYUP as usize || w_param == WM_SYSKEYUP as usize;
                if l_param != 0 && (is_down || is_up) {
                    let info = &*(l_param as *const KbdLlHookStruct);
                    let pressed = is_down;
                    match info.vk_code {
                        VK_LCONTROL | VK_RCONTROL | 0x11 => MOD_CTRL.store(pressed, Ordering::SeqCst),
                        VK_LMENU | VK_RMENU | 0x12 => MOD_ALT.store(pressed, Ordering::SeqCst),
                        VK_LSHIFT | VK_RSHIFT | 0x10 => MOD_SHIFT.store(pressed, Ordering::SeqCst),
                        _ => {}
                    }
                    if is_down {
                        let ctrl =
                            MOD_CTRL.load(Ordering::SeqCst) || GetAsyncKeyState(VK_CONTROL) < 0;
                        let alt = MOD_ALT.load(Ordering::SeqCst)
                            || (info.flags & LLKHF_ALTDOWN) != 0
                            || GetAsyncKeyState(VK_MENU) < 0;
                        let shift =
                            MOD_SHIFT.load(Ordering::SeqCst) || GetAsyncKeyState(VK_SHIFT) < 0;
                        if info.vk_code == VK_U && ctrl && alt && shift {
                            let hwnd = VIEWER_HWND_ATOMIC.load(Ordering::SeqCst);
                            if hwnd != 0 {
                                PostMessageW(hwnd as HWND, WM_APP_EMERGENCY, 0, 0);
                            }
                        }
                    }
                }
                return 1;
            }
            CallNextHookEx(null_mut(), code, w_param, l_param)
        }
    }

    extern "system" fn mouse_hook_proc(code: i32, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
        unsafe {
            if code >= 0 && !PROMPT_OPEN_ATOMIC.load(Ordering::SeqCst) {
                return 1;
            }
            CallNextHookEx(null_mut(), code, w_param, l_param)
        }
    }

    unsafe fn set_hooks(enable: bool) {
        MOD_CTRL.store(false, Ordering::SeqCst);
        MOD_ALT.store(false, Ordering::SeqCst);
        MOD_SHIFT.store(false, Ordering::SeqCst);
        let Some(cell) = UI_STATE.get() else {
            return;
        };
        if enable {
            let (has_kbd, has_mouse) = cell
                .lock()
                .map(|g| (g.kbd_hook != 0, g.mouse_hook != 0))
                .unwrap_or((true, true));
            let hmod = GetModuleHandleW(null());
            if !has_kbd {
                let hk = SetWindowsHookExW(WH_KEYBOARD_LL, kbd_hook_proc, hmod, 0);
                if !hk.is_null() {
                    if let Ok(mut g) = cell.lock() {
                        g.kbd_hook = hk as isize;
                    }
                }
            }
            if !has_mouse {
                let hm = SetWindowsHookExW(WH_MOUSE_LL, mouse_hook_proc, hmod, 0);
                if !hm.is_null() {
                    if let Ok(mut g) = cell.lock() {
                        g.mouse_hook = hm as isize;
                    }
                }
            }
        } else {
            let (hk, hm) = cell
                .lock()
                .map(|mut g| (std::mem::take(&mut g.kbd_hook), std::mem::take(&mut g.mouse_hook)))
                .unwrap_or((0, 0));
            if hk != 0 {
                UnhookWindowsHookEx(hk as HHOOK);
            }
            if hm != 0 {
                UnhookWindowsHookEx(hm as HHOOK);
            }
        }
    }

    unsafe fn close_prompt() {
        let prompt = UI_STATE
            .get()
            .and_then(|c| c.lock().ok().map(|mut g| {
                g.verify_in_flight = false;
                std::mem::take(&mut g.prompt_hwnd)
            }))
            .unwrap_or(0);
        PROMPT_OPEN_ATOMIC.store(false, Ordering::SeqCst);
        MOD_CTRL.store(false, Ordering::SeqCst);
        MOD_ALT.store(false, Ordering::SeqCst);
        MOD_SHIFT.store(false, Ordering::SeqCst);
        if prompt != 0 {
            DestroyWindow(prompt as HWND);
        }
    }

    unsafe fn sync_viewer_window(hwnd: HWND) {
        let Some(cell) = UI_STATE.get() else {
            return;
        };
        let (active, mode, label) = {
            let g = cell.lock().unwrap_or_else(|e| e.into_inner());
            let st = g.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            (st.active, st.mode, st.label.clone())
        };

        if !active {
            ALLOW_CLOSE_ATOMIC.store(true, Ordering::SeqCst);
            if let Ok(mut g) = cell.lock() {
                g.current_mode = 0;
            }
            close_prompt();
            set_hooks(false);
            ShowWindow(hwnd, SW_HIDE);
            ALLOW_CLOSE_ATOMIC.store(false, Ordering::SeqCst);
            return;
        }

        ALLOW_CLOSE_ATOMIC.store(false, Ordering::SeqCst);
        let title_w = to_wide(&format!("QLPM-AI — Đang chiếu: {label}"));
        SetWindowTextW(hwnd, title_w.as_ptr());

        let prev_mode = cell.lock().map(|g| g.current_mode).unwrap_or(0);
        if mode == BROADCAST_MODE_LOCKED {
            if prev_mode != mode {
                let mut vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
                let mut vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
                let mut vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
                let mut vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
                if vw <= 0 || vh <= 0 {
                    vx = 0;
                    vy = 0;
                    vw = GetSystemMetrics(SM_CXSCREEN).max(800);
                    vh = GetSystemMetrics(SM_CYSCREEN).max(600);
                }
                SetWindowLongW(hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE) as i32);
                SetWindowLongW(hwnd, GWL_EXSTYLE, (WS_EX_TOPMOST | WS_EX_TOOLWINDOW) as i32);
                SetWindowPos(hwnd, HWND_TOPMOST, vx, vy, vw, vh, SWP_SHOWWINDOW);
                if let Ok(mut g) = cell.lock() {
                    g.current_mode = mode;
                }
            }
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
            set_hooks(true);
        } else {
            close_prompt();
            set_hooks(false);
            if prev_mode != mode {
                let sw = GetSystemMetrics(SM_CXSCREEN).max(800);
                let sh = GetSystemMetrics(SM_CYSCREEN).max(600);
                let ww = (sw * 3 / 4).clamp(640, 1120);
                let wh = (sh * 3 / 4).clamp(400, 680);
                let wx = (sw - ww) / 2;
                let wy = (sh - wh) / 2;
                // No WS_SYSMENU so there is no close (X) button.
                let style = WS_OVERLAPPED | WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_VISIBLE;
                SetWindowLongW(hwnd, GWL_STYLE, style as i32);
                SetWindowLongW(hwnd, GWL_EXSTYLE, 0);
                SetWindowPos(hwnd, HWND_NOTOPMOST, wx, wy, ww, wh, SWP_SHOWWINDOW);
                if let Ok(mut g) = cell.lock() {
                    g.current_mode = mode;
                }
            }
            ShowWindow(hwnd, SW_SHOW);
        }
        InvalidateRect(hwnd, null(), 0);
    }

    unsafe fn trigger_emergency_unlock(parent: HWND) {
        let Some(ctrl) = crate::screen_lock::existing_shared_controller() else {
            stop_and_notify();
            return;
        };
        if !ctrl.has_password_hash() {
            stop_and_notify();
            return;
        }
        let Some(cell) = UI_STATE.get() else {
            return;
        };
        let existing = cell.lock().map(|g| g.prompt_hwnd).unwrap_or(0);
        if existing != 0 {
            SetForegroundWindow(existing as HWND);
            return;
        }
        PROMPT_OPEN_ATOMIC.store(true, Ordering::SeqCst);
        let hinst = GetModuleHandleW(null());
        let cls = to_wide("QLPM_BroadcastUnlockClass");
        let title = to_wide("Dừng chiếu khẩn cấp — Mật khẩu GV");
        let sw = GetSystemMetrics(SM_CXSCREEN).max(800);
        let sh = GetSystemMetrics(SM_CYSCREEN).max(600);
        let w = 400;
        let h = 190;
        let dlg = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_DLGMODALFRAME,
            cls.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED | WS_CAPTION | WS_VISIBLE,
            (sw - w) / 2,
            (sh - h) / 2,
            w,
            h,
            parent,
            null_mut(),
            hinst,
            null_mut(),
        );
        if dlg.is_null() {
            PROMPT_OPEN_ATOMIC.store(false, Ordering::SeqCst);
            return;
        }
        if let Ok(mut g) = cell.lock() {
            g.prompt_hwnd = dlg as isize;
            g.verify_in_flight = false;
        }
        let font_face = to_wide("Segoe UI");
        let font = CreateFontW(-15, 0, 0, 0, 400, 0, 0, 0, 0, 0, 0, 0, 0, font_face.as_ptr());

        let static_cls = to_wide("STATIC");
        let edit_cls = to_wide("EDIT");
        let btn_cls = to_wide("BUTTON");

        let lbl = CreateWindowExW(
            0,
            static_cls.as_ptr(),
            to_wide("Nhập mật khẩu giáo viên để dừng chiếu:").as_ptr(),
            WS_CHILD | WS_VISIBLE,
            20,
            16,
            345,
            22,
            dlg,
            null_mut(),
            hinst,
            null_mut(),
        );
        let edit = CreateWindowExW(
            0,
            edit_cls.as_ptr(),
            to_wide("").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | ES_PASSWORD | ES_AUTOHSCROLL,
            20,
            44,
            345,
            28,
            dlg,
            ID_EDIT_PWD as *mut c_void,
            hinst,
            null_mut(),
        );
        let status = CreateWindowExW(
            0,
            static_cls.as_ptr(),
            to_wide("").as_ptr(),
            WS_CHILD | WS_VISIBLE,
            20,
            78,
            345,
            24,
            dlg,
            ID_LABEL_STATUS as *mut c_void,
            hinst,
            null_mut(),
        );
        let ok_btn = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            to_wide("Dừng chiếu").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
            175,
            110,
            100,
            32,
            dlg,
            ID_BTN_OK as *mut c_void,
            hinst,
            null_mut(),
        );
        let cancel_btn = CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            to_wide("Hủy").as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            285,
            110,
            80,
            32,
            dlg,
            ID_BTN_CANCEL as *mut c_void,
            hinst,
            null_mut(),
        );
        if !font.is_null() {
            for ctl in [lbl, edit, status, ok_btn, cancel_btn] {
                if !ctl.is_null() {
                    SendMessageW(ctl, 0x0030, font as WPARAM, 1);
                }
            }
        }
        SetForegroundWindow(dlg);
        SetFocus(edit);
    }

    fn stop_and_notify() {
        // Dừng chiếu khẩn cấp tại chỗ cũng dừng tiếng ngay.
        crate::broadcast_audio::shared_player().stop();
        let (inner, cb) = {
            let Some(cell) = UI_STATE.get() else {
                return;
            };
            let g = cell.lock().unwrap_or_else(|e| e.into_inner());
            let mut st = g.inner.state.lock().unwrap_or_else(|e| e.into_inner());
            st.active = false;
            let cb = st.on_emergency_stop.take();
            (Arc::clone(&g.inner), cb)
        };
        if let Ok(mut p) = inner.pending.lock() {
            *p = None;
        }
        sync_existing();
        if let Some(cb) = cb {
            std::thread::spawn(move || cb());
        }
    }

    unsafe fn paint_viewer(hwnd: HWND) {
        let mut ps: PaintStruct = std::mem::zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        let mut rc = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        GetClientRect(hwnd, &mut rc);
        let cw = (rc.right - rc.left).max(1);
        let ch = (rc.bottom - rc.top).max(1);

        let bg = CreateSolidBrush(0x002A_170F); // #0f172a BGR
        FillRect(hdc, &rc, bg);
        DeleteObject(bg);

        let header_h = 30.min(ch);
        let header_rc = Rect {
            left: 0,
            top: 0,
            right: cw,
            bottom: header_h,
        };
        let hdr_brush = CreateSolidBrush(0x0094_7A15); // #157a94 BGR
        FillRect(hdc, &header_rc, hdr_brush);
        DeleteObject(hdr_brush);

        let (label, mode) = UI_STATE
            .get()
            .and_then(|c| c.lock().ok())
            .map(|g| {
                let st = g.inner.state.lock().unwrap_or_else(|e| e.into_inner());
                (st.label.clone(), st.mode)
            })
            .unwrap_or_default();
        let banner_text = if mode == BROADCAST_MODE_LOCKED {
            format!("  QLPM-AI — Đang chiếu: {label}   |   Đang khóa chuột & phím (GV dừng: Ctrl+Alt+Shift+U)")
        } else {
            format!("  QLPM-AI — Đang chiếu: {label}   |   Cửa sổ theo dõi (không tự đóng cho tới khi GV dừng)")
        };
        let font_face = to_wide("Segoe UI");
        let font = CreateFontW(-14, 0, 0, 0, 700, 0, 0, 0, 0, 0, 0, 0, 0, font_face.as_ptr());
        let old_font = if !font.is_null() {
            SelectObject(hdc, font)
        } else {
            null_mut()
        };
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, 0x00FF_FFFF);
        let mut text_rc = header_rc;
        let wide_banner = to_wide(&banner_text);
        DrawTextW(
            hdc,
            wide_banner.as_ptr(),
            -1,
            &mut text_rc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );

        let frame_area_h = (ch - header_h).max(1);
        let drawn = if let Some(cell) = UI_STATE.get() {
            let inner = cell.lock().ok().map(|g| Arc::clone(&g.inner));
            if let Some(inner) = inner {
                let dec = inner.decoded.lock().unwrap_or_else(|e| e.into_inner());
                if dec.width > 0 && dec.height > 0 && dec.bgra.len() >= dec.width as usize * dec.height as usize * 4 {
                    let fw = dec.width as f64;
                    let fh = dec.height as f64;
                    let area_w = cw as f64;
                    let area_h = frame_area_h as f64;
                    let scale = (area_w / fw).min(area_h / fh);
                    let dw = (fw * scale).round().max(1.0) as i32;
                    let dh = (fh * scale).round().max(1.0) as i32;
                    let dx = (cw - dw) / 2;
                    let dy = header_h + (frame_area_h - dh) / 2;

                    let bmi = BitmapInfo {
                        bmi_header: BitmapInfoHeader {
                            bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                            bi_width: dec.width as i32,
                            bi_height: -(dec.height as i32), // top-down BGRA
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
                    SetStretchBltMode(hdc, HALFTONE);
                    SetBrushOrgEx(hdc, 0, 0, null_mut());
                    StretchDIBits(
                        hdc,
                        dx,
                        dy,
                        dw,
                        dh,
                        0,
                        0,
                        dec.width as i32,
                        dec.height as i32,
                        dec.bgra.as_ptr() as *const c_void,
                        &bmi,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    );
                    true
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };

        if !drawn {
            let mut wait_rc = Rect {
                left: 0,
                top: header_h,
                right: cw,
                bottom: ch,
            };
            SetTextColor(hdc, 0x00E5_D9A6);
            let wait_w = to_wide("Đang chờ khung hình từ máy giáo viên...");
            DrawTextW(
                hdc,
                wait_w.as_ptr(),
                -1,
                &mut wait_rc,
                0x0001 | DT_VCENTER | DT_SINGLELINE,
            );
        }

        if !font.is_null() {
            SelectObject(hdc, old_font);
            DeleteObject(font);
        }
        EndPaint(hwnd, &ps);
    }

    extern "system" fn viewer_wnd_proc(
        hwnd: HWND,
        msg: u32,
        w_param: WPARAM,
        l_param: LPARAM,
    ) -> LRESULT {
        unsafe {
            match msg {
                WM_ERASEBKGND => 1,
                WM_APP_SYNC => {
                    sync_viewer_window(hwnd);
                    0
                }
                WM_APP_NEW_FRAME => {
                    InvalidateRect(hwnd, null(), 0);
                    0
                }
                WM_APP_EMERGENCY => {
                    trigger_emergency_unlock(hwnd);
                    0
                }
                WM_PAINT => {
                    paint_viewer(hwnd);
                    0
                }
                WM_CLOSE => {
                    if ALLOW_CLOSE_ATOMIC.load(Ordering::SeqCst) {
                        DefWindowProcW(hwnd, msg, w_param, l_param)
                    } else {
                        0
                    }
                }
                WM_SYSCOMMAND => {
                    if (w_param & 0xFFF0) == SC_CLOSE && !ALLOW_CLOSE_ATOMIC.load(Ordering::SeqCst) {
                        0
                    } else {
                        DefWindowProcW(hwnd, msg, w_param, l_param)
                    }
                }
                _ => DefWindowProcW(hwnd, msg, w_param, l_param),
            }
        }
    }

    extern "system" fn prompt_wnd_proc(
        hwnd: HWND,
        msg: u32,
        w_param: WPARAM,
        l_param: LPARAM,
    ) -> LRESULT {
        unsafe {
            match msg {
                WM_COMMAND => {
                    let id = (w_param & 0xFFFF) as isize;
                    if id == ID_BTN_CANCEL || id == 2 {
                        close_prompt();
                        return 0;
                    }
                    if id == ID_BTN_OK || id == 1 {
                        let Some(cell) = UI_STATE.get() else {
                            return 0;
                        };
                        let busy = cell.lock().map(|g| g.verify_in_flight).unwrap_or(true);
                        if busy {
                            return 0;
                        }
                        let edit = GetDlgItem(hwnd, ID_EDIT_PWD as i32);
                        let mut buf = [0u16; 256];
                        let len = if !edit.is_null() {
                            GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32)
                        } else {
                            0
                        };
                        let pwd = String::from_utf16_lossy(&buf[..len.max(0) as usize]);
                        if let Ok(mut g) = cell.lock() {
                            g.verify_in_flight = true;
                        }
                        let status = GetDlgItem(hwnd, ID_LABEL_STATUS as i32);
                        if !status.is_null() {
                            SetWindowTextW(status, to_wide("Đang kiểm tra mật khẩu...").as_ptr());
                        }
                        let ok_btn = GetDlgItem(hwnd, ID_BTN_OK as i32);
                        if !ok_btn.is_null() {
                            EnableWindow(ok_btn, 0);
                        }
                        let dlg_addr = hwnd as isize;
                        std::thread::spawn(move || {
                            let res = crate::screen_lock::existing_shared_controller()
                                .map(|ctrl| ctrl.verify_emergency_password(&pwd))
                                .unwrap_or(Ok(false));
                            match res {
                                Ok(true) => {
                                    VERIFY_OK_ATOMIC.store(true, Ordering::SeqCst);
                                    VERIFY_WAIT_SECS.store(0, Ordering::SeqCst);
                                }
                                Ok(false) => {
                                    VERIFY_OK_ATOMIC.store(false, Ordering::SeqCst);
                                    VERIFY_WAIT_SECS.store(0, Ordering::SeqCst);
                                }
                                Err(wait) => {
                                    VERIFY_OK_ATOMIC.store(false, Ordering::SeqCst);
                                    VERIFY_WAIT_SECS.store(
                                        crate::screen_lock::wait_secs_ceil(wait) as isize,
                                        Ordering::SeqCst,
                                    );
                                }
                            }
                            if let Some(cell) = UI_STATE.get() {
                                if let Ok(mut g) = cell.lock() {
                                    g.last_verify_ok = VERIFY_OK_ATOMIC.load(Ordering::SeqCst);
                                    let wait = VERIFY_WAIT_SECS.load(Ordering::SeqCst);
                                    g.last_verify_msg = if g.last_verify_ok {
                                        String::new()
                                    } else if wait > 0 {
                                        format!("Vui lòng chờ {wait} giây rồi thử lại.")
                                    } else {
                                        "Mật khẩu chưa đúng.".to_string()
                                    };
                                }
                            }
                            PostMessageW(dlg_addr as HWND, WM_APP_UNLOCK_RESULT, 0, 0);
                        });
                        return 0;
                    }
                    0
                }
                WM_APP_UNLOCK_RESULT => {
                    let (ok, message) = if let Some(cell) = UI_STATE.get() {
                        if let Ok(mut g) = cell.lock() {
                            g.verify_in_flight = false;
                            (g.last_verify_ok, g.last_verify_msg.clone())
                        } else {
                            (false, String::new())
                        }
                    } else {
                        (false, String::new())
                    };
                    if ok {
                        stop_and_notify();
                    } else {
                        let status = GetDlgItem(hwnd, ID_LABEL_STATUS as i32);
                        if !status.is_null() {
                            SetWindowTextW(status, to_wide(&message).as_ptr());
                        }
                        let ok_btn = GetDlgItem(hwnd, ID_BTN_OK as i32);
                        if !ok_btn.is_null() {
                            EnableWindow(ok_btn, 1);
                        }
                        let edit = GetDlgItem(hwnd, ID_EDIT_PWD as i32);
                        if !edit.is_null() {
                            SetFocus(edit);
                        }
                    }
                    0
                }
                WM_CLOSE => {
                    close_prompt();
                    0
                }
                WM_DESTROY => {
                    PROMPT_OPEN_ATOMIC.store(false, Ordering::SeqCst);
                    if let Some(cell) = UI_STATE.get() {
                        if let Ok(mut g) = cell.lock() {
                            if g.prompt_hwnd == hwnd as isize {
                                g.prompt_hwnd = 0;
                                g.verify_in_flight = false;
                            }
                        }
                    }
                    0
                }
                _ => DefWindowProcW(hwnd, msg, w_param, l_param),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qlpm_common::jpeg::encode_bgra_to_jpeg_into;

    #[test]
    fn headless_viewer_decodes_real_jpeg_and_resets_on_stop() {
        let viewer = BroadcastViewer::new(false);
        viewer
            .start(BROADCAST_MODE_LOCKED, "Bài giảng Tin 8", 10, None)
            .unwrap();
        assert!(viewer.snapshot().active);

        let w = 64u16;
        let h = 48u16;
        let mut bgra = vec![0u8; w as usize * h as usize * 4];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let off = (y * w as usize + x) * 4;
                bgra[off] = 189;
                bgra[off + 1] = 159;
                bgra[off + 2] = 32;
                bgra[off + 3] = 255;
            }
        }
        let mut jpeg = Vec::new();
        encode_bgra_to_jpeg_into(w, h, &bgra, 70, &mut jpeg);
        assert!(!jpeg.is_empty());

        viewer.push_frame(1, w, h, jpeg.clone());
        let snap = viewer.snapshot();
        assert_eq!(snap.frames_decoded, 1);
        assert_eq!(snap.last_width, 64);
        assert_eq!(snap.last_height, 48);

        // Out-of-order / duplicate seq ignored
        viewer.push_frame(1, w, h, jpeg);
        assert_eq!(viewer.snapshot().frames_decoded, 1);

        viewer.stop();
        assert!(!viewer.snapshot().active);
    }
}
