//! Click-only installer window (Windows).
//!
//! Double-clicking `CaiDat_QLPM_AI.exe` with no arguments opens this
//! window instead of flashing a console help text and exiting (teacher
//! feedback 26/12/2026: "cài đặt đơn giản nhất chỉ với các thao tác nhấp
//! chuột. Sử dụng powershell với các câu lệnh không phải ai cũng làm
//! được"). The window self-elevates through UAC, lets the teacher pick
//! the room, enter the room code, then either type a one-time 6-digit
//! pairing code from the teacher machine (recommended: the installer
//! receives only the sealed password hash, never the password) or type
//! the teacher password twice as a fallback. CLI / MSI silent modes are
//! unchanged for bulk deployment.

use std::path::PathBuf;

/// Cách đặt mật khẩu giáo viên khi cài máy học sinh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuiInstallMode {
    /// Khuyến nghị: nhập mã ghép nối 6 số một lần, bộ cài nhận hash mật
    /// khẩu từ máy giáo viên (không gõ mật khẩu tại máy học sinh).
    Pairing,
    /// Dự phòng: gõ mật khẩu giáo viên hai lần như trước.
    ManualPassword,
}

/// Validate the GUI form for the chosen install mode. Pure logic,
/// unit-tested without a window.
pub fn validate_gui_form_mode(
    room_name: &str,
    room_code: &str,
    mode: GuiInstallMode,
    pairing_code: &str,
    password: &str,
    confirm: &str,
) -> Result<(), String> {
    if room_name.trim().is_empty() {
        return Err("Thầy chọn tên phòng trong danh sách hoặc nhập tên phòng giúp em.".to_string());
    }
    let code = qlpm_common::discovery::normalize_room_secret(room_code);
    let legacy = code.len() == 64 && code.chars().all(|c| c.is_ascii_hexdigit());
    if !legacy {
        qlpm_common::discovery::validate_room_code_input(&code)?;
    }
    match mode {
        GuiInstallMode::Pairing => {
            // Để trống = tự vào bằng mã phòng 4 ký tự (mặc định mới);
            // nhập mã 6 số vẫn dùng được như cách cũ.
            if !pairing_code.trim().is_empty() {
                normalize_pairing_input(pairing_code)?;
            }
        }
        GuiInstallMode::ManualPassword => {
            if password.chars().count() < 10 {
                return Err("Mật khẩu giáo viên cần dài ít nhất 10 ký tự.".to_string());
            }
            if password != confirm {
                return Err("Hai ô mật khẩu chưa giống nhau. Hãy nhập lại cho khớp.".to_string());
            }
        }
    }
    Ok(())
}

/// Validate the manual-password GUI form (kept for compatibility).
pub fn validate_gui_form(
    room_name: &str,
    room_code: &str,
    password: &str,
    confirm: &str,
) -> Result<(), String> {
    validate_gui_form_mode(
        room_name,
        room_code,
        GuiInstallMode::ManualPassword,
        "",
        password,
        confirm,
    )
}

/// Chuỗi dự phòng DPI awareness của bộ cài, cùng thứ tự với máy
/// giáo viên/máy học sinh: context -4 (PER_MONITOR_AWARE_V2,
/// Windows 10 1703+) thất bại thì -3 (PER_MONITOR_AWARE, Windows 10
/// 1607), rồi shcore `SetProcessDpiAwareness(2)` (Windows 8.1+),
/// cuối cùng user32 `SetProcessDPIAware` (Vista+). Logic thuần để
/// kiểm thử được trên mọi hệ điều hành; phần nạp DLL thật nằm trong
/// `win::set_process_dpi_awareness`. Manifest PerMonitorV2 thường đã
/// đặt sẵn awareness nên các bước này chỉ là dự phòng vô hại.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DpiAwarenessStep {
    Context(isize),
    ShcorePerMonitor,
    SystemAware,
}

pub fn dpi_awareness_fallback_chain() -> [DpiAwarenessStep; 4] {
    [
        DpiAwarenessStep::Context(-4),
        DpiAwarenessStep::Context(-3),
        DpiAwarenessStep::ShcorePerMonitor,
        DpiAwarenessStep::SystemAware,
    ]
}

/// Chuẩn hóa mã ghép nối thầy gõ/dán vào ô nhập: bỏ khoảng trắng và
/// dấu gạch ngang rồi kiểm tra đúng 6 chữ số, nên dán nguyên dạng
/// hiển thị trên máy giáo viên "123 456" (hoặc "123-456") đều nhận.
/// Trả mã 6 số thuần để gửi đi, không gửi kèm khoảng trắng.
pub fn normalize_pairing_input(raw: &str) -> Result<String, String> {
    qlpm_common::pairing::normalize_pairing_code(raw)
}

#[cfg(not(windows))]
pub fn run_gui(_dir: PathBuf) -> i32 {
    eprintln!("Cửa sổ cài đặt nhấp chuột chỉ hỗ trợ Windows. Hãy dùng --install-student trên hệ điều hành này.");
    2
}

#[cfg(windows)]
pub fn run_gui(dir: PathBuf) -> i32 {
    win::run(dir)
}

#[cfg(windows)]
mod win {
    use super::{
        dpi_awareness_fallback_chain, normalize_pairing_input, validate_gui_form_mode,
        DpiAwarenessStep, GuiInstallMode,
    };
    use crate::{diagnostics, provisioning};
    use crate::{is_elevated, run_install, run_uninstall, Cli};
    use std::ffi::c_void;
    use std::path::PathBuf;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;

    type Hwnd = *mut c_void;
    type Hinstance = *mut c_void;
    type Hmenu = *mut c_void;

    const WS_OVERLAPPED: u32 = 0x0000_0000;
    const WS_CAPTION: u32 = 0x00C0_0000;
    const WS_SYSMENU: u32 = 0x0008_0000;
    const WS_MINIMIZEBOX: u32 = 0x0002_0000;
    const WS_CHILD: u32 = 0x4000_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    /// Viền lõm chuẩn của ô nhập/danh sách (thay viền phẳng
    /// WS_BORDER): cùng Common-Controls 6 trong manifest cho khung
    /// nhập có chủ đề Windows, không viền đôi.
    const WS_EX_CLIENTEDGE: u32 = 0x0000_0200;
    const WS_TABSTOP: u32 = 0x0001_0000;
    /// Chữ gợi ý mờ trong ô nhập trống (cần Common-Controls 6).
    const EM_SETCUEBANNER: u32 = 0x1501;
    /// Lề trái/phải của chữ trong ô nhập.
    const EM_SETMARGINS: u32 = 0x00D3;
    const WS_VSCROLL: u32 = 0x0020_0000;
    const WS_GROUP: u32 = 0x0002_0000;
    const ES_PASSWORD: u32 = 0x0020;
    const ES_AUTOHSCROLL: u32 = 0x0080;
    const ES_MULTILINE: u32 = 0x0004;
    const ES_READONLY: u32 = 0x0800;
    const ES_CENTER: u32 = 0x0001;
    // KHÔNG dùng ES_NUMBER cho ô mã ghép nối: ES_NUMBER chặn dán
    // dạng hiển thị "123 456" (có khoảng trắng) từ máy giáo viên.
    const BS_AUTORADIOBUTTON: u32 = 0x0009;
    const BS_OWNERDRAW: u32 = 0x000B;
    const BM_GETCHECK: u32 = 0x00F0;
    const BM_SETCHECK: u32 = 0x00F1;
    const EM_SETLIMITTEXT: u32 = 0x00C5;
    const WM_CTLCOLOREDIT: u32 = 0x0133;
    const WM_CTLCOLORSTATIC: u32 = 0x0138;
    const WM_DRAWITEM: u32 = 0x002B;
    // Bảng màu đồng bộ giao diện giáo viên (xanh dầu + điểm nhấn vàng).
    const COLOR_HEADER: u32 = 0x0064_4D0E; // #0E4D64 dạng COLORREF (BGR)
    const COLOR_ACCENT: u32 = 0x003D_B3F2; // #F2B33D
    const COLOR_BG: u32 = 0x00F6_F4EE; // #EEF4F6
    const COLOR_CARD: u32 = 0x00FF_FFFF;
    const COLOR_HEADING: u32 = 0x0064_4D0E;
    const COLOR_TEXT: u32 = 0x0055_4133; // #334155
    const COLOR_MUTED: u32 = 0x008B_7464; // #64748B
    const COLOR_PRIMARY: u32 = 0x0094_7A15; // #157A94
    const COLOR_PRIMARY_BORDER: u32 = 0x0082_6C13; // #136C82
    const COLOR_DISABLED_BG: u32 = 0x00F1_E8E2; // #E2E8F1
    const COLOR_WHITE: u32 = 0x00FF_FFFF;
    const WM_COMMAND: u32 = 0x0111;
    const WM_CLOSE: u32 = 0x0010;
    const WM_DESTROY: u32 = 0x0002;
    const WM_SETFONT: u32 = 0x0030;
    // Worker-thread -> UI-thread messages. All heavy work (LAN scan,
    // connection check, provisioning, waiting for the agent) runs off
    // the UI thread: running it inside wnd_proc froze the window for
    // tens of seconds and Windows marked it "Not Responding".
    const WM_APP_PROGRESS: u32 = 0x8000 + 31;
    const WM_APP_DONE: u32 = 0x8000 + 32;
    const MB_ICONERROR: u32 = 0x0010;
    const MB_ICONINFORMATION: u32 = 0x0040;
    const SW_SHOWNORMAL: i32 = 1;

    const ID_ROOM: usize = 101;
    const ID_PASSWORD: usize = 102;
    const ID_CONFIRM: usize = 103;
    const ID_STATUS: usize = 104;
    const ID_INSTALL: usize = 105;
    const ID_UNINSTALL: usize = 106;
    const ID_CLOSE: usize = 107;
    const ID_ROOMLIST: usize = 108;
    const ID_CODE: usize = 109;
    const ID_SCAN: usize = 110;
    const ID_CHECK: usize = 111;
    const ID_MODE_PAIRING: usize = 112;
    const ID_MODE_MANUAL: usize = 113;
    const ID_PAIRING_CODE: usize = 114;
    // Dải tiêu đề + nhãn bước: ID riêng để tô màu trong WM_CTLCOLORSTATIC.
    const ID_HEADER_BG: usize = 200;
    const ID_HEADER_TITLE: usize = 201;
    const ID_HEADER_SUB: usize = 202;
    const ID_HEADER_STRIPE: usize = 203;
    const ID_STEP1: usize = 211;
    const ID_STEP2: usize = 212;
    const ID_STEP3: usize = 213;
    const ID_PAIRING_HINT: usize = 214;
    const LBN_SELCHANGE: usize = 1;

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Hinstance,
        h_icon: *mut c_void,
        h_cursor: *mut c_void,
        hbr_background: *mut c_void,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: *mut c_void,
    }

    #[repr(C)]
    #[derive(Default)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(module_name: *const u16) -> Hinstance;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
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
            hwnd_parent: Hwnd,
            h_menu: Hmenu,
            h_instance: Hinstance,
            lp_param: *mut c_void,
        ) -> Hwnd;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn ShowWindow(hwnd: Hwnd, n_cmd_show: i32) -> i32;
        fn UpdateWindow(hwnd: Hwnd) -> i32;
        fn DestroyWindow(hwnd: Hwnd) -> i32;
        fn GetMessageW(lp_msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
        fn IsDialogMessageW(hwnd: Hwnd, msg: *mut Msg) -> i32;
        fn TranslateMessage(lp_msg: *const Msg) -> i32;
        fn DispatchMessageW(lp_msg: *const Msg) -> isize;
        fn PostQuitMessage(n_exit_code: i32);
        fn GetDlgItem(hwnd_dlg: Hwnd, n_id_dlg_item: i32) -> Hwnd;
        fn GetWindowTextW(hwnd: Hwnd, lp_string: *mut u16, n_max_count: i32) -> i32;
        fn SetWindowTextW(hwnd: Hwnd, lp_string: *const u16) -> i32;
        fn SendMessageW(hwnd: Hwnd, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn EnableWindow(hwnd: Hwnd, b_enable: i32) -> i32;
        fn PostMessageW(hwnd: Hwnd, msg: u32, w_param: usize, l_param: isize) -> i32;
        fn SetFocus(hwnd: Hwnd) -> Hwnd;
        fn MessageBoxW(hwnd: Hwnd, text: *const u16, caption: *const u16, u_type: u32) -> i32;
        fn GetSystemMetrics(index: i32) -> i32;
        fn LoadCursorW(h_instance: Hinstance, lp_cursor_name: *const u16) -> *mut c_void;
        fn LoadIconW(h_instance: Hinstance, lp_icon_name: *const u16) -> *mut c_void;
        fn LoadImageW(
            h_instance: Hinstance,
            lp_name: *const u16,
            u_type: u32,
            cx: i32,
            cy: i32,
            fu_load: u32,
        ) -> *mut c_void;
        fn GetDlgCtrlID(hwnd: Hwnd) -> i32;
        fn FillRect(hdc: *mut c_void, lprc: *const Rect, hbr: *mut c_void) -> i32;
        fn FrameRect(hdc: *mut c_void, lprc: *const Rect, hbr: *mut c_void) -> i32;
        fn DrawTextW(
            hdc: *mut c_void,
            lpch_text: *const u16,
            cch_text: i32,
            lprc: *mut Rect,
            format: u32,
        ) -> i32;
        fn DrawFocusRect(hdc: *mut c_void, lprc: *const Rect) -> i32;
        fn IsWindowEnabled(hwnd: Hwnd) -> i32;
    }
    #[link(name = "gdi32")]
    extern "system" {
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
        ) -> *mut c_void;
        fn CreateSolidBrush(color: u32) -> *mut c_void;
        fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
        fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
        fn SelectObject(hdc: *mut c_void, h: *mut c_void) -> *mut c_void;
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct DrawItemStruct {
        ctl_type: u32,
        ctl_id: u32,
        item_id: u32,
        item_action: u32,
        item_state: u32,
        hwnd_item: Hwnd,
        hdc: *mut c_void,
        rc_item: Rect,
        item_data: usize,
    }
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: Hwnd,
            lp_operation: *const u16,
            lp_file: *const u16,
            lp_parameters: *const u16,
            lp_directory: *const u16,
            n_show_cmd: i32,
        ) -> isize;
    }

    static INSTALL_DIR: OnceLock<PathBuf> = OnceLock::new();
    // Chổi màu/font dùng suốt đời cửa sổ (không xóa: cửa sổ sống tới khi
    // tiến trình kết thúc, giống font hiện tại).
    static BRUSH_HEADER: OnceLock<usize> = OnceLock::new();
    static BRUSH_ACCENT: OnceLock<usize> = OnceLock::new();
    static BRUSH_BG: OnceLock<usize> = OnceLock::new();
    static BRUSH_CARD: OnceLock<usize> = OnceLock::new();
    static BRUSH_PRIMARY: OnceLock<usize> = OnceLock::new();
    static BRUSH_PRIMARY_BORDER: OnceLock<usize> = OnceLock::new();
    static BRUSH_DISABLED: OnceLock<usize> = OnceLock::new();
    static FONT_BUTTON: OnceLock<usize> = OnceLock::new();
    static FONT_BUTTON_BOLD: OnceLock<usize> = OnceLock::new();

    unsafe fn brush(slot: &OnceLock<usize>, color: u32) -> *mut c_void {
        *slot.get_or_init(|| CreateSolidBrush(color) as usize) as *mut c_void
    }

    unsafe fn make_font(height: i32, weight: i32) -> *mut c_void {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            1,
            0,
            0,
            0,
            0,
            wide("Segoe UI").as_ptr(),
        )
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// DPI awareness + Common-Controls chỉ đặt MỘT lần, trước cửa sổ
    /// cài đặt đầu tiên (kể cả hộp thoại UAC/hộp thoại lỗi): trước
    /// đây bộ cài không đặt DPI awareness chút nào nên cửa sổ bị
    /// Windows co giãn mờ trên màn hình DPI cao, và điều khiển không
    /// có chủ đề/chữ gợi ý.
    static UI_INIT_ONCE: OnceLock<()> = OnceLock::new();

    unsafe fn init_ui_once() {
        let _ = UI_INIT_ONCE.get_or_init(|| {
            set_process_dpi_awareness();
            init_common_controls();
        });
    }

    /// Per-monitor DPI awareness theo mức tốt nhất Windows hiện tại
    /// hỗ trợ, nạp ĐỘNG thay vì import tĩnh (import tĩnh
    /// `SetProcessDpiAwarenessContext` làm chương trình không khởi
    /// động được trên Windows cũ hơn 10 1703). Dự phòng theo
    /// [`dpi_awareness_fallback_chain`]; manifest PerMonitorV2 đã
    /// đặt sẵn thì mọi bước thất bại vô hại. Chống DLL sideloading:
    /// user32 lấy bằng `GetModuleHandleW` (đã nạp sẵn), shcore.dll
    /// chỉ nạp khi thật sự cần và chỉ từ System32.
    unsafe fn set_process_dpi_awareness() {
        const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
        let user32 = GetModuleHandleW(wide("user32.dll").as_ptr());
        for step in dpi_awareness_fallback_chain() {
            let done = match step {
                DpiAwarenessStep::Context(context) => {
                    if user32.is_null() {
                        false
                    } else {
                        let proc =
                            GetProcAddress(user32, b"SetProcessDpiAwarenessContext\0".as_ptr());
                        if proc.is_null() {
                            false
                        } else {
                            let set_context: unsafe extern "system" fn(isize) -> i32 =
                                std::mem::transmute(proc);
                            set_context(context) != 0
                        }
                    }
                }
                DpiAwarenessStep::ShcorePerMonitor => {
                    let shcore = LoadLibraryExW(
                        wide("shcore.dll").as_ptr(),
                        null_mut(),
                        LOAD_LIBRARY_SEARCH_SYSTEM32,
                    );
                    if shcore.is_null() {
                        false
                    } else {
                        let proc = GetProcAddress(shcore, b"SetProcessDpiAwareness\0".as_ptr());
                        if proc.is_null() {
                            false
                        } else {
                            let set_awareness: unsafe extern "system" fn(i32) -> i32 =
                                std::mem::transmute(proc);
                            // PROCESS_PER_MONITOR_DPI_AWARE = 2,
                            // HRESULT >= 0 là đạt.
                            set_awareness(2) >= 0
                        }
                    }
                }
                DpiAwarenessStep::SystemAware => {
                    if user32.is_null() {
                        false
                    } else {
                        let proc = GetProcAddress(user32, b"SetProcessDPIAware\0".as_ptr());
                        if proc.is_null() {
                            false
                        } else {
                            let set_aware: unsafe extern "system" fn() -> i32 =
                                std::mem::transmute(proc);
                            set_aware() != 0
                        }
                    }
                }
            };
            if done {
                return;
            }
        }
    }

    /// Nạp Common-Controls 6 (theo dependency trong app.manifest) để
    /// EDIT/BUTTON/STATIC/LISTBOX có chủ đề Windows và
    /// EM_SETCUEBANNER hiện chữ gợi ý: manifest một mình chưa nạp
    /// comctl32. Nạp động chỉ từ System32, giữ handle suốt đời tiến
    /// trình. Thất bại thì bỏ qua: điều khiển vẫn dùng được.
    unsafe fn init_common_controls() {
        const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
        const ICC_STANDARD_CLASSES: u32 = 0x0000_4000;
        #[repr(C)]
        struct InitCommonControlsEx {
            dw_size: u32,
            dw_icc: u32,
        }
        let comctl32 = LoadLibraryExW(
            wide("comctl32.dll").as_ptr(),
            null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
        if comctl32.is_null() {
            return;
        }
        let proc = GetProcAddress(comctl32, b"InitCommonControlsEx\0".as_ptr());
        if proc.is_null() {
            return;
        }
        let init: unsafe extern "system" fn(*const InitCommonControlsEx) -> i32 =
            std::mem::transmute(proc);
        let args = InitCommonControlsEx {
            dw_size: std::mem::size_of::<InitCommonControlsEx>() as u32,
            dw_icc: ICC_STANDARD_CLASSES,
        };
        let _ = init(&args);
    }

    /// QLPM-AI app icon embedded in this .exe as resource ID 1 (see
    /// assets/qlpm-ai.rc). Falls back to the default Windows application
    /// icon if the resource is missing, so the tray/window never ends up
    /// icon-less.
    unsafe fn app_icon(hinst: Hinstance, small: bool) -> *mut c_void {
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

    unsafe fn control(
        parent: Hwnd,
        class: &str,
        text: &str,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        id: usize,
        font: *mut c_void,
    ) -> Hwnd {
        control_ex(parent, class, text, 0, style, x, y, w, h, id, font)
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn control_ex(
        parent: Hwnd,
        class: &str,
        text: &str,
        ex_style: u32,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        id: usize,
        font: *mut c_void,
    ) -> Hwnd {
        let hinst = GetModuleHandleW(null());
        let hwnd = CreateWindowExW(
            ex_style,
            wide(class).as_ptr(),
            wide(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            w,
            h,
            parent,
            id as Hmenu,
            hinst,
            null_mut(),
        );
        if !hwnd.is_null() && !font.is_null() {
            SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
        }
        hwnd
    }

    /// Ô nhập chuẩn: viền lõm WS_EX_CLIENTEDGE (không viền phẳng
    /// WS_BORDER/viền đôi), lề chữ hai bên và chữ gợi ý mờ khi ô
    /// trống — gợi ý phân biệt rõ mã phòng (Bước 2) với mã ghép nối
    /// 6 số (Bước 3) ngay tại ô nhập.
    #[allow(clippy::too_many_arguments)]
    unsafe fn edit_control(
        parent: Hwnd,
        text: &str,
        cue: &str,
        style: u32,
        margin: i32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        id: usize,
        font: *mut c_void,
    ) -> Hwnd {
        let hwnd = control_ex(
            parent,
            "EDIT",
            text,
            WS_EX_CLIENTEDGE,
            WS_TABSTOP | ES_AUTOHSCROLL | style,
            x,
            y,
            w,
            h,
            id,
            font,
        );
        if !hwnd.is_null() {
            // EC_LEFTMARGIN | EC_RIGHTMARGIN, lParam = MAKELONG(m, m).
            SendMessageW(
                hwnd,
                EM_SETMARGINS,
                0x0001 | 0x0002,
                (margin & 0xFFFF) as isize | ((margin & 0xFFFF) as isize) << 16,
            );
            if !cue.is_empty() {
                // wParam TRUE: gợi ý hiện cả khi ô đang có focus,
                // chỉ mất khi thầy bắt đầu gõ.
                SendMessageW(hwnd, EM_SETCUEBANNER, 1, wide(cue).as_ptr() as isize);
            }
        }
        hwnd
    }

    unsafe fn get_text(parent: Hwnd, id: usize) -> String {
        let edit = GetDlgItem(parent, id as i32);
        if edit.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 1024];
        let len = GetWindowTextW(edit, buf.as_mut_ptr(), 1023).max(0) as usize;
        String::from_utf16_lossy(&buf[..len])
    }

    unsafe fn selected_teacher_ip(parent: Hwnd) -> Option<String> {
        let list = GetDlgItem(parent, ID_ROOMLIST as i32);
        if list.is_null() {
            return None;
        }
        let sel = SendMessageW(list, 0x0188, 0, 0); // LB_GETCURSEL
        if sel < 0 {
            return None;
        }
        let mut buf = [0u16; 512];
        let len =
            SendMessageW(list, 0x0189, sel as usize, buf.as_mut_ptr() as isize).max(0) as usize;
        let text = String::from_utf16_lossy(&buf[..len.min(511)]);
        text.rsplit_once(" (")
            .and_then(|(_, rest)| rest.strip_suffix(')'))
            .map(|ip| ip.trim().to_string())
            .filter(|ip| !ip.is_empty())
    }

    unsafe fn set_status(parent: Hwnd, text: &str) {
        let status = GetDlgItem(parent, ID_STATUS as i32);
        if !status.is_null() {
            SetWindowTextW(status, wide(text).as_ptr());
            UpdateWindow(status);
            UpdateWindow(parent);
        }
    }

    unsafe fn set_busy(parent: Hwnd, busy: bool) {
        for id in [
            ID_INSTALL,
            ID_UNINSTALL,
            ID_CLOSE,
            ID_SCAN,
            ID_CHECK,
            ID_MODE_PAIRING,
            ID_MODE_MANUAL,
        ] {
            let btn = GetDlgItem(parent, id as i32);
            if !btn.is_null() {
                EnableWindow(btn, if busy { 0 } else { 1 });
            }
        }
    }

    /// Chế độ đang chọn trên cửa sổ (mặc định ghép nối).
    unsafe fn install_mode(parent: Hwnd) -> GuiInstallMode {
        let manual = GetDlgItem(parent, ID_MODE_MANUAL as i32);
        if !manual.is_null() && SendMessageW(manual, BM_GETCHECK, 0, 0) != 0 {
            GuiInstallMode::ManualPassword
        } else {
            GuiInstallMode::Pairing
        }
    }

    /// Bật/tắt ô nhập theo chế độ: ghép nối thì khóa ô mật khẩu (không
    /// gõ mật khẩu tại máy học sinh), thủ công thì khóa ô mã ghép nối.
    unsafe fn apply_install_mode(parent: Hwnd, mode: GuiInstallMode) {
        let pairing = mode == GuiInstallMode::Pairing;
        SendMessageW(
            GetDlgItem(parent, ID_MODE_PAIRING as i32),
            BM_SETCHECK,
            if pairing { 1 } else { 0 },
            0,
        );
        SendMessageW(
            GetDlgItem(parent, ID_MODE_MANUAL as i32),
            BM_SETCHECK,
            if pairing { 0 } else { 1 },
            0,
        );
        for (id, enabled) in [
            (ID_PAIRING_CODE, pairing),
            (ID_PASSWORD, !pairing),
            (ID_CONFIRM, !pairing),
        ] {
            let edit = GetDlgItem(parent, id as i32);
            if !edit.is_null() {
                EnableWindow(edit, if enabled { 1 } else { 0 });
            }
        }
    }

    unsafe fn message(parent: Hwnd, text: &str, icon: u32) {
        MessageBoxW(
            parent,
            wide(text).as_ptr(),
            wide("QLPM-AI — Cài đặt máy học sinh").as_ptr(),
            icon,
        );
    }

    fn base_cli(dir: &PathBuf) -> Cli {
        Cli {
            dir: Some(dir.clone()),
            ..Cli::default()
        }
    }

    /// Result of a worker-thread job, delivered to the UI thread via
    /// WM_APP_DONE. `dialog` is (text, is_success); `rooms` is set by
    /// the scan job so the UI thread can fill the list box.
    struct WorkerOutcome {
        status: String,
        dialog: Option<(String, bool)>,
        rooms: Option<Vec<diagnostics::HeardRoom>>,
    }

    impl WorkerOutcome {
        fn message(text: String, ok: bool) -> Self {
            Self {
                status: text.clone(),
                dialog: Some((text, ok)),
                rooms: None,
            }
        }
    }

    static BUSY: AtomicBool = AtomicBool::new(false);

    /// Run `job` on a worker thread. The job reports progress through
    /// the callback (posted to the UI thread) and returns the outcome;
    /// buttons stay disabled and the window cannot be closed meanwhile,
    /// so an install is never orphaned half-way.
    unsafe fn spawn_worker<F>(hwnd: Hwnd, job: F)
    where
        F: FnOnce(&dyn Fn(&str)) -> WorkerOutcome + Send + 'static,
    {
        if BUSY.swap(true, Ordering::SeqCst) {
            return;
        }
        set_busy(hwnd, true);
        let hwnd_addr = hwnd as usize;
        std::thread::spawn(move || {
            let progress = move |text: &str| {
                let boxed = Box::into_raw(Box::new(text.to_string()));
                // SAFETY: boxed is reclaimed by the UI thread on
                // WM_APP_PROGRESS, or here if posting fails.
                unsafe {
                    if PostMessageW(hwnd_addr as Hwnd, WM_APP_PROGRESS, 0, boxed as isize) == 0 {
                        drop(Box::from_raw(boxed));
                    }
                }
            };
            let outcome = job(&progress);
            let boxed = Box::into_raw(Box::new(outcome));
            // SAFETY: same ownership hand-off as progress above.
            unsafe {
                if PostMessageW(hwnd_addr as Hwnd, WM_APP_DONE, 0, boxed as isize) == 0 {
                    drop(Box::from_raw(boxed));
                }
            }
        });
    }

    unsafe fn do_scan(hwnd: Hwnd) {
        spawn_worker(hwnd, move |progress| {
            progress("Đang dò các phòng trong mạng LAN, thầy chờ vài giây...");
            let rooms = diagnostics::discover_rooms(std::time::Duration::from_secs(3));
            let status = if rooms.is_empty() {
                "Chưa dò thấy phòng nào. Thầy kiểm tra máy giáo viên đã mở QLPM_AI_Server.exe chưa, hai máy cùng mạng LAN/Wi-Fi chưa, rồi bấm Quét phòng lại. Thầy cũng có thể tự nhập tên phòng và mã phòng ở dưới.".to_string()
            } else {
                format!("Đã dò thấy {} phòng. Thầy nhấp chọn đúng tên phòng, nhập mã phòng do thầy đặt rồi bấm Kiểm tra kết nối hoặc Cài đặt.", rooms.len())
            };
            WorkerOutcome {
                status,
                dialog: None,
                rooms: Some(rooms),
            }
        });
    }

    unsafe fn do_check(hwnd: Hwnd) {
        let room_name = get_text(hwnd, ID_ROOM);
        let code = get_text(hwnd, ID_CODE);
        if room_name.trim().is_empty() || code.trim().is_empty() {
            let e = "Thầy chọn tên phòng và nhập mã phòng trước, rồi bấm Kiểm tra kết nối giúp em.";
            set_status(hwnd, e);
            message(hwnd, e, MB_ICONERROR);
            return;
        }
        let dir = INSTALL_DIR
            .get()
            .cloned()
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData\QLPM-AI"));
        spawn_worker(hwnd, move |progress| {
            progress("Đang kiểm tra kết nối tới máy giáo viên, thầy chờ vài giây...");
            let check = diagnostics::check_connection_detailed(&room_name, &code);
            let since = qlpm_common::agent_status::now_secs().saturating_sub(180);
            let agent_ok = qlpm_common::agent_status::read_agent_status(&dir)
                .map(|st| {
                    st.is_connected_fresh(
                        since,
                        qlpm_common::agent_status::active_console_session_id(),
                    )
                })
                .unwrap_or(false);
            if check.ok && agent_ok {
                WorkerOutcome::message(
                    "Kết nối tốt!\n\nMáy học sinh đang kết nối tới máy giáo viên và phải hiện trên màn hình của thầy.".to_string(),
                    true,
                )
            } else if check.ok {
                // Network + room code are fine; only the real agent is
                // not connected yet (it may still be starting — that is
                // a normal in-between state, not an error to decode).
                WorkerOutcome::message(
                    format!(
                        "Mạng và mã phòng đạt. {}\n\nThầy bấm Cài đặt để khởi chạy lại chương trình máy học sinh.",
                        provisioning::agent_status_summary(&dir)
                    ),
                    false,
                )
            } else {
                WorkerOutcome::message(check.lines.join("\r\n"), false)
            }
        });
    }

    unsafe fn do_install(hwnd: Hwnd) {
        let room_name = get_text(hwnd, ID_ROOM);
        let code = get_text(hwnd, ID_CODE);
        let mode = install_mode(hwnd);
        let pairing_code = get_text(hwnd, ID_PAIRING_CODE);
        let password = get_text(hwnd, ID_PASSWORD);
        let confirm = get_text(hwnd, ID_CONFIRM);
        if let Err(e) =
            validate_gui_form_mode(&room_name, &code, mode, &pairing_code, &password, &confirm)
        {
            set_status(hwnd, &e);
            message(hwnd, &e, MB_ICONERROR);
            return;
        }
        // Dán "123 456" cũng nhận: bỏ khoảng trắng/dấu gạch ngang
        // ngay khi đọc, chỉ gửi mã 6 số thuần đi ghép nối.
        let pairing_code = normalize_pairing_input(&pairing_code).unwrap_or(pairing_code);
        let dir = INSTALL_DIR
            .get()
            .cloned()
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData\QLPM-AI"));
        let selected_ip = selected_teacher_ip(hwnd);
        spawn_worker(hwnd, move |progress| {
            progress("Đang kiểm tra kết nối tới máy giáo viên, thầy chờ vài giây...");
            // Resolve the selected teacher address BEFORE writing config
            // so the agent can fall back to it when UDP discovery later
            // fails. The diagnostic identity itself never counts as the
            // real agent.
            let pre_check = diagnostics::check_connection_detailed(&room_name, &code);
            // Ghép nối: chỉ gửi mã một lần khi mạng + mã phòng đã đạt,
            // để sai phòng/mất mạng không làm mất lượt thử mã. Kiểm tra
            // chẩn đoán không tiêu thụ mã ghép nối.
            if mode == GuiInstallMode::Pairing && !pre_check.ok {
                let text = format!(
                    "Chưa ghép nối được nên mã ghép nối vẫn còn nguyên.\n\n{}\n\nThầy sửa theo hướng dẫn trên rồi bấm Cài đặt lại (mã còn hiệu lực khoảng 10 phút kể từ lúc tạo).",
                    pre_check.lines.join("\r\n")
                );
                return WorkerOutcome::message(text, false);
            }
            let mut cli = base_cli(&dir);
            cli.install = true;
            // GUI verifies the real agent itself below; CLI --start-now
            // would duplicate the wait and hide the step-by-step result.
            cli.start_now = false;
            cli.room = Some(diagnostics::room_key_from_input(&room_name, &code));
            match mode {
                GuiInstallMode::Pairing => {
                    progress("Đang ghép nối với máy giáo viên bằng mã 6 số một lần...");
                    cli.pairing_code = Some(pairing_code);
                    cli.pairing_teacher_addr = pre_check
                        .teacher_addr
                        .clone()
                        .or_else(|| selected_ip.clone().map(|ip| format!("{ip}:45450")));
                }
                GuiInstallMode::ManualPassword => {
                    cli.password = Some(password);
                }
            }
            cli.server = Some("AUTO".to_string());
            cli.last_teacher_ip = pre_check.teacher_ip.clone().or(selected_ip);
            let install_started_at = qlpm_common::agent_status::now_secs().saturating_sub(1);
            progress("Đang cài đặt máy học sinh, thầy chờ vài giây...");
            let code_rc = run_install(&cli, dir.clone());
            if code_rc != 0 {
                let text = if mode == GuiInstallMode::Pairing {
                    "Ghép nối/cài đặt chưa thành công.\n\nThầy thử:\n1. Trên máy giáo viên, tạo mã ghép nối mới (Cài đặt > Mật khẩu GV & ghép nối) — mã cũ có thể đã hết hạn, đã dùng hoặc nhập sai quá nhiều lần.\n2. Kiểm tra tên phòng và mã phòng đã đúng chưa, hai máy cùng mạng LAN.\n3. Nhập mã mới trên máy học sinh rồi bấm Cài đặt lại.\n\nNếu vẫn lỗi, thầy chụp màn hình này gửi hỗ trợ.".to_string()
                } else {
                    "Cài đặt chưa thành công.\n\nThầy thử:\n1. Đóng cửa sổ này, bấm chuột phải vào CaiDat_QLPM_AI.exe, chọn Run as administrator và bấm Yes.\n2. Kiểm tra MayTram.exe nằm cùng thư mục với bộ cài.\n3. Bấm Cài đặt lại.\n\nNếu vẫn lỗi, thầy chụp màn hình này gửi hỗ trợ.".to_string()
                };
                return WorkerOutcome {
                    status: format!(
                        "{text}\r\n\r\nNhật ký cài đặt: {}",
                        dir.join(provisioning::LOG_FILE_NAME).display()
                    ),
                    dialog: Some((text, false)),
                    rooms: None,
                };
            }
            // Only a fresh authenticated status from the real agent in
            // this desktop session counts as success. A MayTram process
            // existing (watchdog parent, wrong session, worker looping
            // on discovery) previously produced a false "kết nối tốt"
            // while the teacher grid stayed 0/0.
            progress("Đã cài đặt. Đang chờ chương trình máy học sinh kết nối tới máy giáo viên, có thể mất khoảng nửa phút...");
            let agent_result = provisioning::ensure_agent_connected(&dir, install_started_at);
            // Say plainly when only one auto-start path registered,
            // instead of leaving a WARN buried in the log.
            let autostart_note = match provisioning::autostart_status() {
                (false, true) => "\n\nLưu ý: lịch tự khởi động chưa đăng ký được; máy vẫn tự chạy khi đăng nhập bằng cách dự phòng. Thầy nên bấm Cài đặt lại bằng quyền quản trị khi có dịp.",
                (true, false) => "\n\nLưu ý: cách tự khởi động dự phòng chưa đăng ký được; lịch tự khởi động chính vẫn hoạt động.",
                _ => "",
            };
            match agent_result {
                Ok(_) => WorkerOutcome::message(
                    if mode == GuiInstallMode::Pairing {
                        format!("Cài đặt thành công!\n\nMáy học sinh đã ghép nối và kết nối tới máy giáo viên, sẽ hiện trên màn hình của thầy.\nMật khẩu bảo vệ do thầy đặt trên máy giáo viên; tại máy học sinh không cần ghi nhớ thêm mật khẩu nào.{autostart_note}")
                    } else {
                        format!("Cài đặt thành công!\n\nMáy học sinh đã kết nối tới máy giáo viên và sẽ hiện trên màn hình của thầy.\nHãy ghi nhớ mật khẩu giáo viên vừa đặt.{autostart_note}")
                    },
                    true,
                ),
                Err(e) => {
                    let text = if pre_check.ok {
                        format!("{e}{autostart_note}")
                    } else {
                        format!("Đã cài đặt, nhưng máy chưa kết nối được tới máy giáo viên nên chưa hiện trên màn hình của thầy.\n\nThầy kiểm tra:\n1. Máy giáo viên đã mở QLPM-AI chưa.\n2. Hai máy có cùng mạng LAN/Wi-Fi không.\n3. Tên phòng và mã phòng đã đúng chưa.\n\nSau đó thầy bấm Cài đặt lại.{autostart_note}")
                    };
                    WorkerOutcome::message(text, false)
                }
            }
        });
    }

    unsafe fn do_uninstall(hwnd: Hwnd) {
        // Gỡ cài đặt luôn cần mật khẩu hiện tại của máy này: chuyển sang
        // chế độ thủ công để thầy gõ mật khẩu (mã ghép nối không dùng
        // để gỡ cài đặt).
        if install_mode(hwnd) == GuiInstallMode::Pairing {
            apply_install_mode(hwnd, GuiInstallMode::ManualPassword);
            let e = "Gỡ cài đặt cần mật khẩu giáo viên hiện tại của máy này. Em đã chuyển sang chế độ nhập mật khẩu thủ công: thầy nhập mật khẩu vào ô mật khẩu rồi bấm Gỡ cài đặt lại giúp em.";
            set_status(hwnd, e);
            message(hwnd, e, MB_ICONINFORMATION);
            SetFocus(GetDlgItem(hwnd, ID_PASSWORD as i32));
            return;
        }
        let password = get_text(hwnd, ID_PASSWORD);
        if password.is_empty() {
            let e = "Hãy nhập mật khẩu giáo viên vào ô mật khẩu rồi bấm Gỡ cài đặt.";
            set_status(hwnd, e);
            message(hwnd, e, MB_ICONERROR);
            return;
        }
        let dir = INSTALL_DIR
            .get()
            .cloned()
            .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData\QLPM-AI"));
        spawn_worker(hwnd, move |progress| {
            progress("Đang gỡ cài đặt và hoàn nguyên cài đặt hệ thống, thầy chờ vài giây...");
            let mut cli = base_cli(&dir);
            cli.uninstall = true;
            cli.password = Some(password);
            if run_uninstall(&cli, dir) == 0 {
                WorkerOutcome::message(
                    "Đã gỡ cài đặt QLPM-AI khỏi máy này và hoàn nguyên cài đặt hệ thống."
                        .to_string(),
                    true,
                )
            } else {
                WorkerOutcome::message(
                    "Gỡ cài đặt chưa thành công. Mật khẩu giáo viên có thể chưa đúng; hãy nhập lại rồi thử lại.".to_string(),
                    false,
                )
            }
        });
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        match msg {
            WM_CTLCOLORSTATIC => {
                // Tô màu dải tiêu đề, nhãn bước và chữ gợi ý; nền trả về
                // khớp vùng chứa để chữ không bị hộp trắng quanh.
                let hdc = w_param as *mut c_void;
                let id = GetDlgCtrlID(l_param as Hwnd) as usize;
                SetBkMode(hdc, 1); // TRANSPARENT
                let (text_color, bg) = match id {
                    ID_HEADER_BG | ID_HEADER_TITLE | ID_HEADER_SUB => {
                        (COLOR_WHITE, brush(&BRUSH_HEADER, COLOR_HEADER))
                    }
                    ID_HEADER_STRIPE => (COLOR_ACCENT, brush(&BRUSH_ACCENT, COLOR_ACCENT)),
                    ID_STEP1 | ID_STEP2 | ID_STEP3 => (COLOR_HEADING, brush(&BRUSH_BG, COLOR_BG)),
                    ID_PAIRING_HINT => (COLOR_MUTED, brush(&BRUSH_BG, COLOR_BG)),
                    _ => (COLOR_TEXT, brush(&BRUSH_BG, COLOR_BG)),
                };
                SetTextColor(hdc, text_color);
                bg as isize
            }
            WM_CTLCOLOREDIT => {
                let hdc = w_param as *mut c_void;
                SetTextColor(hdc, COLOR_TEXT);
                brush(&BRUSH_CARD, COLOR_CARD) as isize
            }
            WM_DRAWITEM => {
                // Nút chính xanh dầu chữ trắng đậm; nút phụ trắng viền
                // xanh; nút bị khóa xám. Vẫn giữ vòng focus cho bàn phím.
                let item = &*(l_param as *const DrawItemStruct);
                let enabled = IsWindowEnabled(item.hwnd_item) != 0;
                let primary = item.ctl_id as usize == ID_INSTALL;
                let (bg, border, text_color) = if !enabled {
                    (
                        brush(&BRUSH_DISABLED, COLOR_DISABLED_BG),
                        brush(&BRUSH_DISABLED, COLOR_DISABLED_BG),
                        COLOR_MUTED,
                    )
                } else if primary {
                    (
                        brush(&BRUSH_PRIMARY, COLOR_PRIMARY),
                        brush(&BRUSH_PRIMARY_BORDER, COLOR_PRIMARY_BORDER),
                        COLOR_WHITE,
                    )
                } else {
                    (
                        brush(&BRUSH_CARD, COLOR_CARD),
                        brush(&BRUSH_PRIMARY_BORDER, COLOR_PRIMARY_BORDER),
                        COLOR_HEADING,
                    )
                };
                FillRect(item.hdc, &item.rc_item, bg);
                FrameRect(item.hdc, &item.rc_item, border);
                let font = if primary {
                    *FONT_BUTTON_BOLD.get().unwrap_or(&0) as *mut c_void
                } else {
                    *FONT_BUTTON.get().unwrap_or(&0) as *mut c_void
                };
                if !font.is_null() {
                    SelectObject(item.hdc, font);
                }
                SetBkMode(item.hdc, 1);
                SetTextColor(item.hdc, text_color);
                let mut buf = [0u16; 128];
                let len = GetWindowTextW(item.hwnd_item, buf.as_mut_ptr(), 127).max(0) as i32;
                let mut rc = item.rc_item;
                // DT_CENTER | DT_VCENTER | DT_SINGLELINE
                DrawTextW(
                    item.hdc,
                    buf.as_ptr(),
                    len,
                    &mut rc,
                    0x0001 | 0x0004 | 0x0020,
                );
                const ODS_FOCUS: u32 = 0x0010;
                if item.item_state & ODS_FOCUS != 0 {
                    let focus = Rect {
                        left: item.rc_item.left + 3,
                        top: item.rc_item.top + 3,
                        right: item.rc_item.right - 3,
                        bottom: item.rc_item.bottom - 3,
                    };
                    DrawFocusRect(item.hdc, &focus);
                }
                1
            }
            WM_APP_PROGRESS => {
                // SAFETY: l_param is the Box<String> from spawn_worker.
                let text = unsafe { Box::from_raw(l_param as *mut String) };
                set_status(hwnd, &text);
                0
            }
            WM_APP_DONE => {
                // SAFETY: l_param is the Box<WorkerOutcome> from spawn_worker.
                let outcome = unsafe { Box::from_raw(l_param as *mut WorkerOutcome) };
                BUSY.store(false, Ordering::SeqCst);
                set_busy(hwnd, false);
                if let Some(rooms) = &outcome.rooms {
                    let list = GetDlgItem(hwnd, ID_ROOMLIST as i32);
                    SendMessageW(list, 0x0184, 0, 0); // LB_RESETCONTENT
                    for room in rooms {
                        let text = if room.teacher_label.trim().is_empty() {
                            format!("{} ({})", room.room_name, room.teacher_ip)
                        } else {
                            format!(
                                "{} — máy GV {} ({})",
                                room.room_name, room.teacher_label, room.teacher_ip
                            )
                        };
                        SendMessageW(list, 0x0180, 0, wide(&text).as_ptr() as isize);
                        // LB_ADDSTRING
                    }
                    // Chỉ tự chọn khi đúng một phòng; nhiều phòng
                    // (kể cả trùng tên) thầy nhấp chọn đúng dòng.
                    if rooms.len() == 1 {
                        let first = &rooms[0];
                        SendMessageW(list, 0x0186, 0, 0); // LB_SETCURSEL
                        SetWindowTextW(
                            GetDlgItem(hwnd, ID_ROOM as i32),
                            wide(&first.room_name).as_ptr(),
                        );
                    }
                }
                set_status(hwnd, &outcome.status);
                if let Some((text, ok)) = &outcome.dialog {
                    message(
                        hwnd,
                        text,
                        if *ok {
                            MB_ICONINFORMATION
                        } else {
                            MB_ICONERROR
                        },
                    );
                }
                0
            }
            WM_COMMAND => {
                match w_param & 0xFFFF {
                    ID_MODE_PAIRING => apply_install_mode(hwnd, GuiInstallMode::Pairing),
                    ID_MODE_MANUAL => apply_install_mode(hwnd, GuiInstallMode::ManualPassword),
                    ID_INSTALL => do_install(hwnd),
                    ID_SCAN => do_scan(hwnd),
                    ID_CHECK => do_check(hwnd),
                    ID_ROOMLIST => {
                        if (w_param >> 16) & 0xFFFF == LBN_SELCHANGE {
                            let list = GetDlgItem(hwnd, ID_ROOMLIST as i32);
                            let sel = SendMessageW(list, 0x0188, 0, 0);
                            if sel >= 0 {
                                let mut buf = [0u16; 512];
                                let len = SendMessageW(
                                    list,
                                    0x0189,
                                    sel as usize,
                                    buf.as_mut_ptr() as isize,
                                )
                                .max(0) as usize;
                                let text = String::from_utf16_lossy(&buf[..len.min(511)]);
                                let name = text
                                    .rsplit_once(" (")
                                    .map(|(n, _)| n.to_string())
                                    .unwrap_or(text);
                                SetWindowTextW(
                                    GetDlgItem(hwnd, ID_ROOM as i32),
                                    wide(&name).as_ptr(),
                                );
                            }
                        }
                    }
                    ID_UNINSTALL => do_uninstall(hwnd),
                    ID_CLOSE => {
                        if BUSY.load(Ordering::SeqCst) {
                            set_status(hwnd, "Đang xử lý, thầy chờ xong rồi đóng cửa sổ giúp em.");
                        } else {
                            DestroyWindow(hwnd);
                        }
                    }
                    _ => {}
                }
                0
            }
            WM_CLOSE => {
                if BUSY.load(Ordering::SeqCst) {
                    set_status(hwnd, "Đang xử lý, thầy chờ xong rồi đóng cửa sổ giúp em.");
                } else {
                    DestroyWindow(hwnd);
                }
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, w_param, l_param),
        }
    }

    /// Relaunch elevated through UAC. Returns true when the elevated copy
    /// was started (this unelevated copy should exit).
    fn relaunch_elevated() -> bool {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        // SAFETY: ShellExecuteW with "runas" verb shows the UAC prompt.
        unsafe {
            let rc = ShellExecuteW(
                null_mut(),
                wide("runas").as_ptr(),
                wide(&exe.to_string_lossy()).as_ptr(),
                wide("--gui").as_ptr(),
                null(),
                SW_SHOWNORMAL,
            );
            rc > 32
        }
    }

    pub fn run(dir: PathBuf) -> i32 {
        // DPI awareness + Common-Controls TRƯỚC mọi cửa sổ/hộp thoại
        // của bộ cài (kể cả khi UAC bị từ chối rồi vẫn hiện cửa sổ).
        unsafe { init_ui_once() };
        if !is_elevated() {
            if relaunch_elevated() {
                return 0;
            }
            // UAC declined: still show the window so the teacher sees why
            // installation cannot proceed, instead of a flashing console.
        }
        let _ = INSTALL_DIR.set(dir.clone());
        let existing = provisioning::read_existing_install(&dir);
        // SAFETY: standard Win32 window creation on this thread; message
        // loop below owns the window until WM_DESTROY.
        unsafe {
            let hinst = GetModuleHandleW(null());
            let class_name = wide("QLPM_InstallerGuiClass");
            let wc = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32,
                style: 0,
                lpfn_wnd_proc: Some(wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: hinst,
                h_icon: app_icon(hinst, false),
                h_cursor: LoadCursorW(null_mut(), 32512usize as *const u16),
                hbr_background: brush(&BRUSH_BG, COLOR_BG),
                lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(),
                h_icon_sm: app_icon(hinst, true),
            };
            if RegisterClassExW(&wc) == 0 {
                return 1;
            }
            let (w, h) = (620, 820);
            let x = (GetSystemMetrics(0) - w) / 2;
            let y = ((GetSystemMetrics(1) - h) / 2).max(0);
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                wide("QLPM-AI — Cài đặt máy học sinh").as_ptr(),
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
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
                return 1;
            }
            let font = make_font(-16, 400);
            let font_bold = make_font(-17, 700);
            let font_title = make_font(-30, 700);
            let font_sub = make_font(-16, 400);
            let font_code = make_font(-26, 700);
            let _ = FONT_BUTTON.set(make_font(-16, 600) as usize);
            let _ = FONT_BUTTON_BOLD.set(make_font(-17, 700) as usize);
            // Dải tiêu đề xanh dầu + vạch vàng, đồng bộ giao diện giáo viên.
            control(hwnd, "STATIC", "", 0, 0, 0, w, 86, ID_HEADER_BG, font);
            control(
                hwnd,
                "STATIC",
                "QLPM-AI",
                0,
                28,
                10,
                300,
                40,
                ID_HEADER_TITLE,
                font_title,
            );
            control(
                hwnd,
                "STATIC",
                "Cài đặt máy học sinh — chọn phòng, nhập mã 4 ký tự",
                0,
                28,
                52,
                560,
                24,
                ID_HEADER_SUB,
                font_sub,
            );
            control(hwnd, "STATIC", "", 0, 0, 86, w, 5, ID_HEADER_STRIPE, font);
            let label = |text: &str, y: i32, height: i32| {
                control(hwnd, "STATIC", text, 0, 28, y, 564, height, 0, font)
            };
            let step = |text: &str, y: i32, id: usize| {
                control(hwnd, "STATIC", text, 0, 28, y, 564, 26, id, font_bold)
            };
            step("Bước 1 · Chọn phòng trong mạng LAN", 104, ID_STEP1);
            control_ex(
                hwnd,
                "LISTBOX",
                "",
                WS_EX_CLIENTEDGE,
                WS_TABSTOP | WS_VSCROLL,
                28,
                132,
                404,
                58,
                ID_ROOMLIST,
                font,
            );
            control(
                hwnd,
                "BUTTON",
                "Quét phòng",
                WS_TABSTOP | BS_OWNERDRAW,
                444,
                132,
                148,
                42,
                ID_SCAN,
                font,
            );
            label(
                "Tên phòng (tự điền khi chọn ở danh sách trên, hoặc thầy tự nhập):",
                196,
                22,
            );
            let room_edit = edit_control(
                hwnd,
                "",
                "Ví dụ: Phòng Tin học 1",
                0,
                8,
                28,
                220,
                564,
                32,
                ID_ROOM,
                font,
            );
            step(
                "Bước 2 · Mã phòng (mã dài thầy tự đặt khi thiết lập phòng)",
                262,
                ID_STEP2,
            );
            edit_control(
                hwnd,
                "",
                "Mã phòng đúng 4 ký tự thầy đã đặt trên máy giáo viên",
                ES_PASSWORD,
                8,
                28,
                290,
                564,
                32,
                ID_CODE,
                font,
            );
            step(
                "Bước 3 · Tự kết nối bằng mã phòng (không cần nhập thêm)",
                332,
                ID_STEP3,
            );
            control(
                hwnd,
                "BUTTON",
                "Tự vào phòng bằng mã phòng 4 ký tự ở Bước 2 (khuyến nghị)",
                WS_TABSTOP | WS_GROUP | BS_AUTORADIOBUTTON,
                28,
                360,
                564,
                26,
                ID_MODE_PAIRING,
                font,
            );
            // Không ES_NUMBER + giới hạn 7 ký tự: dán nguyên dạng
            // hiển thị "123 456" (6 số + 1 khoảng trắng) vẫn nhận;
            // khoảng trắng được bỏ khi đọc (normalize_pairing_input).
            let pairing_edit = edit_control(
                hwnd,
                "",
                "123 456",
                ES_CENTER,
                4,
                28,
                388,
                220,
                44,
                ID_PAIRING_CODE,
                font_code,
            );
            SendMessageW(pairing_edit, EM_SETLIMITTEXT, 7, 0);
            control(
                hwnd,
                "STATIC",
                "Để trống ô này: đúng phòng, đúng mã 4 ký tự là tự vào. Chỉ nhập mã 6 số nếu thầy muốn dùng cách cũ.",
                0,
                262,
                388,
                330,
                52,
                ID_PAIRING_HINT,
                font,
            );
            control(
                hwnd,
                "BUTTON",
                "Nhập mật khẩu thủ công (dự phòng khi không ghép nối được)",
                WS_TABSTOP | BS_AUTORADIOBUTTON,
                28,
                440,
                564,
                26,
                ID_MODE_MANUAL,
                font,
            );
            label(
                "Mật khẩu giáo viên (từ 10 ký tự, hiện dấu * khi gõ) — chỉ khi nhập thủ công:",
                468,
                22,
            );
            edit_control(
                hwnd,
                "",
                "Mật khẩu giáo viên (ít nhất 10 ký tự)",
                ES_PASSWORD,
                8,
                28,
                492,
                564,
                32,
                ID_PASSWORD,
                font,
            );
            label("Nhập lại mật khẩu giáo viên để xác nhận:", 530, 22);
            edit_control(
                hwnd,
                "",
                "Nhập lại đúng mật khẩu giáo viên ở trên",
                ES_PASSWORD,
                8,
                28,
                554,
                564,
                32,
                ID_CONFIRM,
                font,
            );
            control(
                hwnd,
                "BUTTON",
                "CÀI ĐẶT",
                WS_TABSTOP | BS_OWNERDRAW,
                28,
                600,
                180,
                46,
                ID_INSTALL,
                font_bold,
            );
            control(
                hwnd,
                "BUTTON",
                "Kiểm tra kết nối",
                WS_TABSTOP | BS_OWNERDRAW,
                220,
                600,
                190,
                46,
                ID_CHECK,
                font,
            );
            control(
                hwnd,
                "BUTTON",
                "Gỡ cài đặt",
                WS_TABSTOP | BS_OWNERDRAW,
                422,
                600,
                170,
                46,
                ID_UNINSTALL,
                font,
            );
            let initial_status = if !is_elevated() {
                "Chương trình chưa có quyền quản trị. Hãy đóng cửa sổ này, bấm chuột phải vào CaiDat_QLPM_AI.exe và chọn \"Run as administrator\", hoặc nhấp đúp lại và bấm Yes ở hộp thoại xin quyền."
            } else if existing.is_some() {
                "Máy này đã cài QLPM-AI trước đó. Chọn đúng tên phòng, nhập mã phòng, rồi ghép nối bằng mã 6 số mới (hoặc nhập mật khẩu thủ công) và bấm CÀI ĐẶT để cập nhật. Nếu máy giáo viên vừa đổi mã phòng/mật khẩu, ghép nối lại bằng mã mới. Gỡ cài đặt cần mật khẩu hiện tại của máy này."
            } else {
                "Sẵn sàng cài đặt. Bấm Quét phòng, chọn tên phòng, nhập mã phòng do thầy đặt, tạo mã ghép nối 6 số trên máy giáo viên rồi nhập vào Bước 3 và bấm CÀI ĐẶT. Hai máy cần cùng mạng LAN."
            };
            let status_edit = control_ex(
                hwnd,
                "EDIT",
                initial_status,
                WS_EX_CLIENTEDGE,
                ES_MULTILINE | ES_READONLY | WS_VSCROLL,
                28,
                658,
                564,
                86,
                ID_STATUS,
                font,
            );
            if !status_edit.is_null() {
                // Lề chữ 8px cho ô trạng thái nhiều dòng.
                SendMessageW(status_edit, EM_SETMARGINS, 0x0001 | 0x0002, 8 | (8 << 16));
            }
            control(
                hwnd,
                "BUTTON",
                "Đóng",
                WS_TABSTOP | BS_OWNERDRAW,
                442,
                752,
                150,
                38,
                ID_CLOSE,
                font,
            );
            apply_install_mode(hwnd, GuiInstallMode::Pairing);
            ShowWindow(hwnd, SW_SHOWNORMAL);
            UpdateWindow(hwnd);
            SetFocus(room_edit);
            let mut msg = Msg::default();
            loop {
                let rc = GetMessageW(&mut msg, null_mut(), 0, 0);
                if rc <= 0 {
                    break;
                }
                if IsDialogMessageW(hwnd, &mut msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpi_fallback_chain_is_v2_then_per_monitor_then_shcore_then_system() {
        assert_eq!(
            dpi_awareness_fallback_chain(),
            [
                DpiAwarenessStep::Context(-4),
                DpiAwarenessStep::Context(-3),
                DpiAwarenessStep::ShcorePerMonitor,
                DpiAwarenessStep::SystemAware,
            ]
        );
    }

    #[test]
    fn gui_form_validation() {
        // Thủ công: như trước.
        assert!(validate_gui_form(
            "Phòng Tin học 1",
            "phongtin1-2026",
            "matkhau123",
            "matkhau123"
        )
        .is_ok());
        assert!(validate_gui_form("", "phongtin1-2026", "matkhau123", "matkhau123").is_err());
        assert!(validate_gui_form("Phòng Tin học 1", "nga", "matkhau123", "matkhau123").is_err());
        assert!(validate_gui_form("Phòng Tin học 1", "phongtin1-2026", "ngan", "ngan").is_err());
        assert!(validate_gui_form(
            "Phòng Tin học 1",
            "phongtin1-2026",
            "matkhau123",
            "matkhau124"
        )
        .is_err());
        // Ghép nối: chỉ cần tên phòng + mã phòng + mã 6 số, không mật khẩu.
        assert!(validate_gui_form_mode(
            "Phòng Tin học 1",
            "phongtin1-2026",
            GuiInstallMode::Pairing,
            "123456",
            "",
            ""
        )
        .is_ok());
        assert!(validate_gui_form_mode(
            "Phòng Tin học 1",
            "phongtin1-2026",
            GuiInstallMode::Pairing,
            "123 456",
            "",
            ""
        )
        .is_ok());
        // Để trống mã ghép nối = tự vào bằng mã phòng 4 ký tự.
        assert!(validate_gui_form_mode(
            "Phòng Tin học 1",
            "A1B2",
            GuiInstallMode::Pairing,
            "",
            "",
            ""
        )
        .is_ok());
        for bad_code in ["12345", "1234567", "abcdef"] {
            assert!(validate_gui_form_mode(
                "Phòng Tin học 1",
                "phongtin1-2026",
                GuiInstallMode::Pairing,
                bad_code,
                "",
                ""
            )
            .is_err());
        }
        // Dán mã ghép nối dạng hiển thị: bỏ khoảng trắng/gạch ngang.
        assert_eq!(normalize_pairing_input("123 456").unwrap(), "123456");
        assert_eq!(normalize_pairing_input("123-456").unwrap(), "123456");
        assert_eq!(normalize_pairing_input(" 000 001 ").unwrap(), "000001");
        assert!(normalize_pairing_input("123 45").is_err());
        assert!(normalize_pairing_input("abcdef").is_err());
        // Ghép nối vẫn bắt buộc mã phòng hợp lệ.
        assert!(validate_gui_form_mode(
            "Phòng Tin học 1",
            "nga",
            GuiInstallMode::Pairing,
            "123456",
            "",
            ""
        )
        .is_err());
    }
}
