//! Student-side presence: QLPM-AI tray icon so the teacher can see the
//! agent is installed and whether it is connected. No exit item: students
//! cannot stop/uninstall without the teacher password (uninstall opens
//! the installer window, which asks for it).

use std::path::PathBuf;

pub fn status_text(install_dir: &std::path::Path) -> String {
    match qlpm_common::agent_status::read_agent_status(install_dir) {
        Some(st) => {
            let state = match st.state.as_str() {
                "connected" => "Đã kết nối máy giáo viên",
                "connecting" => "Đang kết nối máy giáo viên",
                "discovering" => "Đang dò máy giáo viên trong mạng LAN",
                "starting" => "Đang khởi chạy",
                "config_error" => "Lỗi cấu hình, cần cài lại",
                "connect_error" => "Chưa kết nối được máy giáo viên",
                "disconnected" => "Đã ngắt kết nối, đang tự kết nối lại",
                other => other,
            };
            let age = qlpm_common::agent_status::now_secs().saturating_sub(st.timestamp);
            format!(
                "QLPM-AI đã được cài trên máy này.\n\nTrạng thái: {state}\nMã máy: {}\nMáy giáo viên: {}\nCập nhật: {age} giây trước (pid {}, phiên đăng nhập {})\nChi tiết: {}\nNhật ký: {}\\logs\\agent.log",
                if st.machine_id.is_empty() { "?" } else { &st.machine_id },
                if st.teacher_addr.is_empty() { "chưa rõ" } else { &st.teacher_addr },
                st.pid,
                st.session_id.map(|v| v.to_string()).unwrap_or_else(|| "?".into()),
                st.detail,
                install_dir.display()
            )
        }
        None => "QLPM-AI đã được cài trên máy này, nhưng agent chưa ghi trạng thái kết nối. Thầy đăng xuất rồi đăng nhập lại, hoặc mở bộ cài QLPM-AI và bấm Cài đặt lại.".to_string(),
    }
}

#[cfg(not(windows))]
pub fn run_tray(_install_dir: PathBuf) {}

#[cfg(windows)]
pub fn run_tray(install_dir: PathBuf) {
    win::run(install_dir);
}

#[cfg(windows)]
#[allow(clashing_extern_declarations)]
mod win {
    use super::status_text;
    use std::ffi::c_void;
    use std::path::PathBuf;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::OnceLock;

    type Hwnd = *mut c_void;
    const WM_TRAY: u32 = 0x0400 + 20;
    const WM_TIMER: u32 = 0x0113;
    const WM_COMMAND: u32 = 0x0111;
    const WM_DESTROY: u32 = 0x0002;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_RBUTTONUP: u32 = 0x0205;
    const ID_STATUS: usize = 1;
    const ID_CHECK: usize = 2;
    const ID_LOG: usize = 3;
    const ID_UNINSTALL: usize = 4;

    #[repr(C)]
    #[derive(Default)]
    struct Point {
        x: i32,
        y: i32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt: Point,
        l_private: u32,
    }
    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: *mut c_void,
        h_icon: *mut c_void,
        h_cursor: *mut c_void,
        h_br_background: *mut c_void,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: *mut c_void,
    }
    #[repr(C)]
    struct NotifyIconDataW {
        cb_size: u32,
        hwnd: Hwnd,
        u_id: u32,
        u_flags: u32,
        u_callback_message: u32,
        h_icon: *mut c_void,
        sz_tip: [u16; 128],
        dw_state: u32,
        dw_state_mask: u32,
        sz_info: [u16; 256],
        u_timeout_or_version: u32,
        sz_info_title: [u16; 64],
        dw_info_flags: u32,
        guid_item: [u8; 16],
        h_balloon_icon: *mut c_void,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn GetLastError() -> u32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassExW(wc: *const WndClassExW) -> u16;
        fn CreateWindowExW(
            ex: u32,
            class: *const u16,
            name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: Hwnd,
            menu: *mut c_void,
            inst: *mut c_void,
            param: *mut c_void,
        ) -> Hwnd;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, wp: usize, lp: isize) -> isize;
        fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn PostQuitMessage(code: i32);
        fn MessageBoxW(hwnd: Hwnd, text: *const u16, caption: *const u16, ty: u32) -> i32;
        fn LoadCursorW(inst: *mut c_void, name: *const u16) -> *mut c_void;
        fn LoadIconW(inst: *mut c_void, name: *const u16) -> *mut c_void;
        fn LoadImageW(
            inst: *mut c_void,
            name: *const u16,
            ty: u32,
            cx: i32,
            cy: i32,
            load: u32,
        ) -> *mut c_void;
        fn GetSystemMetrics(index: i32) -> i32;
        fn CreatePopupMenu() -> *mut c_void;
        fn AppendMenuW(menu: *mut c_void, flags: u32, id: usize, text: *const u16) -> i32;
        fn TrackPopupMenu(
            menu: *mut c_void,
            flags: u32,
            x: i32,
            y: i32,
            reserved: i32,
            hwnd: Hwnd,
            rect: *const c_void,
        ) -> i32;
        fn DestroyMenu(menu: *mut c_void) -> i32;
        fn GetCursorPos(pt: *mut Point) -> i32;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
        fn SetTimer(hwnd: Hwnd, id: usize, elapse: u32, proc_: *const c_void) -> usize;
        fn GetAsyncKeyState(v_key: i32) -> i16;
        fn RegisterWindowMessageW(name: *const u16) -> u32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn GetStockObject(i: i32) -> *mut c_void;
    }
    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(message: u32, data: *mut NotifyIconDataW) -> i32;
        fn ShellExecuteW(
            hwnd: Hwnd,
            op: *const u16,
            file: *const u16,
            params: *const u16,
            dir: *const u16,
            show: i32,
        ) -> isize;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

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

    static INSTALL_DIR: OnceLock<PathBuf> = OnceLock::new();
    static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
    static ICON_ADDED: AtomicBool = AtomicBool::new(false);
    fn tray_log(message: &str) {
        use std::io::Write;
        let dir = install_dir().join("logs");
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("agent.log"))
        {
            let _ = writeln!(f, "[{}] {message}", qlpm_common::agent_status::now_secs());
        }
    }
    unsafe fn add_icon(hwnd: Hwnd) -> bool {
        let mut nid: NotifyIconDataW = std::mem::zeroed();
        nid.cb_size = std::mem::size_of::<NotifyIconDataW>() as u32;
        nid.hwnd = hwnd;
        nid.u_id = 1;
        nid.u_flags = 0x01 | 0x02 | 0x04;
        nid.u_callback_message = WM_TRAY;
        nid.h_icon = app_icon(GetModuleHandleW(null()), true);
        for (i, ch) in "QLPM-AI — Máy học sinh"
            .encode_utf16()
            .take(127)
            .enumerate()
        {
            nid.sz_tip[i] = ch;
        }
        let ok = Shell_NotifyIconW(0, &mut nid) != 0;
        if ok {
            ICON_ADDED.store(true, Ordering::SeqCst);
            qlpm_common::agent_status::write_tray_ready(&install_dir());
            tray_log(&format!(
                "Đã tạo biểu tượng QLPM-AI ở khay hệ thống: pid={}, session={:?}.",
                std::process::id(),
                qlpm_common::agent_status::current_session_id()
            ));
            update_tip(hwnd);
        } else {
            ICON_ADDED.store(false, Ordering::SeqCst);
            tray_log(&format!("Chưa tạo được biểu tượng khay hệ thống (mã lỗi Windows {}); sẽ tự thử lại khi Explorer sẵn sàng.", GetLastError()));
        }
        ok
    }
    fn install_dir() -> PathBuf {
        INSTALL_DIR
            .get()
            .cloned()
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData\QLPM-AI"))
    }

    unsafe fn show_status(hwnd: Hwnd) {
        MessageBoxW(
            hwnd,
            wide(&status_text(&install_dir())).as_ptr(),
            wide("QLPM-AI — Máy học sinh").as_ptr(),
            0x40,
        );
    }
    unsafe fn open_path(hwnd: Hwnd, path: PathBuf) {
        ShellExecuteW(
            hwnd,
            wide("open").as_ptr(),
            wide(&path.to_string_lossy()).as_ptr(),
            null(),
            null(),
            1,
        );
    }
    unsafe fn update_tip(hwnd: Hwnd) {
        let dir = install_dir();
        let tip = match qlpm_common::agent_status::read_agent_status(&dir) {
            Some(st) if st.state == "connected" => {
                format!("QLPM-AI — Đã kết nối máy giáo viên ({})", st.machine_id)
            }
            Some(st) => format!("QLPM-AI — Chưa kết nối ({})", st.state),
            None => "QLPM-AI — Đã cài, đang chờ agent khởi chạy".to_string(),
        };
        let mut nid: NotifyIconDataW = std::mem::zeroed();
        nid.cb_size = std::mem::size_of::<NotifyIconDataW>() as u32;
        nid.hwnd = hwnd;
        nid.u_id = 1;
        nid.u_flags = 0x04;
        for (i, ch) in tip.encode_utf16().take(127).enumerate() {
            nid.sz_tip[i] = ch;
        }
        Shell_NotifyIconW(1, &mut nid); // NIM_MODIFY
    }

    unsafe fn teacher_gesture() -> bool {
        // Teacher-only access rule: Ctrl+Shift+click. Plain clicks do
        // nothing, and no hint is shown on the student machine.
        const VK_SHIFT: i32 = 0x10;
        const VK_CONTROL: i32 = 0x11;
        GetAsyncKeyState(VK_CONTROL) < 0 && GetAsyncKeyState(VK_SHIFT) < 0
    }

    unsafe extern "system" fn tray_proc(hwnd: Hwnd, msg: u32, wp: usize, lp: isize) -> isize {
        match msg {
            WM_TIMER => {
                if ICON_ADDED.load(Ordering::SeqCst) {
                    update_tip(hwnd);
                } else {
                    add_icon(hwnd);
                }
                0
            }
            WM_TRAY => {
                let event = (lp as u32) & 0xFFFF;
                if event == WM_LBUTTONDBLCLK && teacher_gesture() {
                    show_status(hwnd);
                } else if event == WM_RBUTTONUP && teacher_gesture() {
                    let mut pt = Point::default();
                    GetCursorPos(&mut pt);
                    let menu = CreatePopupMenu();
                    AppendMenuW(
                        menu,
                        0,
                        ID_STATUS,
                        wide("Trạng thái kết nối QLPM-AI").as_ptr(),
                    );
                    AppendMenuW(menu, 0, ID_CHECK, wide("Kiểm tra kết nối").as_ptr());
                    AppendMenuW(menu, 0, ID_LOG, wide("Mở nhật ký (logs)").as_ptr());
                    AppendMenuW(
                        menu,
                        0,
                        ID_UNINSTALL,
                        wide("Gỡ cài đặt (cần mật khẩu giáo viên)").as_ptr(),
                    );
                    SetForegroundWindow(hwnd);
                    TrackPopupMenu(menu, 0x0002, pt.x, pt.y, 0, hwnd, null());
                    DestroyMenu(menu);
                }
                0
            }
            WM_COMMAND => {
                match wp & 0xFFFF {
                    ID_STATUS | ID_CHECK => show_status(hwnd),
                    ID_LOG => open_path(hwnd, install_dir().join("logs")),
                    ID_UNINSTALL => {
                        let installer = install_dir().join("CaiDat_QLPM_AI.exe");
                        if installer.exists() {
                            open_path(hwnd, installer);
                        } else {
                            MessageBoxW(hwnd, wide("Chưa thấy bộ cài trong thư mục QLPM-AI. Thầy mở CaiDat_QLPM_AI.exe trong gói đã tải, nhập mật khẩu giáo viên rồi bấm Gỡ cài đặt.").as_ptr(),
                                wide("QLPM-AI — Máy học sinh").as_ptr(), 0x40);
                        }
                    }
                    _ => {}
                }
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ if msg != 0 && msg == TASKBAR_CREATED.load(Ordering::SeqCst) => {
                // Explorer restarted / tray became ready after logon: the
                // old icon is gone, re-add it instead of staying invisible.
                ICON_ADDED.store(false, Ordering::SeqCst);
                add_icon(hwnd);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    pub fn run(dir: PathBuf) {
        let _ = INSTALL_DIR.set(dir);
        unsafe {
            let hinst = GetModuleHandleW(null());
            TASKBAR_CREATED.store(
                RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
                Ordering::SeqCst,
            );
            let class_name = wide(&format!("QLPM_StudentTrayClass_{}", std::process::id()));
            let wc = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32,
                style: 0,
                lpfn_wnd_proc: Some(tray_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: hinst,
                h_icon: app_icon(hinst, false),
                h_cursor: LoadCursorW(null_mut(), 32512usize as *const u16),
                h_br_background: GetStockObject(0),
                lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(),
                h_icon_sm: app_icon(hinst, true),
            };
            if RegisterClassExW(&wc) == 0 {
                tray_log(&format!(
                    "Không đăng ký được cửa sổ khay hệ thống (mã lỗi Windows {}).",
                    GetLastError()
                ));
                return;
            }
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                wide("QLPM-AI").as_ptr(),
                0,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                hinst,
                null_mut(),
            );
            if hwnd.is_null() {
                tray_log(&format!(
                    "Không tạo được cửa sổ khay hệ thống (mã lỗi Windows {}).",
                    GetLastError()
                ));
                return;
            }
            SetTimer(hwnd, 1, 3000, null());
            add_icon(hwnd);
            let mut msg = Msg::default();
            loop {
                let rc = GetMessageW(&mut msg, null_mut(), 0, 0);
                if rc <= 0 {
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let mut nid: NotifyIconDataW = std::mem::zeroed();
            nid.cb_size = std::mem::size_of::<NotifyIconDataW>() as u32;
            nid.hwnd = hwnd;
            nid.u_id = 1;
            Shell_NotifyIconW(2, &mut nid);
        }
    }
}
