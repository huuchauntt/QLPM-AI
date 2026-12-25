//! Workstation Screen & Keyboard Lock Controller.
//! - On Windows (when `enable_os_ui == true`), shows a full-screen topmost lock overlay,
//!   installs a low-level keyboard hook (`WH_KEYBOARD_LL`) blocking Alt+Tab / Alt+F4 / Win / Ctrl+Esc / Alt+Esc,
//!   and supports emergency local unlock via `Ctrl+Alt+Shift+U` + teacher password (verified against SHA-256 hash).
//! - Deliberately DOES NOT touch Task Manager (`DisableTaskMgr`), per classroom policy.
//! - On non-Windows or unit-test mode (`enable_os_ui == false`), manages lock state safely in memory.

use qlpm_common::password::verify_password;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

type UnlockCallback = Arc<dyn Fn() + Send + Sync + 'static>;

struct LockInner {
    locked: AtomicBool,
    message: Mutex<String>,
    password_hash: Mutex<String>,
    on_emergency_unlock: Mutex<Option<UnlockCallback>>,
    #[cfg(windows)]
    ui_hwnd: Mutex<isize>,
}

#[derive(Clone)]
pub struct ScreenLockController {
    inner: Arc<LockInner>,
    enable_os_ui: bool,
}

impl ScreenLockController {
    pub fn new(password_hash: String, enable_os_ui: bool) -> Self {
        let controller = Self {
            inner: Arc::new(LockInner {
                locked: AtomicBool::new(false),
                message: Mutex::new("Giáo viên đã khóa màn hình.".to_string()),
                password_hash: Mutex::new(password_hash),
                on_emergency_unlock: Mutex::new(None),
                #[cfg(windows)]
                ui_hwnd: Mutex::new(0),
            }),
            enable_os_ui,
        };

        #[cfg(windows)]
        if controller.enable_os_ui {
            win32::ensure_lock_thread(Arc::clone(&controller.inner));
        }

        controller
    }

    pub fn set_on_emergency_unlock<F>(&self, cb: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        if let Ok(mut slot) = self.inner.on_emergency_unlock.lock() {
            *slot = Some(Arc::new(cb));
        }
    }

    pub fn set_locked(&self, locked: bool, message: &str) {
        self.inner.locked.store(locked, Ordering::SeqCst);
        if !message.trim().is_empty() {
            if let Ok(mut msg) = self.inner.message.lock() {
                *msg = message.trim().to_string();
            }
        }
        #[cfg(windows)]
        if self.enable_os_ui {
            win32::notify_state_changed(&self.inner, locked);
        }
    }

    pub fn is_locked(&self) -> bool {
        self.inner.locked.load(Ordering::SeqCst)
    }

    pub fn current_message(&self) -> String {
        self.inner
            .message
            .lock()
            .map(|m| m.clone())
            .unwrap_or_else(|_| "Giáo viên đã khóa màn hình.".to_string())
    }

    pub fn try_emergency_unlock(&self, candidate_password: &str) -> bool {
        let hash = self
            .inner
            .password_hash
            .lock()
            .map(|h| h.clone())
            .unwrap_or_default();
        if hash.is_empty() {
            return false;
        }
        if verify_password(candidate_password, &hash) {
            self.set_locked(false, "Đã mở khóa khẩn cấp bằng mật khẩu giáo viên.");
            if let Ok(cb_guard) = self.inner.on_emergency_unlock.lock() {
                if let Some(cb) = cb_guard.as_ref() {
                    cb();
                }
            }
            true
        } else {
            false
        }
    }

    pub fn is_os_ui_enabled(&self) -> bool {
        self.enable_os_ui
    }
}

#[cfg(windows)]
mod win32 {
    use super::LockInner;
    use qlpm_common::password::verify_password;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::thread;

    type HWND = *mut c_void;
    type HDC = *mut c_void;
    type HINSTANCE = *mut c_void;
    type HICON = *mut c_void;
    type HCURSOR = *mut c_void;
    type HBRUSH = *mut c_void;
    type HMENU = *mut c_void;
    type HHOOK = *mut c_void;
    type HFONT = *mut c_void;
    type HGDIOBJ = *mut c_void;
    type WndProc = unsafe extern "system" fn(HWND, u32, usize, isize) -> isize;
    type HookProc = unsafe extern "system" fn(i32, usize, isize) -> isize;

    const WM_DESTROY: u32 = 0x0002;
    const WM_PAINT: u32 = 0x000F;
    const WM_CLOSE: u32 = 0x0010;
    const WM_COMMAND: u32 = 0x0111;
    const WM_APP: u32 = 0x8000;
    const WM_QLPM_SYNC_LOCK: u32 = WM_APP + 1;
    const WM_QLPM_SHOW_PROMPT: u32 = WM_APP + 2;

    const WS_OVERLAPPED: u32 = 0x0000_0000;
    const WS_POPUP: u32 = 0x8000_0000;
    const WS_CHILD: u32 = 0x4000_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const WS_CAPTION: u32 = 0x00C0_0000;
    const WS_BORDER: u32 = 0x0080_0000;
    const WS_TABSTOP: u32 = 0x0001_0000;
    const ES_PASSWORD: u32 = 0x0020;
    const ES_AUTOHSCROLL: u32 = 0x0080;
    const BS_DEFPUSHBUTTON: u32 = 0x0001;

    const WS_EX_TOPMOST: u32 = 0x0000_0008;
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;

    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;
    const HWND_TOPMOST: HWND = (-1isize) as HWND;
    const SWP_SHOWWINDOW: u32 = 0x0040;

    const SM_CXSCREEN: i32 = 0;
    const SM_CYSCREEN: i32 = 1;
    const SM_XVIRTUALSCREEN: i32 = 76;
    const SM_YVIRTUALSCREEN: i32 = 77;
    const SM_CXVIRTUALSCREEN: i32 = 78;
    const SM_CYVIRTUALSCREEN: i32 = 79;

    const WH_KEYBOARD_LL: i32 = 13;
    const HC_ACTION: i32 = 0;
    const WM_KEYDOWN: usize = 0x0100;
    const WM_SYSKEYDOWN: usize = 0x0104;
    const LLKHF_ALTDOWN: u32 = 0x20;

    const VK_TAB: u32 = 0x09;
    const VK_SHIFT: i32 = 0x10;
    const VK_CONTROL: i32 = 0x11;
    const VK_MENU: i32 = 0x12;
    const VK_ESCAPE: u32 = 0x1B;
    const VK_LWIN: u32 = 0x5B;
    const VK_RWIN: u32 = 0x5C;
    const VK_F4: u32 = 0x73;
    const VK_U: u32 = 0x55;

    const DT_CENTER: u32 = 0x0001;
    const DT_WORDBREAK: u32 = 0x0010;
    const TRANSPARENT: i32 = 1;

    const ID_PWD_EDIT: usize = 1001;
    const ID_BTN_OK: usize = 1002;
    const ID_BTN_CANCEL: usize = 1003;

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: WndProc,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: HINSTANCE,
        h_icon: HICON,
        h_cursor: HCURSOR,
        hbr_background: HBRUSH,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: HICON,
    }

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: HWND,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt: Point,
        l_private: u32,
    }

    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct PaintStruct {
        hdc: HDC,
        f_erase: i32,
        rc_paint: Rect,
        f_restore: i32,
        f_inc_update: i32,
        rgb_reserved: [u8; 32],
    }

    #[repr(C)]
    struct KbdLlHookStruct {
        vk_code: u32,
        scan_code: u32,
        flags: u32,
        time: u32,
        dw_extra_info: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(module_name: *const u16) -> HINSTANCE;
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            hwnd_parent: HWND,
            h_menu: HMENU,
            h_instance: HINSTANCE,
            lp_param: *mut c_void,
        ) -> HWND;
        fn DefWindowProcW(hwnd: HWND, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn ShowWindow(hwnd: HWND, n_cmd_show: i32) -> i32;
        fn UpdateWindow(hwnd: HWND) -> i32;
        fn InvalidateRect(hwnd: HWND, lp_rect: *const Rect, b_erase: i32) -> i32;
        fn SetWindowPos(
            hwnd: HWND,
            hwnd_insert_after: HWND,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            u_flags: u32,
        ) -> i32;
        fn SetForegroundWindow(hwnd: HWND) -> i32;
        fn SetFocus(hwnd: HWND) -> HWND;
        fn DestroyWindow(hwnd: HWND) -> i32;
        fn GetMessageW(lp_msg: *mut Msg, hwnd: HWND, min: u32, max: u32) -> i32;
        fn TranslateMessage(lp_msg: *const Msg) -> i32;
        fn DispatchMessageW(lp_msg: *const Msg) -> isize;
        fn PostMessageW(hwnd: HWND, msg: u32, w_param: usize, l_param: isize) -> i32;
        fn PostQuitMessage(n_exit_code: i32);
        fn GetSystemMetrics(index: i32) -> i32;
        fn BeginPaint(hwnd: HWND, lp_paint: *mut PaintStruct) -> HDC;
        fn EndPaint(hwnd: HWND, lp_paint: *const PaintStruct) -> i32;
        fn FillRect(hdc: HDC, lprc: *const Rect, hbr: HBRUSH) -> i32;
        fn DrawTextW(
            hdc: HDC,
            lpch_text: *const u16,
            cch_text: i32,
            lprc: *mut Rect,
            format: u32,
        ) -> i32;
        fn GetClientRect(hwnd: HWND, lp_rect: *mut Rect) -> i32;
        fn GetWindowTextW(hwnd: HWND, lp_string: *mut u16, n_max_count: i32) -> i32;
        fn GetDlgItem(hwnd_dlg: HWND, n_id_dlg_item: i32) -> HWND;
        fn GetAsyncKeyState(v_key: i32) -> i16;
        fn SetWindowsHookExW(
            id_hook: i32,
            lpfn: HookProc,
            hmod: HINSTANCE,
            dw_thread_id: u32,
        ) -> HHOOK;
        fn UnhookWindowsHookEx(hhk: HHOOK) -> i32;
        fn CallNextHookEx(hhk: HHOOK, n_code: i32, w_param: usize, l_param: isize) -> isize;
        fn MessageBoxW(hwnd: HWND, text: *const u16, caption: *const u16, u_type: u32) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateSolidBrush(color: u32) -> HBRUSH;
        fn DeleteObject(ho: HGDIOBJ) -> i32;
        fn SetBkMode(hdc: HDC, mode: i32) -> i32;
        fn SetTextColor(hdc: HDC, color: u32) -> u32;
        fn CreateFontW(
            c_height: i32,
            c_width: i32,
            c_escapement: i32,
            c_orientation: i32,
            c_weight: i32,
            b_italic: u32,
            b_underline: u32,
            b_strike_out: u32,
            i_char_set: u32,
            i_out_precision: u32,
            i_clip_precision: u32,
            i_quality: u32,
            i_pitch_and_family: u32,
            psz_face_name: *const u16,
        ) -> HFONT;
        fn SelectObject(hdc: HDC, h: HGDIOBJ) -> HGDIOBJ;
    }

    struct GlobalUiState {
        inner: Arc<LockInner>,
        overlay_hwnd: isize,
        prompt_hwnd: isize,
        hook_handle: isize,
    }

    static GLOBAL_UI: OnceLock<Mutex<GlobalUiState>> = OnceLock::new();
    static THREAD_STARTED: AtomicBool = AtomicBool::new(false);

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn virtual_screen_bounds() -> (i32, i32, i32, i32) {
        unsafe {
            let mut x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let mut y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let mut w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let mut h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            if w <= 0 || h <= 0 {
                x = 0;
                y = 0;
                w = GetSystemMetrics(SM_CXSCREEN).max(1024);
                h = GetSystemMetrics(SM_CYSCREEN).max(768);
            }
            (x, y, w, h)
        }
    }

    unsafe extern "system" fn keyboard_hook_proc(
        n_code: i32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        if n_code == HC_ACTION && (w_param == WM_KEYDOWN || w_param == WM_SYSKEYDOWN) {
            let kb = &*(l_param as *const KbdLlHookStruct);
            let ctrl_down = (GetAsyncKeyState(VK_CONTROL) as u16 & 0x8000) != 0;
            let shift_down = (GetAsyncKeyState(VK_SHIFT) as u16 & 0x8000) != 0;
            let alt_down =
                (kb.flags & LLKHF_ALTDOWN) != 0 || (GetAsyncKeyState(VK_MENU) as u16 & 0x8000) != 0;

            if ctrl_down && alt_down && shift_down && kb.vk_code == VK_U {
                if let Some(cell) = GLOBAL_UI.get() {
                    if let Ok(state) = cell.lock() {
                        if state.overlay_hwnd != 0 {
                            PostMessageW(state.overlay_hwnd as HWND, WM_QLPM_SHOW_PROMPT, 0, 0);
                        }
                    }
                }
                return 1;
            }

            let is_win = kb.vk_code == VK_LWIN || kb.vk_code == VK_RWIN;
            let is_alt_tab = alt_down && kb.vk_code == VK_TAB;
            let is_alt_f4 = alt_down && kb.vk_code == VK_F4;
            let is_alt_esc = alt_down && kb.vk_code == VK_ESCAPE;
            let is_ctrl_esc = ctrl_down && kb.vk_code == VK_ESCAPE;
            if is_win || is_alt_tab || is_alt_f4 || is_alt_esc || is_ctrl_esc {
                return 1;
            }
        }
        CallNextHookEx(null_mut(), n_code, w_param, l_param)
    }

    unsafe fn paint_overlay(hwnd: HWND) {
        let mut ps: PaintStruct = std::mem::zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        if hdc.is_null() {
            return;
        }
        let mut rc = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        GetClientRect(hwnd, &mut rc);

        // BGR: #1f3a4d dark navy-teal background
        let bg = CreateSolidBrush(0x004D_3A1F);
        FillRect(hdc, &rc, bg);
        DeleteObject(bg);

        // BGR: #209fbd top teal accent strip
        let top_bar = Rect {
            left: 0,
            top: 0,
            right: rc.right,
            bottom: 14,
        };
        let teal = CreateSolidBrush(0x00BD_9F20);
        FillRect(hdc, &top_bar, teal);
        DeleteObject(teal);

        // BGR: #fdb666 amber center bar
        let mid_top = (rc.bottom / 2) - 110;
        let card = Rect {
            left: (rc.right / 6).max(20),
            top: mid_top.max(40),
            right: (rc.right - (rc.right / 6)).max(300),
            bottom: (mid_top + 220).min(rc.bottom - 40),
        };
        let amber = CreateSolidBrush(0x0066_B6FD);
        FillRect(hdc, &card, amber);
        DeleteObject(amber);

        let msg_text = GLOBAL_UI
            .get()
            .and_then(|c| c.lock().ok())
            .and_then(|s| s.inner.message.lock().ok().map(|m| m.clone()))
            .unwrap_or_else(|| "Giáo viên đã khóa màn hình.".to_string());

        let font_name = to_wide("Segoe UI");
        let title_font = CreateFontW(38, 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 0, 0, font_name.as_ptr());
        let body_font = CreateFontW(24, 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 0, 0, font_name.as_ptr());
        SetBkMode(hdc, TRANSPARENT);
        SetTextColor(hdc, 0x003B_291E);

        let old_font = SelectObject(hdc, title_font);
        let mut title_rc = Rect {
            left: card.left + 20,
            top: card.top + 28,
            right: card.right - 20,
            bottom: card.top + 86,
        };
        let title_w = to_wide("QLPM-AI v1.1 — MÀN HÌNH ĐÃ KHÓA");
        DrawTextW(hdc, title_w.as_ptr(), -1, &mut title_rc, DT_CENTER | DT_WORDBREAK);

        SelectObject(hdc, body_font);
        let mut body_rc = Rect {
            left: card.left + 24,
            top: card.top + 96,
            right: card.right - 24,
            bottom: card.bottom - 52,
        };
        let msg_w = to_wide(&msg_text);
        DrawTextW(hdc, msg_w.as_ptr(), -1, &mut body_rc, DT_CENTER | DT_WORDBREAK);

        SetTextColor(hdc, 0x0000_4A9A);
        let mut hint_rc = Rect {
            left: card.left + 24,
            top: card.bottom - 44,
            right: card.right - 24,
            bottom: card.bottom - 12,
        };
        let hint_w = to_wide("GV mở khóa khẩn cấp: Ctrl+Alt+Shift+U");
        DrawTextW(hdc, hint_w.as_ptr(), -1, &mut hint_rc, DT_CENTER);

        SelectObject(hdc, old_font);
        DeleteObject(title_font);
        DeleteObject(body_font);
        EndPaint(hwnd, &ps);
    }

    unsafe fn set_hook_enabled(enable: bool) {
        let Some(cell) = GLOBAL_UI.get() else {
            return;
        };
        let Ok(mut state) = cell.lock() else {
            return;
        };
        if enable && state.hook_handle == 0 {
            let hmod = GetModuleHandleW(null());
            let hhk = SetWindowsHookExW(WH_KEYBOARD_LL, keyboard_hook_proc, hmod, 0);
            state.hook_handle = hhk as isize;
        } else if !enable && state.hook_handle != 0 {
            UnhookWindowsHookEx(state.hook_handle as HHOOK);
            state.hook_handle = 0;
        }
    }

    unsafe fn show_password_prompt(parent: HWND) {
        let Some(cell) = GLOBAL_UI.get() else {
            return;
        };
        if let Ok(state) = cell.lock() {
            if state.prompt_hwnd != 0 {
                SetForegroundWindow(state.prompt_hwnd as HWND);
                return;
            }
        }
        let hinst = GetModuleHandleW(null());
        let cls = to_wide("QLPM_UnlockPromptClass");
        let title = to_wide("Mở khóa khẩn cấp — Mật khẩu GV");
        let (_, _, vw, vh) = virtual_screen_bounds();
        let px = (vw - 380) / 2;
        let py = (vh - 180) / 2;

        let dlg = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            cls.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED | WS_CAPTION | WS_VISIBLE,
            px.max(40),
            py.max(40),
            380,
            180,
            parent,
            null_mut(),
            hinst,
            null_mut(),
        );
        if dlg.is_null() {
            return;
        }
        if let Ok(mut state) = cell.lock() {
            state.prompt_hwnd = dlg as isize;
        }

        let static_cls = to_wide("STATIC");
        let label = to_wide("Nhập mật khẩu giáo viên để mở khóa tại chỗ:");
        CreateWindowExW(
            0,
            static_cls.as_ptr(),
            label.as_ptr(),
            WS_CHILD | WS_VISIBLE,
            18,
            16,
            330,
            24,
            dlg,
            null_mut(),
            hinst,
            null_mut(),
        );

        let edit_cls = to_wide("EDIT");
        let empty = to_wide("");
        let edit = CreateWindowExW(
            0,
            edit_cls.as_ptr(),
            empty.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | ES_PASSWORD | ES_AUTOHSCROLL,
            18,
            46,
            326,
            28,
            dlg,
            ID_PWD_EDIT as HMENU,
            hinst,
            null_mut(),
        );

        let btn_cls = to_wide("BUTTON");
        let ok_txt = to_wide("Mở khóa");
        CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            ok_txt.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
            152,
            90,
            96,
            32,
            dlg,
            ID_BTN_OK as HMENU,
            hinst,
            null_mut(),
        );
        let cancel_txt = to_wide("Hủy");
        CreateWindowExW(
            0,
            btn_cls.as_ptr(),
            cancel_txt.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            258,
            90,
            86,
            32,
            dlg,
            ID_BTN_CANCEL as HMENU,
            hinst,
            null_mut(),
        );
        SetForegroundWindow(dlg);
        SetFocus(edit);
    }

    unsafe extern "system" fn prompt_wnd_proc(
        hwnd: HWND,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        match msg {
            WM_COMMAND => {
                let id = w_param & 0xFFFF;
                if id == ID_BTN_CANCEL {
                    DestroyWindow(hwnd);
                    return 0;
                }
                if id == ID_BTN_OK {
                    let edit = GetDlgItem(hwnd, ID_PWD_EDIT as i32);
                    let mut buf = [0u16; 256];
                    let len = GetWindowTextW(edit, buf.as_mut_ptr(), 255).max(0) as usize;
                    let candidate = String::from_utf16_lossy(&buf[..len]);

                    let (ok, overlay_hwnd, cb_opt) = if let Some(cell) = GLOBAL_UI.get() {
                        if let Ok(state) = cell.lock() {
                            let hash = state
                                .inner
                                .password_hash
                                .lock()
                                .map(|h| h.clone())
                                .unwrap_or_default();
                            let valid = !hash.is_empty() && verify_password(&candidate, &hash);
                            if valid {
                                state.inner.locked.store(false, Ordering::SeqCst);
                                let cb = state
                                    .inner
                                    .on_emergency_unlock
                                    .lock()
                                    .ok()
                                    .and_then(|c| c.clone());
                                (true, state.overlay_hwnd, cb)
                            } else {
                                (false, state.overlay_hwnd, None)
                            }
                        } else {
                            (false, 0, None)
                        }
                    } else {
                        (false, 0, None)
                    };

                    if ok {
                        DestroyWindow(hwnd);
                        if overlay_hwnd != 0 {
                            PostMessageW(overlay_hwnd as HWND, WM_QLPM_SYNC_LOCK, 0, 0);
                        }
                        if let Some(cb) = cb_opt {
                            cb();
                        }
                    } else {
                        let text = to_wide("Mật khẩu giáo viên không đúng.");
                        let cap = to_wide("QLPM-AI v1.1");
                        MessageBoxW(hwnd, text.as_ptr(), cap.as_ptr(), 0x10);
                    }
                    return 0;
                }
            }
            WM_CLOSE | WM_DESTROY => {
                if let Some(cell) = GLOBAL_UI.get() {
                    if let Ok(mut state) = cell.lock() {
                        if state.prompt_hwnd == hwnd as isize {
                            state.prompt_hwnd = 0;
                        }
                    }
                }
                if msg == WM_CLOSE {
                    DestroyWindow(hwnd);
                    return 0;
                }
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, w_param, l_param)
    }

    unsafe extern "system" fn overlay_wnd_proc(
        hwnd: HWND,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        match msg {
            WM_PAINT => {
                paint_overlay(hwnd);
                return 0;
            }
            WM_CLOSE => {
                // Ignore Alt+F4 / close requests while locked.
                return 0;
            }
            WM_QLPM_SYNC_LOCK => {
                let locked = w_param != 0;
                if locked {
                    let (x, y, w, h) = virtual_screen_bounds();
                    SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_SHOWWINDOW);
                    ShowWindow(hwnd, SW_SHOW);
                    InvalidateRect(hwnd, null(), 1);
                    UpdateWindow(hwnd);
                    SetForegroundWindow(hwnd);
                    set_hook_enabled(true);
                } else {
                    set_hook_enabled(false);
                    if let Some(cell) = GLOBAL_UI.get() {
                        if let Ok(mut state) = cell.lock() {
                            if state.prompt_hwnd != 0 {
                                DestroyWindow(state.prompt_hwnd as HWND);
                                state.prompt_hwnd = 0;
                            }
                        }
                    }
                    ShowWindow(hwnd, SW_HIDE);
                }
                return 0;
            }
            WM_QLPM_SHOW_PROMPT => {
                show_password_prompt(hwnd);
                return 0;
            }
            WM_DESTROY => {
                set_hook_enabled(false);
                PostQuitMessage(0);
                return 0;
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, w_param, l_param)
    }

    pub fn ensure_lock_thread(inner: Arc<LockInner>) {
        let cell = GLOBAL_UI.get_or_init(|| {
            Mutex::new(GlobalUiState {
                inner: Arc::clone(&inner),
                overlay_hwnd: 0,
                prompt_hwnd: 0,
                hook_handle: 0,
            })
        });
        if let Ok(mut state) = cell.lock() {
            state.inner = Arc::clone(&inner);
        }

        if THREAD_STARTED.swap(true, Ordering::SeqCst) {
            return;
        }

        let _ = thread::Builder::new()
            .name("qlpm-screen-lock-ui".to_string())
            .spawn(move || unsafe {
                let hinst = GetModuleHandleW(null());
                let overlay_cls = to_wide("QLPM_LockOverlayClass");
                let prompt_cls = to_wide("QLPM_UnlockPromptClass");

                let wc_overlay = WndClassExW {
                    cb_size: std::mem::size_of::<WndClassExW>() as u32,
                    style: 0,
                    lpfn_wnd_proc: overlay_wnd_proc,
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance: hinst,
                    h_icon: null_mut(),
                    h_cursor: null_mut(),
                    hbr_background: null_mut(),
                    lpsz_menu_name: null(),
                    lpsz_class_name: overlay_cls.as_ptr(),
                    h_icon_sm: null_mut(),
                };
                RegisterClassExW(&wc_overlay);

                let wc_prompt = WndClassExW {
                    cb_size: std::mem::size_of::<WndClassExW>() as u32,
                    style: 0,
                    lpfn_wnd_proc: prompt_wnd_proc,
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance: hinst,
                    h_icon: null_mut(),
                    h_cursor: null_mut(),
                    hbr_background: CreateSolidBrush(0x00F9_F7F3),
                    lpsz_menu_name: null(),
                    lpsz_class_name: prompt_cls.as_ptr(),
                    h_icon_sm: null_mut(),
                };
                RegisterClassExW(&wc_prompt);

                let (x, y, w, h) = virtual_screen_bounds();
                let title = to_wide("QLPM-AI Lock");
                let hwnd = CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                    overlay_cls.as_ptr(),
                    title.as_ptr(),
                    WS_POPUP,
                    x,
                    y,
                    w,
                    h,
                    null_mut(),
                    null_mut(),
                    hinst,
                    null_mut(),
                );
                if hwnd.is_null() {
                    return;
                }

                if let Ok(mut slot) = inner.ui_hwnd.lock() {
                    *slot = hwnd as isize;
                }
                if let Some(c) = GLOBAL_UI.get() {
                    if let Ok(mut state) = c.lock() {
                        state.overlay_hwnd = hwnd as isize;
                    }
                }
                if inner.locked.load(Ordering::SeqCst) {
                    PostMessageW(hwnd, WM_QLPM_SYNC_LOCK, 1, 0);
                }

                let mut msg: Msg = std::mem::zeroed();
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            });
    }

    pub fn notify_state_changed(inner: &Arc<LockInner>, locked: bool) {
        let hwnd = inner.ui_hwnd.lock().map(|h| *h).unwrap_or(0);
        if hwnd != 0 {
            unsafe {
                PostMessageW(hwnd as HWND, WM_QLPM_SYNC_LOCK, usize::from(locked), 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qlpm_common::password::hash_password;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn screen_lock_tracks_state_and_verifies_emergency_password() {
        let hash = hash_password("GV_Unlock#1").unwrap();
        let ctrl = ScreenLockController::new(hash, false);
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = Arc::clone(&hits);
        ctrl.set_on_emergency_unlock(move || {
            hits_clone.fetch_add(1, Ordering::SeqCst);
        });

        assert!(!ctrl.is_locked());
        ctrl.set_locked(true, "Chú ý nghe giảng");
        assert!(ctrl.is_locked());
        assert_eq!(ctrl.current_message(), "Chú ý nghe giảng");

        assert!(!ctrl.try_emergency_unlock("sai-mat-khau"));
        assert!(ctrl.is_locked());
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        assert!(ctrl.try_emergency_unlock("GV_Unlock#1"));
        assert!(!ctrl.is_locked());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }
}
