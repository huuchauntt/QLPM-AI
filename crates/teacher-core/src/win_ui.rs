//! Click-only Windows UI for the teacher server: first-run room setup
//! window (room name + teacher-chosen room code) and system-tray icon so
//! the server runs in the background with no console window to keep open
//! (teacher feedback 26/12/2026).
//!
//! Tray rule contrast: on the *teacher* machine a plain click (left or
//! right) opens the tray menu — no modifier keys. The Ctrl+Shift+click
//! gate exists only on student machines, so students cannot open the
//! agent menu.

#[cfg(not(windows))]
pub fn room_setup_window(_legacy: bool) -> Option<(String, String)> {
    None
}

#[cfg(not(windows))]
pub fn run_tray(
    _room_name: std::sync::Arc<std::sync::Mutex<String>>,
    _http_port: u16,
    _tcp_port: u16,
    _udp_port: u16,
) {
}

#[cfg(not(windows))]
pub fn confirm_replace_instance(_old_exe: &str, _new_exe: &str, _room: &str) -> bool { true }

#[cfg(not(windows))]
pub fn info_message(_text: &str, _error: bool) {}

#[cfg(windows)]
pub use win::{confirm_replace_instance, info_message, room_setup_window, run_tray};

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::OnceLock;

    type Hwnd = *mut c_void;

    const WS_CAPTION: u32 = 0x00C0_0000;
    const WS_SYSMENU: u32 = 0x0008_0000;
    const WS_CHILD: u32 = 0x4000_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const WS_BORDER: u32 = 0x0080_0000;
    const WS_TABSTOP: u32 = 0x0001_0000;
    const ES_PASSWORD: u32 = 0x0020;
    const ES_AUTOHSCROLL: u32 = 0x0080;
    const BS_DEFPUSHBUTTON: u32 = 0x0001;
    const BS_AUTOCHECKBOX: u32 = 0x0003;
    const WM_COMMAND: u32 = 0x0111;
    const WM_CLOSE: u32 = 0x0010;
    const WM_DESTROY: u32 = 0x0002;
    const WM_SETFONT: u32 = 0x0030;
    const WM_USER: u32 = 0x0400;
    const WM_TRAY: u32 = WM_USER + 20;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_LBUTTONUP: u32 = 0x0202;
    const MF_SEPARATOR: u32 = 0x0000_0800;
    const MF_CHECKED: u32 = 0x0000_0008;
    const EM_SETPASSWORDCHAR: u32 = 0x00CC;
    const MB_ICONERROR: u32 = 0x0010;
    const MB_ICONINFORMATION: u32 = 0x0040;
    const SW_HIDE: i32 = 0;
    const SW_SHOWNORMAL: i32 = 1;

    const ID_NAME: usize = 201;
    const ID_CODE: usize = 202;
    const ID_CONFIRM: usize = 203;
    const ID_SHOW: usize = 204;
    const ID_SAVE: usize = 205;
    const ID_MENU_OPEN: usize = 301;
    const ID_MENU_ROOM: usize = 302;
    const ID_MENU_EXIT: usize = 303;
    const ID_MENU_FIREWALL: usize = 304;
    const ID_MENU_AUTOSTART: usize = 305;

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32, style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize>,
        cb_cls_extra: i32, cb_wnd_extra: i32, h_instance: *mut c_void,
        h_icon: *mut c_void, h_cursor: *mut c_void, h_br_background: *mut c_void,
        lpsz_menu_name: *const u16, lpsz_class_name: *const u16, h_icon_sm: *mut c_void,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Msg { hwnd: Hwnd, message: u32, w_param: usize, l_param: isize, time: u32, pt_x: i32, pt_y: i32 }
    #[repr(C)]
    #[derive(Default)]
    struct Point { x: i32, y: i32 }
    #[repr(C)]
    struct NotifyIconDataW {
        cb_size: u32, hwnd: Hwnd, u_id: u32, u_flags: u32, u_callback_message: u32,
        h_icon: *mut c_void, sz_tip: [u16; 128], dw_state: u32, dw_state_mask: u32,
        sz_info: [u16; 256], u_timeout_or_version: u32, sz_info_title: [u16; 64],
        dw_info_flags: u32, guid_item: [u8; 16], h_balloon_icon: *mut c_void,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn GetConsoleWindow() -> Hwnd;
    }
    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassExW(wc: *const WndClassExW) -> u16;
        fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Hwnd, menu: *mut c_void, inst: *mut c_void, param: *mut c_void) -> Hwnd;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, wp: usize, lp: isize) -> isize;
        fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
        fn UpdateWindow(hwnd: Hwnd) -> i32;
        fn DestroyWindow(hwnd: Hwnd) -> i32;
        fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn IsDialogMessageW(hwnd: Hwnd, msg: *mut Msg) -> i32;
        fn PostQuitMessage(code: i32);
        fn GetDlgItem(hwnd: Hwnd, id: i32) -> Hwnd;
        fn GetWindowTextW(hwnd: Hwnd, buf: *mut u16, max: i32) -> i32;
        fn SendMessageW(hwnd: Hwnd, msg: u32, wp: usize, lp: isize) -> isize;
        fn SetFocus(hwnd: Hwnd) -> Hwnd;
        fn MessageBoxW(hwnd: Hwnd, text: *const u16, caption: *const u16, ty: u32) -> i32;
        fn GetSystemMetrics(index: i32) -> i32;
        fn LoadCursorW(inst: *mut c_void, name: *const u16) -> *mut c_void;
        fn LoadIconW(inst: *mut c_void, name: *const u16) -> *mut c_void;
        fn LoadImageW(inst: *mut c_void, name: *const u16, ty: u32, cx: i32, cy: i32, load: u32) -> *mut c_void;
        fn CreatePopupMenu() -> *mut c_void;
        fn AppendMenuW(menu: *mut c_void, flags: u32, id: usize, text: *const u16) -> i32;
        fn TrackPopupMenu(menu: *mut c_void, flags: u32, x: i32, y: i32, reserved: i32, hwnd: Hwnd, rect: *const c_void) -> i32;
        fn DestroyMenu(menu: *mut c_void) -> i32;
        fn GetCursorPos(pt: *mut Point) -> i32;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn CreateFontW(h: i32, w: i32, esc: i32, orient: i32, weight: i32, italic: u32, underline: u32, strike: u32, charset: u32, out_prec: u32, clip_prec: u32, quality: u32, pitch: u32, face: *const u16) -> *mut c_void;
        fn GetStockObject(i: i32) -> *mut c_void;
    }
    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(message: u32, data: *mut NotifyIconDataW) -> i32;
        fn ShellExecuteW(hwnd: Hwnd, op: *const u16, file: *const u16, params: *const u16, dir: *const u16, show: i32) -> isize;
    }

    fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() }

    /// QLPM-AI app icon embedded in this .exe as resource ID 1 (see
    /// assets/qlpm-ai.rc). Falls back to the default Windows application
    /// icon if the resource is missing, so the tray/window never ends up
    /// icon-less.
    unsafe fn app_icon(hinst: *mut c_void, small: bool) -> *mut c_void {
        const IMAGE_ICON: u32 = 1;
        const LR_SHARED: u32 = 0x8000;
        // SM_CXICON/SM_CYICON = 11/12, SM_CXSMICON/SM_CYSMICON = 49/50.
        let (cx, cy) = if small {
            (GetSystemMetrics(49), GetSystemMetrics(50))
        } else {
            (GetSystemMetrics(11), GetSystemMetrics(12))
        };
        let icon = LoadImageW(hinst, 1usize as *const u16, IMAGE_ICON, cx, cy, LR_SHARED);
        if !icon.is_null() {
            return icon;
        }
        let icon = LoadIconW(hinst, 1usize as *const u16);
        if !icon.is_null() {
            icon
        } else {
            LoadIconW(null_mut(), 32512usize as *const u16) // IDI_APPLICATION
        }
    }


    unsafe fn control(parent: Hwnd, class: &str, text: &str, style: u32, x: i32, y: i32, w: i32, h: i32, id: usize, font: *mut c_void) -> Hwnd {
        let hwnd = CreateWindowExW(0, wide(class).as_ptr(), wide(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | style, x, y, w, h, parent, id as *mut c_void,
            GetModuleHandleW(null()), null_mut());
        if !hwnd.is_null() && !font.is_null() { SendMessageW(hwnd, WM_SETFONT, font as usize, 1); }
        hwnd
    }
    unsafe fn get_text(parent: Hwnd, id: usize) -> String {
        let edit = GetDlgItem(parent, id as i32);
        if edit.is_null() { return String::new(); }
        let mut buf = [0u16; 512];
        let len = GetWindowTextW(edit, buf.as_mut_ptr(), 511).max(0) as usize;
        String::from_utf16_lossy(&buf[..len])
    }
    unsafe fn message(parent: Hwnd, text: &str, icon: u32) {
        MessageBoxW(parent, wide(text).as_ptr(), wide("QLPM-AI — Máy giáo viên").as_ptr(), icon);
    }

    static SETUP_RESULT: OnceLock<std::sync::Mutex<Option<(String, String)>>> = OnceLock::new();
    static SETUP_LEGACY: OnceLock<bool> = OnceLock::new();

    unsafe extern "system" fn setup_proc(hwnd: Hwnd, msg: u32, wp: usize, lp: isize) -> isize {
        match msg {
            WM_COMMAND => {
                match wp & 0xFFFF {
                    ID_SHOW => {
                        let checked = SendMessageW(GetDlgItem(hwnd, ID_SHOW as i32), 0x00F0, 0, 0) != 0;
                        for id in [ID_CODE, ID_CONFIRM] {
                            let edit = GetDlgItem(hwnd, id as i32);
                            SendMessageW(edit, EM_SETPASSWORDCHAR, if checked { 0 } else { '*' as usize }, 0);
                            UpdateWindow(edit);
                        }
                    }
                    ID_SAVE => {
                        let name = get_text(hwnd, ID_NAME).trim().to_string();
                        let code = get_text(hwnd, ID_CODE);
                        let confirm = get_text(hwnd, ID_CONFIRM);
                        let legacy = *SETUP_LEGACY.get().unwrap_or(&false);
                        if name.is_empty() {
                            message(hwnd, "Thầy nhập Tên phòng giúp em, ví dụ: Phòng Tin học 1.", MB_ICONERROR);
                            return 0;
                        }
                        if name.contains('|') {
                            message(hwnd, "Tên phòng không được chứa ký tự '|'. Thầy đặt tên khác giúp em, ví dụ: Phòng Tin học 1.", MB_ICONERROR);
                            return 0;
                        }
                        if code.is_empty() && legacy {
                            // Keep the existing derived key, only set the name.
                            if let Some(slot) = SETUP_RESULT.get() {
                                *slot.lock().unwrap() = Some((name, String::new()));
                            }
                            DestroyWindow(hwnd);
                            return 0;
                        }
                        if let Err(e) = qlpm_common::discovery::validate_room_code(&code) {
                            message(hwnd, &e, MB_ICONERROR);
                            return 0;
                        }
                        if code != confirm {
                            message(hwnd, "Hai ô mã phòng chưa giống nhau. Thầy nhập lại cho khớp giúp em.", MB_ICONERROR);
                            return 0;
                        }
                        if let Some(slot) = SETUP_RESULT.get() {
                            *slot.lock().unwrap() = Some((name, code));
                        }
                        DestroyWindow(hwnd);
                    }
                    _ => {}
                }
                0
            }
            WM_CLOSE => { DestroyWindow(hwnd); 0 }
            WM_DESTROY => { PostQuitMessage(0); 0 }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    /// First-run setup: teacher chooses room name + memorable room code.
    /// `legacy` = an old config with an auto-generated secret exists; the
    /// code may be left blank to keep it (students keep working), or a new
    /// code may be set (students must then be reinstalled with it).
    pub fn room_setup_window(legacy: bool) -> Option<(String, String)> {
        let _ = SETUP_RESULT.set(std::sync::Mutex::new(None));
        let _ = SETUP_LEGACY.set(legacy);
        unsafe {
            let hinst = GetModuleHandleW(null());
            let class_name = wide("QLPM_RoomSetupClass");
            let wc = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32, style: 0,
                lpfn_wnd_proc: Some(setup_proc), cb_cls_extra: 0, cb_wnd_extra: 0,
                h_instance: hinst, h_icon: app_icon(hinst, false),
                h_cursor: LoadCursorW(null_mut(), 32512usize as *const u16),
                h_br_background: GetStockObject(0), lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(), h_icon_sm: app_icon(hinst, true),
            };
            if RegisterClassExW(&wc) == 0 { return None; }
            let (w, h) = (560, if legacy { 500 } else { 440 });
            let hwnd = CreateWindowExW(0, class_name.as_ptr(),
                wide("QLPM-AI — Thiết lập phòng máy").as_ptr(),
                WS_CAPTION | WS_SYSMENU, (GetSystemMetrics(0) - w) / 2, (GetSystemMetrics(1) - h) / 2,
                w, h, null_mut(), null_mut(), hinst, null_mut());
            if hwnd.is_null() { return None; }
            let font = CreateFontW(-16, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 0, 0, wide("Segoe UI").as_ptr());
            let label = |text: &str, y: i32, height: i32| control(hwnd, "STATIC", text, 0, 24, y, 496, height, 0, font);
            label("Thầy đặt tên phòng và mã phòng do thầy tự chọn:", 16, 24);
            label("1. Tên phòng (hiện trên giao diện và khi cài máy học sinh):", 48, 24);
            let name_edit = control(hwnd, "EDIT", "Phòng Tin học 1", WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL, 24, 74, 496, 30, ID_NAME, font);
            label("2. Mã phòng do thầy tự chọn (ít nhất 8 ký tự, không khoảng trắng, ví dụ phongtin1-2026):", 114, 40);
            control(hwnd, "EDIT", "", WS_BORDER | WS_TABSTOP | ES_PASSWORD | ES_AUTOHSCROLL, 24, 156, 496, 30, ID_CODE, font);
            label("3. Nhập lại mã phòng để xác nhận:", 196, 24);
            control(hwnd, "EDIT", "", WS_BORDER | WS_TABSTOP | ES_PASSWORD | ES_AUTOHSCROLL, 24, 222, 496, 30, ID_CONFIRM, font);
            control(hwnd, "BUTTON", "Hiện mã phòng", WS_TABSTOP | BS_AUTOCHECKBOX, 24, 262, 180, 26, ID_SHOW, font);
            if legacy {
                label("Lưu ý: máy này đã có mã phòng cũ. Để trống ô mã phòng sẽ giữ mã cũ, máy học sinh đã cài vẫn kết nối. Đặt mã mới thì cần cài lại máy học sinh bằng mã mới.", 296, 60);
            }
            control(hwnd, "BUTTON", "Lưu và mở giao diện giám sát", WS_TABSTOP | BS_DEFPUSHBUTTON, 24, h - 84, 300, 42, ID_SAVE, font);
            ShowWindow(hwnd, SW_SHOWNORMAL);
            UpdateWindow(hwnd);
            SetFocus(name_edit);
            let mut msg = Msg::default();
            loop {
                let rc = GetMessageW(&mut msg, null_mut(), 0, 0);
                if rc <= 0 { break; }
                // IsDialogMessage gives Tab/Shift+Tab navigation + Enter = default button.
                if IsDialogMessageW(hwnd, &mut msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            SETUP_RESULT.get().and_then(|slot| slot.lock().unwrap().clone())
        }
    }

    static TRAY_ROOM: OnceLock<std::sync::Arc<std::sync::Mutex<String>>> = OnceLock::new();

    fn current_room_name() -> String {
        TRAY_ROOM
            .get()
            .and_then(|slot| slot.lock().ok().map(|name| name.clone()))
            .unwrap_or_default()
    }
    static TRAY_PORT: OnceLock<u16> = OnceLock::new();
    static TRAY_TCP: OnceLock<u16> = OnceLock::new();
    static TRAY_UDP: OnceLock<u16> = OnceLock::new();

    pub fn info_message(text: &str, error: bool) {
        unsafe {
            MessageBoxW(null_mut(), wide(text).as_ptr(),
                wide("QLPM-AI — Máy giáo viên").as_ptr(),
                if error { MB_ICONERROR } else { MB_ICONINFORMATION });
        }
    }

    /// One-click choice when an older extracted copy is still running in
    /// the tray: restart with this build, or keep the old instance.
    pub fn confirm_replace_instance(old_exe: &str, new_exe: &str, room: &str) -> bool {
        const MB_YESNO: u32 = 0x0004;
        const MB_ICONQUESTION: u32 = 0x0020;
        const IDYES: i32 = 6;
        let text = format!(
            "Một bản QLPM-AI khác đang chạy ở khay hệ thống (phòng {room}):\n{old_exe}\n\nThầy vừa mở bản ở:\n{new_exe}\n\nThầy có muốn dừng bản cũ và khởi động lại bằng bản mới này không?\nChọn Yes: dùng bản mới (khuyên dùng). Chọn No: giữ bản cũ và mở giao diện của bản cũ."
        );
        unsafe {
            MessageBoxW(null_mut(), wide(&text).as_ptr(),
                wide("QLPM-AI — Đã có bản đang chạy").as_ptr(),
                MB_YESNO | MB_ICONQUESTION) == IDYES
        }
    }

    unsafe fn open_ui() {
        let port = *TRAY_PORT.get().unwrap_or(&8787);
        ShellExecuteW(null_mut(), wide("open").as_ptr(),
            wide(&format!("http://127.0.0.1:{port}")).as_ptr(), null(), null(), SW_SHOWNORMAL);
    }

    unsafe fn show_tray_menu(hwnd: Hwnd, right_button: bool) {
        let mut pt = Point::default();
        GetCursorPos(&mut pt);
        let menu = CreatePopupMenu();
        AppendMenuW(menu, 0, ID_MENU_OPEN, wide("Mở giao diện giám sát").as_ptr());
        AppendMenuW(menu, 0, ID_MENU_ROOM, wide("Tên phòng / Mã phòng").as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        // Autostart state for *this* executable, with a check mark.
        let autostart_on = std::env::current_exe()
            .map(|exe| crate::autostart::autostart_enabled(&exe))
            .unwrap_or(false);
        AppendMenuW(
            menu,
            if autostart_on { MF_CHECKED } else { 0 },
            ID_MENU_AUTOSTART,
            wide("Tự khởi động khi đăng nhập Windows").as_ptr(),
        );
        AppendMenuW(menu, 0, ID_MENU_FIREWALL, wide("Sửa tường lửa / Kiểm tra cổng điều khiển").as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, 0, ID_MENU_EXIT, wide("Thoát (dừng máy chủ phòng máy)").as_ptr());
        SetForegroundWindow(hwnd);
        // Track the button that opened the menu so a plain left click
        // can also select an item.
        TrackPopupMenu(menu, if right_button { 0x0002 } else { 0x0000 }, pt.x, pt.y, 0, hwnd, null());
        DestroyMenu(menu);
    }

    unsafe extern "system" fn tray_proc(hwnd: Hwnd, msg: u32, wp: usize, lp: isize) -> isize {
        match msg {
            WM_TRAY => {
                let event = (lp as u32) & 0xFFFF;
                // Teacher machine: a plain click (left or right, no
                // modifier keys) opens the menu. Ctrl+Shift gating is
                // student-only.
                if event == WM_LBUTTONUP || event == WM_RBUTTONUP {
                    show_tray_menu(hwnd, event == WM_RBUTTONUP);
                }
                0
            }
            WM_COMMAND => {
                match wp & 0xFFFF {
                    ID_MENU_OPEN => open_ui(),
                    ID_MENU_ROOM => {
                        let room = current_room_name();
                        message(hwnd, &format!("Tên phòng đang dùng: {room}\nMã phòng: mã do thầy đã đặt cho phòng này (không hiện lại vì bảo mật). Khi cài máy học sinh, chọn đúng tên phòng này rồi nhập mã phòng đó.\n\nThầy dạy nhiều phòng: mở giao diện giám sát, mục Hồ sơ phòng, bấm tên phòng để chuyển phòng không cần khởi động lại."), MB_ICONINFORMATION);
                    }
                    ID_MENU_AUTOSTART => {
                        match std::env::current_exe() {
                            Ok(exe) => {
                                let target = !crate::autostart::autostart_enabled(&exe);
                                match crate::autostart::set_autostart(&exe, target) {
                                    Ok(()) => message(
                                        hwnd,
                                        if target {
                                            "Đã bật tự khởi động: QLPM-AI sẽ tự chạy ở khay hệ thống mỗi lần thầy đăng nhập Windows (không mở trình duyệt, không cần quyền quản trị)."
                                        } else {
                                            "Đã tắt tự khởi động. QLPM-AI chỉ chạy khi thầy nhấp đúp lối tắt 'QLPM-AI Máy giáo viên' trên Desktop / Start Menu. Bật lại ngay trong menu này."
                                        },
                                        MB_ICONINFORMATION,
                                    ),
                                    Err(e) => message(hwnd, &e, MB_ICONERROR),
                                }
                            }
                            Err(e) => message(
                                hwnd,
                                &format!("Em chưa xác định được đường dẫn chương trình để đổi tự khởi động: {e}"),
                                MB_ICONERROR,
                            ),
                        }
                    }
                    ID_MENU_FIREWALL => {
                        let tcp = *TRAY_TCP.get().unwrap_or(&45450);
                        let udp = *TRAY_UDP.get().unwrap_or(&45451);
                        // UAC + netsh can take a while: run off the tray
                        // message loop, report with a message box.
                        std::thread::spawn(move || {
                            match crate::firewall::repair_teacher_firewall(tcp, udp) {
                                Ok(msg) => info_message(&msg, false),
                                Err(e) => info_message(&e, true),
                            }
                        });
                    }
                    ID_MENU_EXIT => { DestroyWindow(hwnd); }
                    _ => {}
                }
                0
            }
            WM_DESTROY => { PostQuitMessage(0); 0 }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    /// Hide the console and run the tray icon message loop until the
    /// teacher chooses Thoát. Closing the browser does not stop the server.
    pub fn run_tray(
        room_name: std::sync::Arc<std::sync::Mutex<String>>,
        http_port: u16,
        tcp_port: u16,
        udp_port: u16,
    ) {
        let tip_room = room_name
            .lock()
            .map(|name| name.clone())
            .unwrap_or_default();
        let _ = TRAY_ROOM.set(room_name);
        let _ = TRAY_PORT.set(http_port);
        let _ = TRAY_TCP.set(tcp_port);
        let _ = TRAY_UDP.set(udp_port);
        unsafe {
            let console = GetConsoleWindow();
            if !console.is_null() { ShowWindow(console, SW_HIDE); }
            let hinst = GetModuleHandleW(null());
            let class_name = wide("QLPM_TrayClass");
            let wc = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32, style: 0,
                lpfn_wnd_proc: Some(tray_proc), cb_cls_extra: 0, cb_wnd_extra: 0,
                h_instance: hinst, h_icon: app_icon(hinst, false),
                h_cursor: LoadCursorW(null_mut(), 32512usize as *const u16),
                h_br_background: GetStockObject(0), lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(), h_icon_sm: app_icon(hinst, true),
            };
            if RegisterClassExW(&wc) == 0 { return; }
            let hwnd = CreateWindowExW(0, class_name.as_ptr(), wide("QLPM-AI").as_ptr(),
                0, 0, 0, 0, 0, null_mut(), null_mut(), hinst, null_mut());
            if hwnd.is_null() { return; }
            let mut nid: NotifyIconDataW = std::mem::zeroed();
            nid.cb_size = std::mem::size_of::<NotifyIconDataW>() as u32;
            nid.hwnd = hwnd;
            nid.u_id = 1;
            nid.u_flags = 0x01 | 0x02 | 0x04; // message | icon | tip
            nid.u_callback_message = WM_TRAY;
            nid.h_icon = app_icon(hinst, true);
            let tip = format!("QLPM-AI — {tip_room} (nhấp chuột để mở menu)");
            for (i, ch) in tip.encode_utf16().take(127).enumerate() { nid.sz_tip[i] = ch; }
            Shell_NotifyIconW(0, &mut nid); // NIM_ADD
            let mut msg = Msg::default();
            loop {
                let rc = GetMessageW(&mut msg, null_mut(), 0, 0);
                if rc <= 0 { break; }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            Shell_NotifyIconW(2, &mut nid); // NIM_DELETE
        }
    }
}
