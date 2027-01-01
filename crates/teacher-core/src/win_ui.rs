//! Click-only Windows UI for the teacher server: first-run room setup
//! window (room name + teacher-chosen room code), a real application
//! window (WebView2 embedded in our own Win32 window, app icon and
//! title — double-clicking the .exe does NOT open a browser), and a
//! system-tray icon so the server keeps running in the background when
//! the window is closed (teacher feedback 26-27/12/2026).
//!
//! Only when Microsoft Edge WebView2 Runtime is missing does the app
//! fall back to the tray + default browser, with a clear Vietnamese
//! notice. `--serve` console mode for technicians is unchanged.
//!
//! Tray rule contrast: on the *teacher* machine a plain click (left or
//! right) opens the tray menu — no modifier keys. The Ctrl+Shift+click
//! gate exists only on student machines, so students cannot open the
//! agent menu.

#[cfg(not(windows))]
pub fn room_setup_window(_legacy: bool) -> Option<(String, String)> {
    None
}

/// Nhắc khóa khi Thoát hẳn chương trình giáo viên (menu khay hệ
/// thống). Đóng cửa sổ chỉ ẩn xuống khay, máy chủ vẫn chạy nên không
/// nhắc ở đường đó. `warning` trả nội dung nhắc khi còn khóa tạm
/// thời (màn hình/Internet/USB) hoặc khóa mặc định đang mở tạm thời,
/// `None` khi không còn gì để nhắc. `unlock_and_restore` mở khóa tạm
/// thời và khóa lại mặc định; lỗi/chưa mở hết thì không Thoát, giáo
/// viên chọn lại Thoát rồi giữ nguyên nếu vẫn muốn dừng.
#[derive(Clone)]
pub struct QuitLockGuard {
    pub warning: std::sync::Arc<dyn Fn() -> Option<String> + Send + Sync>,
    pub unlock_and_restore: std::sync::Arc<dyn Fn() -> Result<(), String> + Send + Sync>,
}

#[cfg(not(windows))]
pub fn run_tray(
    _room_name: std::sync::Arc<std::sync::Mutex<String>>,
    _http_port: u16,
    _tcp_port: u16,
    _udp_port: u16,
    _quit_guard: Option<QuitLockGuard>,
) {
}

/// Ký tự không bao giờ có trong URL WebView/trình duyệt đã chuẩn hóa
/// mà QLPM tự mở: khoảng trắng, điều khiển (kể cả tab/xuống dòng dùng
/// để giấu scheme kiểu `java<TAB>script:`), gạch chéo ngược (UNC /
/// đường dẫn Windows), dấu nháy kép, backtick và `<`/`>` (phá vỡ
/// ngữ cảnh thuộc tính HTML/shell nếu URL bị chèn vào đâu đó). URL
/// hợp lệ chứa các ký tự này luôn ở dạng percent-encode (`%22`...).
fn url_has_forbidden_chars(url: &str) -> bool {
    url.chars()
        .any(|c| c.is_control() || matches!(c, ' ' | '\\' | '"' | '`' | '<' | '>'))
}

/// True only for the exact local app origin `http://127.0.0.1:<port>`
/// (mặc định 8787) followed by end-of-URL, `/`, `?` or `#`. Phân tích
/// chặt theo thành phần, không dùng tiền tố chuỗi: các dạng như
/// `http://127.0.0.1:8787@evil.example` (userinfo),
/// `http://127.0.0.1:87870`, `http://127.0.0.1:8787.evil.example`,
/// dấu gạch chéo ngược, dấu nháy hay khoảng trắng/ký tự điều khiển
/// đều bị loại, nên trang lạ không thể giả danh giao diện cục bộ
/// trong cửa sổ app.
///
/// Cổng 80 là trường hợp biên: WebView/trình duyệt chuẩn hóa bỏ cổng
/// mặc định của http, nên khi máy giáo viên chạy cổng 80, URL điều
/// hướng thật là `http://127.0.0.1/...` không cổng — vẫn phải nhận là
/// giao diện cục bộ, nếu không cửa sổ app tự đẩy giao diện của mình
/// ra trình duyệt ngoài. Cổng viết thừa số 0 đầu (`:080`, `:08787`)
/// cũng được so theo giá trị số.
pub fn is_local_app_url(url: &str, http_port: u16) -> bool {
    if http_port == 0 || url_has_forbidden_chars(url) {
        return false;
    }
    let Some(rest) = strip_scheme(url, "http") else {
        return false;
    };
    let Some(after_host) = rest.strip_prefix("127.0.0.1") else {
        return false;
    };
    // Sau host chỉ được là hết URL, / ? # (cổng mặc định 80 bị bỏ),
    // hoặc :<cổng đúng giá trị> rồi hết URL / ? #.
    let tail = if let Some(port_and_tail) = after_host.strip_prefix(':') {
        let digits_len = port_and_tail
            .bytes()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits_len == 0 {
            return false;
        }
        let (port, tail) = port_and_tail.split_at(digits_len);
        if port.parse::<u32>().ok() != Some(u32::from(http_port)) {
            return false;
        }
        tail
    } else {
        if http_port != 80 {
            return false;
        }
        after_host
    };
    tail.is_empty() || tail.starts_with(['/', '?', '#'])
}

/// Bỏ tiền tố `<scheme>://` (không phân biệt hoa/thường); `None` nếu
/// URL không bắt đầu đúng scheme đó.
fn strip_scheme<'a>(url: &'a str, scheme: &str) -> Option<&'a str> {
    let (head, rest) = url.split_once("://")?;
    head.eq_ignore_ascii_case(scheme).then_some(rest)
}

/// True only for external `http://`/`https://` URLs that are safe to
/// hand to the shell/browser: host thật (không rỗng, không userinfo
/// `@`, cổng nếu có phải là số hợp lệ 1..=65535 — cổng mặc định viết
/// tường minh `:80`/`:443` vẫn hợp lệ), IPv6 phải trong ngoặc vuông
/// và parse được thật, không khoảng trắng/ký tự điều khiển/gạch chéo
/// ngược/dấu nháy kép. Mọi scheme khác (`file:`, `ms-msdt:`,
/// `javascript:`, UNC `\\\\server\\share`, đường dẫn cục bộ...) đều bị
/// chặn, không bao giờ đưa cho ShellExecute.
pub fn is_safe_external_url(url: &str) -> bool {
    if url.is_empty() || url.starts_with("\\\\") || url_has_forbidden_chars(url) {
        return false;
    }
    let Some(rest) = strip_scheme(url, "http").or_else(|| strip_scheme(url, "https")) else {
        return false;
    };
    // Authority kết thúc ở /, ? hoặc # đầu tiên.
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    // Tách cổng: [IPv6]:port hoặc host:port.
    let (host, port) = if let Some(close) = authority.find(']') {
        if !authority.starts_with('[') {
            return false;
        }
        let (host, tail) = authority.split_at(close + 1);
        match tail.strip_prefix(':') {
            Some(port) => (host, Some(port)),
            None if tail.is_empty() => (host, None),
            None => return false,
        }
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    if let Some(port) = port {
        if port.is_empty()
            || !port.chars().all(|c| c.is_ascii_digit())
            || port
                .parse::<u32>()
                .map(|p| p == 0 || p > 65_535)
                .unwrap_or(true)
        {
            return false;
        }
    }
    // Host IPv6: bắt buộc ngoặc vuông + parse được thành địa chỉ thật
    // (`[::1]`, `[2001:db8::1]`); `[gggg::1]`, `[::: ]`, zone-id
    // `[fe80::1%25eth0]` hay IPv6 không ngoặc (`http://::1/`, dấu `:`
    // thừa trong host thường) đều bị loại thay vì đoán mò rồi đưa
    // cho ShellExecute tự diễn giải.
    if let Some(ipv6) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        return ipv6.parse::<std::net::Ipv6Addr>().is_ok();
    }
    if host.contains(['[', ']', ':']) {
        return false;
    }
    // Host toàn số + dấu chấm phải là IPv4 thật (`999.1.1.1` không
    // phải tên miền để trình duyệt tự suy diễn thành địa chỉ khác).
    if host.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return host.parse::<std::net::Ipv4Addr>().is_ok();
    }
    !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '.' | '_'))
        && !host.starts_with(['.', '-'])
        && !host.ends_with(['.', '-'])
        && !host.contains("..")
}

/// Title of the application window: app name + active room when known.
pub fn app_window_title(room_name: &str) -> String {
    let room = room_name.trim();
    if room.is_empty() {
        "QLPM-AI — Máy giáo viên".to_string()
    } else {
        format!("QLPM-AI — {room}")
    }
}

/// Chuỗi dự phòng DPI awareness phía máy giáo viên, cùng thứ tự với
/// agent máy học sinh: context -4 (PER_MONITOR_AWARE_V2, Windows 10
/// 1703+) thất bại thì -3 (PER_MONITOR_AWARE, Windows 10 1607), rồi
/// shcore `SetProcessDpiAwareness(2)` (Windows 8.1+), cuối cùng
/// user32 `SetProcessDPIAware` (Vista+). Logic thuần để kiểm thử
/// được trên mọi hệ điều hành; phần nạp DLL thật nằm trong
/// `win::set_process_dpi_awareness`.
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

#[cfg(not(windows))]
pub fn run_app_window(
    _room_name: std::sync::Arc<std::sync::Mutex<String>>,
    _http_port: u16,
    _tcp_port: u16,
    _udp_port: u16,
    _data_dir: std::path::PathBuf,
    _show_initially: bool,
    _quit_guard: Option<QuitLockGuard>,
) {
}

/// Ask the already-running instance to show its application window
/// (second double-click). `false` when no app window exists (older
/// build or WebView2 fallback tray mode) — caller then opens the
/// browser UI of the running instance instead.
#[cfg(not(windows))]
pub fn signal_show_app_window() -> bool {
    false
}

#[cfg(not(windows))]
pub fn hide_console() {}

#[cfg(not(windows))]
pub fn confirm_replace_instance(_old_exe: &str, _new_exe: &str, _room: &str) -> bool {
    true
}

#[cfg(not(windows))]
pub fn info_message(_text: &str, _error: bool) {}

#[cfg(windows)]
pub use win::{
    confirm_replace_instance, hide_console, info_message, room_setup_window, run_app_window,
    run_tray, signal_show_app_window,
};

#[cfg(windows)]
mod win {
    use super::{dpi_awareness_fallback_chain, DpiAwarenessStep, QuitLockGuard};
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::OnceLock;

    type Hwnd = *mut c_void;

    const WS_CAPTION: u32 = 0x00C0_0000;
    const WS_SYSMENU: u32 = 0x0008_0000;
    const WS_CHILD: u32 = 0x4000_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    /// Viền lõm chuẩn của ô nhập (thay viền phẳng WS_BORDER): cùng
    /// Common-Controls 6 trong manifest cho khung nhập có chủ đề
    /// Windows, không viền đôi.
    const WS_EX_CLIENTEDGE: u32 = 0x0000_0200;
    const WS_TABSTOP: u32 = 0x0001_0000;
    /// Chữ gợi ý mờ trong ô nhập trống (cần Common-Controls 6).
    const EM_SETCUEBANNER: u32 = 0x1501;
    /// Lề trái/phải của chữ trong ô nhập.
    const EM_SETMARGINS: u32 = 0x00D3;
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
    /// Second double-click asks the running instance to show its window.
    const WM_APP_SHOW: u32 = WM_USER + 21;
    const WM_TIMER: u32 = 0x0113;
    const WM_GETMINMAXINFO: u32 = 0x0024;
    const WM_SETFOCUS: u32 = 0x0007;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
    const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    const CS_HREDRAW: u32 = 0x0002;
    const CS_VREDRAW: u32 = 0x0001;
    const SW_RESTORE: i32 = 9;
    const APP_TIMER_ID: usize = 1;
    const APP_WINDOW_CLASS: &str = "QLPM_AppWindowClass";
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
    const ID_SETUP_HEADER_BG: usize = 210;
    const ID_SETUP_HEADER_TITLE: usize = 211;
    const ID_SETUP_HEADER_SUB: usize = 212;
    const ID_SETUP_HEADER_STRIPE: usize = 213;
    const WM_CTLCOLOREDIT: u32 = 0x0133;
    const WM_CTLCOLORSTATIC: u32 = 0x0138;
    // Bảng màu đồng bộ bộ cài máy học sinh/giao diện giáo viên (COLORREF BGR).
    const COLOR_HEADER: u32 = 0x0064_4D0E;
    const COLOR_ACCENT: u32 = 0x003D_B3F2;
    const COLOR_BG: u32 = 0x00F6_F4EE;
    const COLOR_CARD: u32 = 0x00FF_FFFF;
    const COLOR_TEXT: u32 = 0x0055_4133;
    const COLOR_WHITE: u32 = 0x00FF_FFFF;
    const ID_MENU_OPEN: usize = 301;
    const ID_MENU_ROOM: usize = 302;
    const ID_MENU_EXIT: usize = 303;
    const ID_MENU_FIREWALL: usize = 304;
    const ID_MENU_AUTOSTART: usize = 305;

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
    #[repr(C)]
    #[derive(Default)]
    struct Point {
        x: i32,
        y: i32,
    }
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }
    #[repr(C)]
    struct MinMaxInfo {
        reserved: Point,
        max_size: Point,
        max_position: Point,
        min_track_size: Point,
        max_track_size: Point,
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
        fn GetConsoleWindow() -> Hwnd;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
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
        fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
        fn UpdateWindow(hwnd: Hwnd) -> i32;
        fn DestroyWindow(hwnd: Hwnd) -> i32;
        fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn IsDialogMessageW(hwnd: Hwnd, msg: *mut Msg) -> i32;
        fn PostQuitMessage(code: i32);
        fn GetDlgItem(hwnd: Hwnd, id: i32) -> Hwnd;
        fn GetDlgCtrlID(hwnd: Hwnd) -> i32;
        fn GetWindowTextW(hwnd: Hwnd, buf: *mut u16, max: i32) -> i32;
        fn SendMessageW(hwnd: Hwnd, msg: u32, wp: usize, lp: isize) -> isize;
        fn SetFocus(hwnd: Hwnd) -> Hwnd;
        fn MessageBoxW(hwnd: Hwnd, text: *const u16, caption: *const u16, ty: u32) -> i32;
        fn GetSystemMetrics(index: i32) -> i32;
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
        fn FindWindowW(class: *const u16, name: *const u16) -> Hwnd;
        fn PostMessageW(hwnd: Hwnd, msg: u32, wp: usize, lp: isize) -> i32;
        fn SetWindowTextW(hwnd: Hwnd, text: *const u16) -> i32;
        fn IsIconic(hwnd: Hwnd) -> i32;
        fn SetTimer(hwnd: Hwnd, id: usize, elapse_ms: u32, proc: *mut c_void) -> usize;
        fn KillTimer(hwnd: Hwnd, id: usize) -> i32;
        fn SystemParametersInfoW(action: u32, param: u32, pv: *mut c_void, win_ini: u32) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            key: *mut c_void,
            sub_key: *const u16,
            value: *const u16,
            flags: u32,
            ty: *mut u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> i32;
    }
    #[link(name = "gdi32")]
    extern "system" {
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
        ) -> *mut c_void;
        fn GetStockObject(i: i32) -> *mut c_void;
        fn CreateSolidBrush(color: u32) -> *mut c_void;
        fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
        fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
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

    /// Per-monitor DPI awareness theo mức tốt nhất Windows hiện tại
    /// hỗ trợ, nạp ĐỘNG thay vì import tĩnh:
    /// `SetProcessDpiAwarenessContext` chỉ có từ Windows 10 1703,
    /// import tĩnh làm chương trình không khởi động được trên Windows
    /// cũ hơn (lỗi thiếu entry point ngay khi nạp .exe, trước mọi mã
    /// của mình). Dự phòng lần lượt theo
    /// [`dpi_awareness_fallback_chain`] giống agent máy học sinh:
    /// context -4 (V2) -> context -3 (per-monitor, Windows 10 1607)
    /// -> `SetProcessDpiAwareness` (shcore.dll, Windows 8.1+) ->
    /// `SetProcessDPIAware` (user32, Vista+). Mỗi bước chỉ dừng khi
    /// thật sự thành công; không bước nào đạt thì bỏ qua, cửa sổ vẫn
    /// mở (chỉ kém nét trên màn hình DPI cao).
    ///
    /// Chống DLL sideloading: user32 lấy bằng `GetModuleHandleW`
    /// (đã được hệ điều hành nạp sẵn, không nạp từ đĩa), còn
    /// shcore.dll CHỈ nạp khi thật sự cần tới bước dự phòng đó và
    /// chỉ từ thư mục System32 qua `LOAD_LIBRARY_SEARCH_SYSTEM32` —
    /// không bao giờ nạp `shcore.dll` đặt cạnh .exe hay trong thư
    /// mục làm việc/thư mục giáo viên giải nén gói.
    /// DPI awareness + Common-Controls chỉ đặt MỘT lần, ở cửa sổ đầu
    /// tiên của tiến trình (thiết lập phòng, cửa sổ app, khay hệ
    /// thống hay hộp thoại thông báo — tùy cái nào tới trước). Đặt
    /// lại sau khi đã có cửa sổ/manifest đã đặt PerMonitorV2 đều bị
    /// Windows từ chối, nên Once vừa đúng vừa tránh nạp lại DLL.
    static UI_INIT_ONCE: std::sync::Once = std::sync::Once::new();

    /// Gọi trước MỌI cửa sổ/hộp thoại của máy giáo viên — đặc biệt
    /// trước cửa sổ thiết lập phòng lần đầu, vốn trước đây mở khi
    /// tiến trình chưa hề đặt DPI awareness (chỉ cửa sổ app giám sát
    /// mới đặt, sau khi thiết lập đã đóng) nên bị co giãn mờ trên
    /// màn hình DPI cao.
    unsafe fn init_ui_once() {
        UI_INIT_ONCE.call_once(|| {
            set_process_dpi_awareness();
            init_common_controls();
        });
    }

    /// Nạp Common-Controls 6 (theo dependency trong app.manifest) để
    /// EDIT/BUTTON/STATIC có chủ đề Windows và EM_SETCUEBANNER hiện
    /// chữ gợi ý: manifest một mình chưa nạp comctl32. Nạp động chỉ
    /// từ System32 (chống DLL sideloading cạnh .exe), giữ handle
    /// suốt đời tiến trình. Thất bại (Windows rất cũ) thì bỏ qua:
    /// điều khiển vẫn dùng được, chỉ kém đẹp và mất chữ gợi ý.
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

    unsafe fn set_process_dpi_awareness() {
        // LOAD_LIBRARY_SEARCH_SYSTEM32: chỉ tìm DLL (và các DLL phụ
        // thuộc của nó) trong %SystemRoot%\System32.
        const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
        let user32_name = wide("user32.dll");
        let user32 = GetModuleHandleW(user32_name.as_ptr());
        for step in dpi_awareness_fallback_chain() {
            let done = match step {
                DpiAwarenessStep::Context(context) => {
                    if user32.is_null() {
                        false
                    } else {
                        type SetContextFn = unsafe extern "system" fn(isize) -> i32;
                        let proc =
                            GetProcAddress(user32, b"SetProcessDpiAwarenessContext\0".as_ptr());
                        if proc.is_null() {
                            false
                        } else {
                            let set_context: SetContextFn = std::mem::transmute(proc);
                            set_context(context) != 0
                        }
                    }
                }
                DpiAwarenessStep::ShcorePerMonitor => {
                    // Chỉ nạp shcore tại bước này, chỉ từ System32.
                    let shcore_name = wide("shcore.dll");
                    let shcore = LoadLibraryExW(
                        shcore_name.as_ptr(),
                        null_mut(),
                        LOAD_LIBRARY_SEARCH_SYSTEM32,
                    );
                    if shcore.is_null() {
                        false
                    } else {
                        type SetAwarenessFn = unsafe extern "system" fn(i32) -> i32;
                        let proc = GetProcAddress(shcore, b"SetProcessDpiAwareness\0".as_ptr());
                        if proc.is_null() {
                            false
                        } else {
                            let set_awareness: SetAwarenessFn = std::mem::transmute(proc);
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
                        type SetAwareFn = unsafe extern "system" fn() -> i32;
                        let proc = GetProcAddress(user32, b"SetProcessDPIAware\0".as_ptr());
                        if proc.is_null() {
                            false
                        } else {
                            let set_aware: SetAwareFn = std::mem::transmute(proc);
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
            id as *mut c_void,
            GetModuleHandleW(null()),
            null_mut(),
        );
        if !hwnd.is_null() && !font.is_null() {
            SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
        }
        hwnd
    }
    /// Ô nhập chuẩn: viền lõm WS_EX_CLIENTEDGE (không WS_BORDER
    /// phẳng/viền đôi), lề chữ 8px hai bên và chữ gợi ý mờ khi ô
    /// trống — gợi ý phân biệt rõ mã phòng thầy tự đặt với mã ghép
    /// nối 6 số tạo sau, ngay tại ô nhập.
    #[allow(clippy::too_many_arguments)]
    unsafe fn edit_control(
        parent: Hwnd,
        text: &str,
        cue: &str,
        style: u32,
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
            // EC_LEFTMARGIN | EC_RIGHTMARGIN, lParam = MAKELONG(8, 8).
            SendMessageW(hwnd, EM_SETMARGINS, 0x0001 | 0x0002, 8 | (8 << 16));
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
        let mut buf = [0u16; 512];
        let len = GetWindowTextW(edit, buf.as_mut_ptr(), 511).max(0) as usize;
        String::from_utf16_lossy(&buf[..len])
    }
    unsafe fn message(parent: Hwnd, text: &str, icon: u32) {
        MessageBoxW(
            parent,
            wide(text).as_ptr(),
            wide("QLPM-AI — Máy giáo viên").as_ptr(),
            icon,
        );
    }

    static SETUP_BRUSH_HEADER: OnceLock<usize> = OnceLock::new();
    static SETUP_BRUSH_ACCENT: OnceLock<usize> = OnceLock::new();
    static SETUP_BRUSH_BG: OnceLock<usize> = OnceLock::new();
    static SETUP_BRUSH_CARD: OnceLock<usize> = OnceLock::new();

    unsafe fn setup_brush(slot: &OnceLock<usize>, color: u32) -> *mut c_void {
        *slot.get_or_init(|| CreateSolidBrush(color) as usize) as *mut c_void
    }

    static SETUP_RESULT: OnceLock<std::sync::Mutex<Option<(String, String)>>> = OnceLock::new();
    static SETUP_LEGACY: OnceLock<bool> = OnceLock::new();

    unsafe extern "system" fn setup_proc(hwnd: Hwnd, msg: u32, wp: usize, lp: isize) -> isize {
        match msg {
            WM_CTLCOLORSTATIC => {
                let hdc = wp as *mut c_void;
                let id = GetDlgCtrlID(lp as Hwnd) as usize;
                SetBkMode(hdc, 1); // TRANSPARENT
                let (text_color, bg) = match id {
                    ID_SETUP_HEADER_BG | ID_SETUP_HEADER_TITLE | ID_SETUP_HEADER_SUB => {
                        (COLOR_WHITE, setup_brush(&SETUP_BRUSH_HEADER, COLOR_HEADER))
                    }
                    ID_SETUP_HEADER_STRIPE => {
                        (COLOR_ACCENT, setup_brush(&SETUP_BRUSH_ACCENT, COLOR_ACCENT))
                    }
                    _ => (COLOR_TEXT, setup_brush(&SETUP_BRUSH_BG, COLOR_BG)),
                };
                SetTextColor(hdc, text_color);
                bg as isize
            }
            WM_CTLCOLOREDIT => {
                SetTextColor(wp as *mut c_void, COLOR_TEXT);
                setup_brush(&SETUP_BRUSH_CARD, COLOR_CARD) as isize
            }
            WM_COMMAND => {
                match wp & 0xFFFF {
                    ID_SHOW => {
                        let checked =
                            SendMessageW(GetDlgItem(hwnd, ID_SHOW as i32), 0x00F0, 0, 0) != 0;
                        for id in [ID_CODE, ID_CONFIRM] {
                            let edit = GetDlgItem(hwnd, id as i32);
                            SendMessageW(
                                edit,
                                EM_SETPASSWORDCHAR,
                                if checked { 0 } else { '*' as usize },
                                0,
                            );
                            UpdateWindow(edit);
                        }
                    }
                    ID_SAVE => {
                        let name = get_text(hwnd, ID_NAME).trim().to_string();
                        let code = get_text(hwnd, ID_CODE);
                        let confirm = get_text(hwnd, ID_CONFIRM);
                        let legacy = *SETUP_LEGACY.get().unwrap_or(&false);
                        if name.is_empty() {
                            message(
                                hwnd,
                                "Thầy nhập Tên phòng giúp em, ví dụ: Phòng Tin học 1.",
                                MB_ICONERROR,
                            );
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
                            message(
                                hwnd,
                                "Hai ô mã phòng chưa giống nhau. Thầy nhập lại cho khớp giúp em.",
                                MB_ICONERROR,
                            );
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
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    /// First-run setup: teacher chooses room name + memorable room code.
    /// `legacy` = an old config with an auto-generated secret exists; the
    /// code may be left blank to keep it (students keep working), or a new
    /// code may be set (students must then be reinstalled with it).
    pub fn room_setup_window(legacy: bool) -> Option<(String, String)> {
        // DPI awareness + Common-Controls TRƯỚC cửa sổ thiết lập
        // phòng đầu tiên này (xem init_ui_once).
        unsafe { init_ui_once() };
        let _ = SETUP_RESULT.set(std::sync::Mutex::new(None));
        let _ = SETUP_LEGACY.set(legacy);
        unsafe {
            let hinst = GetModuleHandleW(null());
            let class_name = wide("QLPM_RoomSetupClass");
            let wc = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32,
                style: 0,
                lpfn_wnd_proc: Some(setup_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: hinst,
                h_icon: app_icon(hinst, false),
                h_cursor: LoadCursorW(null_mut(), 32512usize as *const u16),
                h_br_background: setup_brush(&SETUP_BRUSH_BG, COLOR_BG),
                lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(),
                h_icon_sm: app_icon(hinst, true),
            };
            if RegisterClassExW(&wc) == 0 {
                return None;
            }
            let (w, h) = (600, if legacy { 640 } else { 580 });
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                wide("QLPM-AI — Thiết lập phòng máy").as_ptr(),
                WS_CAPTION | WS_SYSMENU,
                (GetSystemMetrics(0) - w) / 2,
                (GetSystemMetrics(1) - h) / 2,
                w,
                h,
                null_mut(),
                null_mut(),
                hinst,
                null_mut(),
            );
            if hwnd.is_null() {
                return None;
            }
            let make_font = |height: i32, weight: i32| {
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
            };
            let font = make_font(-16, 400);
            let font_bold = make_font(-17, 700);
            let font_title = make_font(-30, 700);
            // Dải tiêu đề xanh dầu + vạch vàng, đồng bộ bộ cài học sinh.
            control(hwnd, "STATIC", "", 0, 0, 0, w, 86, ID_SETUP_HEADER_BG, font);
            control(
                hwnd,
                "STATIC",
                "QLPM-AI",
                0,
                28,
                10,
                300,
                40,
                ID_SETUP_HEADER_TITLE,
                font_title,
            );
            control(
                hwnd,
                "STATIC",
                "Thiết lập phòng máy trên máy giáo viên",
                0,
                28,
                52,
                540,
                24,
                ID_SETUP_HEADER_SUB,
                font,
            );
            control(
                hwnd,
                "STATIC",
                "",
                0,
                0,
                86,
                w,
                5,
                ID_SETUP_HEADER_STRIPE,
                font,
            );
            let label = |text: &str, y: i32, height: i32| {
                control(hwnd, "STATIC", text, 0, 28, y, 544, height, 0, font)
            };
            let step = |text: &str, y: i32, height: i32| {
                control(hwnd, "STATIC", text, 0, 28, y, 544, height, 0, font_bold)
            };
            label("Thầy đặt tên phòng và mã phòng do thầy tự chọn:", 104, 24);
            step(
                "1. Tên phòng (hiện trên giao diện và khi cài máy học sinh):",
                136,
                24,
            );
            let name_edit = edit_control(
                hwnd,
                "Phòng Tin học 1",
                "Ví dụ: Phòng Tin học 1",
                0,
                28,
                162,
                544,
                32,
                ID_NAME,
                font,
            );
            step(
                "2. Mã phòng do thầy tự chọn (đúng 4 ký tự chữ/số, ví dụ A1B2):",
                202,
                40,
            );
            edit_control(
                hwnd,
                "",
                "Mã phòng 4 ký tự thầy tự đặt, ví dụ A1B2",
                ES_PASSWORD,
                28,
                244,
                544,
                32,
                ID_CODE,
                font,
            );
            step("3. Nhập lại mã phòng ở Bước 2 để xác nhận:", 284, 24);
            edit_control(
                hwnd,
                "",
                "Nhập lại đúng mã phòng ở Bước 2",
                ES_PASSWORD,
                28,
                310,
                544,
                32,
                ID_CONFIRM,
                font,
            );
            control(
                hwnd,
                "BUTTON",
                "Hiện mã phòng",
                WS_TABSTOP | BS_AUTOCHECKBOX,
                28,
                350,
                180,
                26,
                ID_SHOW,
                font,
            );
            if legacy {
                label("Lưu ý: máy này đã có mã phòng cũ. Để trống ô mã phòng sẽ giữ mã cũ, máy học sinh đã cài vẫn kết nối. Đặt mã mới thì cần cài lại máy học sinh bằng mã mới.", 384, 60);
            }
            label(
                "Bước tiếp theo: đặt mật khẩu giáo viên một lần trong Cài máy HS. Cài máy học sinh chỉ cần chọn tên phòng và nhập mã phòng 4 ký tự, không cần mã ghép nối 6 số.",
                if legacy { 452 } else { 392 },
                58,
            );
            control(
                hwnd,
                "BUTTON",
                "Lưu và mở giao diện giám sát",
                WS_TABSTOP | BS_DEFPUSHBUTTON,
                28,
                h - 84,
                320,
                46,
                ID_SAVE,
                font_bold,
            );
            ShowWindow(hwnd, SW_SHOWNORMAL);
            UpdateWindow(hwnd);
            SetFocus(name_edit);
            let mut msg = Msg::default();
            loop {
                let rc = GetMessageW(&mut msg, null_mut(), 0, 0);
                if rc <= 0 {
                    break;
                }
                // IsDialogMessage gives Tab/Shift+Tab navigation + Enter = default button.
                if IsDialogMessageW(hwnd, &mut msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            SETUP_RESULT
                .get()
                .and_then(|slot| slot.lock().unwrap().clone())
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
            init_ui_once();
            MessageBoxW(
                null_mut(),
                wide(text).as_ptr(),
                wide("QLPM-AI — Máy giáo viên").as_ptr(),
                if error {
                    MB_ICONERROR
                } else {
                    MB_ICONINFORMATION
                },
            );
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
            init_ui_once();
            MessageBoxW(
                null_mut(),
                wide(&text).as_ptr(),
                wide("QLPM-AI — Đã có bản đang chạy").as_ptr(),
                MB_YESNO | MB_ICONQUESTION,
            ) == IDYES
        }
    }

    unsafe fn open_browser_ui() {
        let port = *TRAY_PORT.get().unwrap_or(&8787);
        ShellExecuteW(
            null_mut(),
            wide("open").as_ptr(),
            wide(&format!("http://127.0.0.1:{port}")).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        );
    }

    /// Open the monitoring UI: the application window when it exists,
    /// otherwise (WebView2 fallback tray mode) the default browser —
    /// with the missing-runtime notice shown once, the first time the
    /// teacher actually opens the UI.
    unsafe fn open_ui() {
        let app = APP_HWND.load(std::sync::atomic::Ordering::SeqCst);
        if app != 0 {
            show_app_window(app as Hwnd);
            return;
        }
        if FALLBACK_NOTICE_PENDING.swap(false, std::sync::atomic::Ordering::SeqCst) {
            info_message(WEBVIEW2_MISSING_MESSAGE, true);
        }
        open_browser_ui();
    }

    const WEBVIEW2_MISSING_MESSAGE: &str = "Máy giáo viên chưa có Microsoft Edge WebView2 Runtime nên QLPM-AI chưa mở được cửa sổ chương trình riêng. Em tạm mở giao diện giám sát bằng trình duyệt, máy chủ vẫn chạy ở khay hệ thống như cũ.\n\nĐể dùng cửa sổ chương trình riêng, thầy cài \"Microsoft Edge WebView2 Runtime\" (bản Evergreen, miễn phí từ Microsoft; Windows 11 và hầu hết Windows 10 đã cập nhật đều có sẵn) rồi mở lại QLPM-AI giúp em.";

    static APP_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
    static APP_QUIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    static FALLBACK_NOTICE_PENDING: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
    static QUIT_LOCK_GUARD: OnceLock<QuitLockGuard> = OnceLock::new();

    fn set_quit_lock_guard(guard: Option<QuitLockGuard>) {
        if let Some(guard) = guard {
            let _ = QUIT_LOCK_GUARD.set(guard);
        }
    }

    unsafe fn show_tray_menu(hwnd: Hwnd, right_button: bool) {
        let mut pt = Point::default();
        GetCursorPos(&mut pt);
        let menu = CreatePopupMenu();
        AppendMenuW(
            menu,
            0,
            ID_MENU_OPEN,
            wide("Mở giao diện giám sát").as_ptr(),
        );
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
        AppendMenuW(
            menu,
            0,
            ID_MENU_FIREWALL,
            wide("Sửa tường lửa / Kiểm tra cổng điều khiển").as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(
            menu,
            0,
            ID_MENU_EXIT,
            wide("Thoát (dừng máy chủ phòng máy)").as_ptr(),
        );
        SetForegroundWindow(hwnd);
        // Track the button that opened the menu so a plain left click
        // can also select an item.
        TrackPopupMenu(
            menu,
            if right_button { 0x0002 } else { 0x0000 },
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        );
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
                handle_menu_command(hwnd, wp & 0xFFFF);
                0
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    /// Tray menu commands, shared by the fallback tray window and the
    /// application window. Thoát is the only way to stop the server:
    /// closing the application window just hides it to the tray.
    unsafe fn handle_menu_command(hwnd: Hwnd, id: usize) {
        match id {
            ID_MENU_OPEN => open_ui(),
            ID_MENU_ROOM => {
                let room = current_room_name();
                message(hwnd, &format!("Tên phòng đang dùng: {room}\nMã phòng: mã do thầy đã đặt cho phòng này (không hiện lại vì bảo mật). Khi cài máy học sinh, chọn đúng tên phòng này rồi nhập mã phòng đó.\n\nThầy dạy nhiều phòng: mở giao diện giám sát, mục Hồ sơ phòng, bấm tên phòng để chuyển phòng không cần khởi động lại."), MB_ICONINFORMATION);
            }
            ID_MENU_AUTOSTART => match std::env::current_exe() {
                Ok(exe) => {
                    let target = !crate::autostart::autostart_enabled(&exe);
                    match crate::autostart::set_autostart(&exe, target) {
                        Ok(()) => message(
                            hwnd,
                            if target {
                                "Đã bật tự khởi động: QLPM-AI sẽ tự chạy ở khay hệ thống mỗi lần thầy đăng nhập Windows (không bật cửa sổ, không cần quyền quản trị). Thầy nhấp biểu tượng QLPM-AI ở khay hệ thống để mở cửa sổ giám sát."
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
                    &format!(
                        "Em chưa xác định được đường dẫn chương trình để đổi tự khởi động: {e}"
                    ),
                    MB_ICONERROR,
                ),
            },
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
            ID_MENU_EXIT => {
                // Còn khóa tạm thời/khóa mặc định đang mở tạm thời thì
                // nhắc trước khi dừng hẳn máy chủ: Yes = mở khóa tạm
                // thời + khóa lại mặc định rồi Thoát, No = giữ nguyên
                // trạng thái khóa và Thoát, Cancel = ở lại chương
                // trình. Không chặn cứng: giữ nguyên vẫn Thoát được.
                if let Some(guard) = QUIT_LOCK_GUARD.get() {
                    if let Some(warning) = (guard.warning)() {
                        const MB_YESNOCANCEL: u32 = 0x0003;
                        const MB_ICONWARNING: u32 = 0x0030;
                        const MB_DEFBUTTON3: u32 = 0x0200;
                        const IDYES: i32 = 6;
                        const IDNO: i32 = 7;
                        let choice = MessageBoxW(
                            hwnd,
                            wide(&warning).as_ptr(),
                            wide("QLPM-AI — Còn khóa chưa xử lí").as_ptr(),
                            MB_YESNOCANCEL | MB_ICONWARNING | MB_DEFBUTTON3,
                        );
                        if choice == IDYES {
                            if let Err(err) = (guard.unlock_and_restore)() {
                                message(
                                    hwnd,
                                    &format!(
                                        "Em chưa mở/chuẩn hóa hết khóa nên chưa Thoát để tránh máy còn khóa mà thầy không biết.\n\n{err}\n\nThầy mở giao diện giám sát, xem bảng trạng thái khóa ở menu Khóa/Chặn, hoặc chọn Thoát lại rồi bấm No nếu vẫn muốn giữ nguyên trạng thái khóa và dừng chương trình."
                                    ),
                                    MB_ICONERROR,
                                );
                                return;
                            }
                        } else if choice != IDNO {
                            return;
                        }
                    }
                }
                APP_QUIT.store(true, std::sync::atomic::Ordering::SeqCst);
                DestroyWindow(hwnd);
            }
            _ => {}
        }
    }

    /// Fallback tray-only loop (WebView2 Runtime missing): hide the
    /// console, run the tray icon until the teacher chooses Thoát.
    /// Closing the browser does not stop the server.
    pub fn run_tray(
        room_name: std::sync::Arc<std::sync::Mutex<String>>,
        http_port: u16,
        tcp_port: u16,
        udp_port: u16,
        quit_guard: Option<QuitLockGuard>,
    ) {
        set_quit_lock_guard(quit_guard);
        let tip_room = room_name
            .lock()
            .map(|name| name.clone())
            .unwrap_or_default();
        let _ = TRAY_ROOM.set(room_name);
        let _ = TRAY_PORT.set(http_port);
        let _ = TRAY_TCP.set(tcp_port);
        let _ = TRAY_UDP.set(udp_port);
        hide_console();
        unsafe {
            init_ui_once();
            let hinst = GetModuleHandleW(null());
            let class_name = wide("QLPM_TrayClass");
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
                return;
            }
            let mut nid = add_tray_icon(hwnd, &tip_room);
            let mut msg = Msg::default();
            loop {
                let rc = GetMessageW(&mut msg, null_mut(), 0, 0);
                if rc <= 0 {
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            Shell_NotifyIconW(2, &mut nid); // NIM_DELETE
        }
    }
    // -----------------------------------------------------------------
    // Application window: WebView2 (wry) embedded in our own Win32
    // window. Double-click shows this window, never a browser; closing
    // it hides to the tray and the server keeps running; only Thoát in
    // the tray menu stops the server. Logon autostart starts tray-only.
    // -----------------------------------------------------------------

    thread_local! {
        static APP_WEBVIEW: std::cell::RefCell<Option<wry::WebView>> =
            const { std::cell::RefCell::new(None) };
        static APP_LAST_TITLE: std::cell::RefCell<String> =
            const { std::cell::RefCell::new(String::new()) };
        static APP_HIDE_BALLOON_SHOWN: std::cell::Cell<bool> =
            const { std::cell::Cell::new(false) };
    }

    struct AppWindowHandle(isize);

    impl wry::raw_window_handle::HasWindowHandle for AppWindowHandle {
        fn window_handle(
            &self,
        ) -> Result<wry::raw_window_handle::WindowHandle<'_>, wry::raw_window_handle::HandleError>
        {
            let hwnd = std::num::NonZeroIsize::new(self.0)
                .ok_or(wry::raw_window_handle::HandleError::Unavailable)?;
            let handle = wry::raw_window_handle::Win32WindowHandle::new(hwnd);
            // SAFETY: the HWND belongs to this thread and outlives the
            // WebView built from it (dropped before the window is
            // destroyed at the end of run_app_window).
            Ok(unsafe { wry::raw_window_handle::WindowHandle::borrow_raw(handle.into()) })
        }
    }

    pub fn hide_console() {
        unsafe {
            let console = GetConsoleWindow();
            if !console.is_null() {
                ShowWindow(console, SW_HIDE);
            }
        }
    }

    pub fn signal_show_app_window() -> bool {
        unsafe {
            let hwnd = FindWindowW(wide(APP_WINDOW_CLASS).as_ptr(), null());
            if hwnd.is_null() {
                return false;
            }
            PostMessageW(hwnd, WM_APP_SHOW, 0, 0) != 0
        }
    }

    /// Microsoft Edge WebView2 Runtime present? Checked in the EdgeUpdate
    /// client registry keys (per-machine WOW6432Node, per-machine and
    /// per-user). The builder error is the final arbiter; this only
    /// chooses the clear "missing runtime" notice over a generic error.
    fn webview2_runtime_installed() -> bool {
        const CLIENT: &str =
            "Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
        // HKEY_LOCAL_MACHINE / HKEY_CURRENT_USER predefined handles.
        let roots: [(isize, String); 3] = [
            (
                0x8000_0002u32 as i32 as isize,
                format!("SOFTWARE\\WOW6432Node\\{CLIENT}"),
            ),
            (
                0x8000_0002u32 as i32 as isize,
                format!("SOFTWARE\\{CLIENT}"),
            ),
            (
                0x8000_0001u32 as i32 as isize,
                format!("Software\\{CLIENT}"),
            ),
        ];
        for (root, sub_key) in roots {
            let mut buf = [0u16; 64];
            let mut size = (buf.len() * 2) as u32;
            // RRF_RT_REG_SZ = 0x00000002
            let rc = unsafe {
                RegGetValueW(
                    root as *mut c_void,
                    wide(&sub_key).as_ptr(),
                    wide("pv").as_ptr(),
                    0x0000_0002,
                    null_mut(),
                    buf.as_mut_ptr() as *mut c_void,
                    &mut size,
                )
            };
            if rc == 0 {
                let version = String::from_utf16_lossy(&buf)
                    .trim_matches(char::from(0))
                    .trim()
                    .to_string();
                if !version.is_empty() && version != "0.0.0.0" {
                    return true;
                }
            }
        }
        false
    }

    unsafe fn show_app_window(hwnd: Hwnd) {
        APP_WEBVIEW.with(|slot| {
            if let Some(webview) = slot.borrow().as_ref() {
                let _ = webview.set_visible(true);
            }
        });
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        } else {
            ShowWindow(hwnd, SW_SHOWNORMAL);
        }
        UpdateWindow(hwnd);
        SetForegroundWindow(hwnd);
        APP_WEBVIEW.with(|slot| {
            if let Some(webview) = slot.borrow().as_ref() {
                let _ = webview.focus();
            }
        });
    }

    unsafe fn hide_app_window(hwnd: Hwnd) {
        ShowWindow(hwnd, SW_HIDE);
        APP_WEBVIEW.with(|slot| {
            if let Some(webview) = slot.borrow().as_ref() {
                let _ = webview.set_visible(false);
            }
        });
        // First hide only: balloon so the teacher knows the server is
        // still running in the tray and how to reopen / quit.
        if !APP_HIDE_BALLOON_SHOWN.with(|shown| shown.replace(true)) {
            let mut nid: NotifyIconDataW = std::mem::zeroed();
            nid.cb_size = std::mem::size_of::<NotifyIconDataW>() as u32;
            nid.hwnd = hwnd;
            nid.u_id = 1;
            nid.u_flags = 0x10; // NIF_INFO
            let title = "QLPM-AI vẫn chạy nền";
            for (i, ch) in title.encode_utf16().take(63).enumerate() {
                nid.sz_info_title[i] = ch;
            }
            let info = "Máy chủ phòng máy vẫn chạy ở khay hệ thống. Nhấp biểu tượng QLPM-AI để mở lại cửa sổ giám sát; bấm chuột phải chọn Thoát khi muốn dừng hẳn.";
            for (i, ch) in info.encode_utf16().take(255).enumerate() {
                nid.sz_info[i] = ch;
            }
            nid.dw_info_flags = 0x01; // NIIF_INFO
            Shell_NotifyIconW(1, &mut nid); // NIM_MODIFY
        }
    }

    unsafe fn add_tray_icon(hwnd: Hwnd, tip_room: &str) -> NotifyIconDataW {
        let hinst = GetModuleHandleW(null());
        let mut nid: NotifyIconDataW = std::mem::zeroed();
        nid.cb_size = std::mem::size_of::<NotifyIconDataW>() as u32;
        nid.hwnd = hwnd;
        nid.u_id = 1;
        nid.u_flags = 0x01 | 0x02 | 0x04; // message | icon | tip
        nid.u_callback_message = WM_TRAY;
        nid.h_icon = app_icon(hinst, true);
        let tip = format!("QLPM-AI — {tip_room} (nhấp để mở cửa sổ giám sát)");
        for (i, ch) in tip.encode_utf16().take(127).enumerate() {
            nid.sz_tip[i] = ch;
        }
        Shell_NotifyIconW(0, &mut nid); // NIM_ADD
        nid
    }

    unsafe fn update_tray_tip(hwnd: Hwnd, tip_room: &str) {
        let mut nid: NotifyIconDataW = std::mem::zeroed();
        nid.cb_size = std::mem::size_of::<NotifyIconDataW>() as u32;
        nid.hwnd = hwnd;
        nid.u_id = 1;
        nid.u_flags = 0x04; // NIF_TIP
        let tip = format!("QLPM-AI — {tip_room} (nhấp để mở cửa sổ giám sát)");
        for (i, ch) in tip.encode_utf16().take(127).enumerate() {
            nid.sz_tip[i] = ch;
        }
        Shell_NotifyIconW(1, &mut nid); // NIM_MODIFY
    }

    unsafe extern "system" fn app_proc(hwnd: Hwnd, msg: u32, wp: usize, lp: isize) -> isize {
        match msg {
            WM_TRAY => {
                let event = (lp as u32) & 0xFFFF;
                // Teacher machine, plain click, no modifier keys: left
                // click (or double-click) reopens the application
                // window; right click opens the tray menu.
                if event == WM_LBUTTONUP || event == WM_LBUTTONDBLCLK {
                    show_app_window(hwnd);
                } else if event == WM_RBUTTONUP {
                    show_tray_menu(hwnd, true);
                }
                0
            }
            WM_APP_SHOW => {
                show_app_window(hwnd);
                0
            }
            WM_COMMAND => {
                handle_menu_command(hwnd, wp & 0xFFFF);
                0
            }
            WM_CLOSE => {
                if APP_QUIT.load(std::sync::atomic::Ordering::SeqCst) {
                    DestroyWindow(hwnd);
                } else {
                    // Đóng cửa sổ = ẩn xuống khay, server vẫn chạy.
                    hide_app_window(hwnd);
                }
                0
            }
            WM_DESTROY => {
                KillTimer(hwnd, APP_TIMER_ID);
                PostQuitMessage(0);
                0
            }
            WM_TIMER => {
                if wp == APP_TIMER_ID {
                    // Room switches in the UI rename the window + tray
                    // tip within a second, no restart needed.
                    let title = super::app_window_title(&current_room_name());
                    let changed = APP_LAST_TITLE.with(|slot| {
                        let mut last = slot.borrow_mut();
                        if *last != title {
                            *last = title.clone();
                            true
                        } else {
                            false
                        }
                    });
                    if changed {
                        SetWindowTextW(hwnd, wide(&title).as_ptr());
                        update_tray_tip(hwnd, &current_room_name());
                    }
                }
                0
            }
            WM_GETMINMAXINFO => {
                if lp != 0 {
                    let info = &mut *(lp as *mut MinMaxInfo);
                    info.min_track_size = Point { x: 860, y: 560 };
                }
                0
            }
            WM_SETFOCUS => {
                APP_WEBVIEW.with(|slot| {
                    if let Some(webview) = slot.borrow().as_ref() {
                        let _ = webview.focus();
                    }
                });
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    unsafe fn open_external_url(url: &str) {
        // Chỉ http/https thật mới được đưa cho shell; file:/ms-msdt:/
        // UNC/scheme lạ bị chặn tại đây dù handler nào gọi tới.
        if !super::is_safe_external_url(url) {
            return;
        }
        ShellExecuteW(
            null_mut(),
            wide("open").as_ptr(),
            wide(url).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        );
    }

    /// Run the application window + tray until the teacher chooses
    /// Thoát. `show_initially` is true for a double-click (window
    /// opens) and false for logon autostart (tray only, no window).
    /// Falls back to tray + browser with a clear notice when WebView2
    /// Runtime is missing or the WebView cannot be created.
    pub fn run_app_window(
        room_name: std::sync::Arc<std::sync::Mutex<String>>,
        http_port: u16,
        tcp_port: u16,
        udp_port: u16,
        data_dir: std::path::PathBuf,
        show_initially: bool,
        quit_guard: Option<QuitLockGuard>,
    ) {
        set_quit_lock_guard(quit_guard);
        let tip_room = room_name
            .lock()
            .map(|name| name.clone())
            .unwrap_or_default();
        let _ = TRAY_ROOM.set(room_name.clone());
        let _ = TRAY_PORT.set(http_port);
        let _ = TRAY_TCP.set(tcp_port);
        let _ = TRAY_UDP.set(udp_port);
        hide_console();
        // DPI awareness + Common-Controls trước mọi cửa sổ/hộp thoại
        // của lượt chạy này (kể cả hộp thoại thiếu WebView2 và khay
        // hệ thống dự phòng); nếu cửa sổ thiết lập phòng đã đặt rồi
        // thì Once bỏ qua.
        unsafe { init_ui_once() };

        if !webview2_runtime_installed() {
            FALLBACK_NOTICE_PENDING.store(true, std::sync::atomic::Ordering::SeqCst);
            if show_initially {
                // Teacher explicitly opened the app: explain now, then
                // open the browser UI; tray menu stays available.
                if FALLBACK_NOTICE_PENDING.swap(false, std::sync::atomic::Ordering::SeqCst) {
                    info_message(WEBVIEW2_MISSING_MESSAGE, true);
                }
                unsafe { open_browser_ui() };
            }
            run_tray(room_name, http_port, tcp_port, udp_port, None);
            return;
        }

        unsafe {
            // DPI awareness đã đặt ở đầu run_app_window (hoặc sớm hơn
            // ở cửa sổ thiết lập phòng) qua init_ui_once, trước khi
            // tạo cửa sổ app + WebView2.
            let hinst = GetModuleHandleW(null());
            let class_name = wide(APP_WINDOW_CLASS);
            let wc = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfn_wnd_proc: Some(app_proc),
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
                FALLBACK_NOTICE_PENDING.store(true, std::sync::atomic::Ordering::SeqCst);
                run_tray(room_name, http_port, tcp_port, udp_port, None);
                return;
            }
            // Size to the work area (taskbar excluded), capped.
            let mut work = Rect::default();
            // SPI_GETWORKAREA = 0x0030
            let have_work =
                SystemParametersInfoW(0x0030, 0, &mut work as *mut Rect as *mut c_void, 0) != 0
                    && work.right > work.left
                    && work.bottom > work.top;
            let (work_w, work_h) = if have_work {
                (work.right - work.left, work.bottom - work.top)
            } else {
                (GetSystemMetrics(0), GetSystemMetrics(1))
            };
            let width = (work_w * 92 / 100).clamp(860, 1440).min(work_w.max(860));
            let height = (work_h * 92 / 100).clamp(560, 920).min(work_h.max(560));
            let x = work.left + (work_w - width).max(0) / 2;
            let y = work.top + (work_h - height).max(0) / 2;
            let title = super::app_window_title(&tip_room);
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                wide(&title).as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                x,
                y,
                width,
                height,
                null_mut(),
                null_mut(),
                hinst,
                null_mut(),
            );
            if hwnd.is_null() {
                FALLBACK_NOTICE_PENDING.store(true, std::sync::atomic::Ordering::SeqCst);
                run_tray(room_name, http_port, tcp_port, udp_port, None);
                return;
            }
            APP_HWND.store(hwnd as isize, std::sync::atomic::Ordering::SeqCst);
            APP_LAST_TITLE.with(|slot| *slot.borrow_mut() = title);

            // WebView2 user-data under server_data (never next to the
            // .exe, which may sit in a read-only folder).
            let webview_data = data_dir.join("WebView2");
            let _ = std::fs::create_dir_all(&webview_data);
            let mut web_context = wry::WebContext::new(Some(webview_data));
            let base_url = format!("http://127.0.0.1:{http_port}");
            let nav_port = http_port;
            let webview = wry::WebViewBuilder::new_with_web_context(&mut web_context)
                .with_url(format!("{base_url}/"))
                .with_clipboard(true)
                .with_hotkeys_zoom(true)
                .with_visible(show_initially)
                .with_navigation_handler(move |url| {
                    // The app window only ever shows the local UI
                    // (exact origin, parsed strictly — never a string
                    // prefix); safe external http/https links open in
                    // the teacher's browser, everything else is dropped.
                    if super::is_local_app_url(&url, nav_port) || url == "about:blank" {
                        true
                    } else {
                        open_external_url(&url);
                        false
                    }
                })
                .with_new_window_req_handler(move |url, _features| {
                    // Cửa sổ mới trỏ về giao diện cục bộ không mở ra
                    // trình duyệt (tránh lộ phiên giao diện); liên kết
                    // ngoài http/https an toàn mới mở trình duyệt.
                    if !super::is_local_app_url(&url, nav_port) {
                        open_external_url(&url);
                    }
                    wry::NewWindowResponse::Deny
                })
                .build(&AppWindowHandle(hwnd as isize));
            let webview = match webview {
                Ok(webview) => webview,
                Err(err) => {
                    APP_HWND.store(0, std::sync::atomic::Ordering::SeqCst);
                    DestroyWindow(hwnd);
                    if show_initially {
                        info_message(
                            &format!(
                                "Em chưa mở được cửa sổ chương trình riêng của QLPM-AI ({err}). Em tạm mở giao diện giám sát bằng trình duyệt, máy chủ vẫn chạy ở khay hệ thống. Thầy thử cài/cập nhật Microsoft Edge WebView2 Runtime rồi mở lại QLPM-AI giúp em."
                            ),
                            true,
                        );
                        open_browser_ui();
                    } else {
                        FALLBACK_NOTICE_PENDING.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    run_tray(room_name, http_port, tcp_port, udp_port, None);
                    return;
                }
            };
            APP_WEBVIEW.with(|slot| *slot.borrow_mut() = Some(webview));
            let mut nid = add_tray_icon(hwnd, &tip_room);
            SetTimer(hwnd, APP_TIMER_ID, 1000, null_mut());
            if show_initially {
                show_app_window(hwnd);
            }
            // Message loop until Thoát (WM_DESTROY -> PostQuitMessage).
            // Closing the window only hides it; this loop keeps running.
            let mut msg = Msg::default();
            loop {
                let rc = GetMessageW(&mut msg, null_mut(), 0, 0);
                if rc <= 0 {
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            Shell_NotifyIconW(2, &mut nid); // NIM_DELETE
            APP_WEBVIEW.with(|slot| *slot.borrow_mut() = None);
            APP_HWND.store(0, std::sync::atomic::Ordering::SeqCst);
            drop(web_context);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        app_window_title, dpi_awareness_fallback_chain, is_local_app_url, is_safe_external_url,
        DpiAwarenessStep,
    };

    #[test]
    fn dpi_fallback_chain_is_v2_then_per_monitor_then_shcore_then_system() {
        // Cùng chuỗi dự phòng với agent máy học sinh: -4 thất bại
        // (Windows 10 1607) vẫn còn -3, rồi shcore, cuối cùng
        // SetProcessDPIAware — không dừng hẳn ở bước đầu.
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
    fn local_app_url_requires_exact_origin() {
        for ok in [
            "http://127.0.0.1:8787",
            "http://127.0.0.1:8787/",
            "http://127.0.0.1:8787/api/info",
            "http://127.0.0.1:8787/?x=1",
            "http://127.0.0.1:8787#top",
            "HTTP://127.0.0.1:8787/",
        ] {
            assert!(is_local_app_url(ok, 8787), "{ok}");
        }
        for bad in [
            // Giả danh bằng tiền tố chuỗi / userinfo / cổng dài hơn.
            "http://127.0.0.1:8787@evil.example/",
            "http://127.0.0.1:8787.evil.example/",
            "http://127.0.0.1:87870/",
            "http://127.0.0.1:878/",
            "http://127.0.0.1/",
            "http://localhost:8787/",
            "https://127.0.0.1:8787/",
            "http://127.0.0.1:8787\\@evil.example/",
            "http://127.0.0.1:8787 /",
            "http://user:pass@127.0.0.1:8787/",
            "file:///C:/Windows/win.ini",
            "about:blank",
            "",
        ] {
            assert!(!is_local_app_url(bad, 8787), "{bad}");
        }
        // Cổng tùy chỉnh vẫn khớp đúng cổng của nó, không khớp 8787.
        assert!(is_local_app_url("http://127.0.0.1:9090/", 9090));
        assert!(!is_local_app_url("http://127.0.0.1:8787/", 9090));
        // Cổng 80: WebView chuẩn hóa bỏ cổng mặc định nên dạng không
        // cổng vẫn là giao diện cục bộ; dạng tường minh/số 0 đầu cũng
        // khớp theo giá trị. Cổng khác 80 thì không cổng vẫn bị loại
        // (đã kiểm ở trên với 8787).
        for ok in [
            "http://127.0.0.1",
            "http://127.0.0.1/",
            "http://127.0.0.1/api/info?x=1",
            "http://127.0.0.1:80/",
            "http://127.0.0.1:080/",
        ] {
            assert!(is_local_app_url(ok, 80), "{ok}");
        }
        for bad in [
            "http://127.0.0.1:81/",
            "http://127.0.0.1@evil.example/",
            "http://127.0.0.1.evil.example/",
            "http://127.0.0.1:80@evil.example/",
            "http://127.0.0.1/\"onclick=\"evil",
            "http://127.0.0.1:08787/\"",
        ] {
            assert!(!is_local_app_url(bad, 80), "{bad}");
        }
        assert!(is_local_app_url("http://127.0.0.1:08787/", 8787));
        assert!(!is_local_app_url("http://127.0.0.1:0/", 0));
    }

    #[test]
    fn external_url_only_allows_http_https() {
        for ok in [
            "https://example.com/bai-hoc",
            "http://example.com:8080/x?y=1",
            "https://sub.example.co.uk",
            "http://192.168.1.10:8787/",
            "http://[::1]:8787/",
            "HTTPS://EXAMPLE.COM/",
            "https://trường-học.example/bai",
            // Cổng mặc định viết tường minh + IPv6 thật vẫn mở được.
            "http://example.com:80/bai",
            "https://example.com:443/bai",
            "http://[2001:db8::1]/bai",
            "https://[::ffff:192.168.1.10]:8443/",
            "https://example.com/bai%20hoc?x=%22y%22",
        ] {
            assert!(is_safe_external_url(ok), "{ok}");
        }
        for bad in [
            "file:///C:/Windows/System32/calc.exe",
            "ms-msdt:/id PCWDiagnostic",
            "javascript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "\\\\server\\share\\evil.exe",
            "C:\\Windows\\System32\\calc.exe",
            "/etc/passwd",
            "https://",
            "https:///path",
            "https://user:pass@example.com/",
            "https://example.com:99999/",
            "https://example.com:abc/",
            "https://exa mple.com/",
            "https://example..com/",
            "ftp://example.com/file",
            "about:blank",
            "",
            // IPv6 sai/không ngoặc/zone-id, IPv4 sai, cổng 0.
            "http://::1/",
            "http://[gggg::1]/",
            "http://[:::]/",
            "http://[fe80::1%25eth0]/",
            "http://[::1]junk/",
            "http://999.168.1.10/",
            "https://example.com:0/",
            "https://example.com:80:90/",
            // Dấu nháy/backtick/angle và scheme giấu bằng tab/nháy:
            // không bao giờ tới ShellExecute.
            "https://example.com/\"onclick=\"evil",
            "\"https://example.com/\"",
            "https://example.com/`evil`",
            "https://example.com/<script>",
            "java\tscript:alert(1)",
            "https://exa'mple.com/",
            "ms-msdt:\"/id\"",
        ] {
            assert!(!is_safe_external_url(bad), "{bad}");
        }
    }

    #[test]
    fn app_window_title_shows_room_name() {
        assert_eq!(
            app_window_title("Phòng Tin học 1"),
            "QLPM-AI — Phòng Tin học 1"
        );
        assert_eq!(
            app_window_title("  Phòng Tin học 2  "),
            "QLPM-AI — Phòng Tin học 2"
        );
        assert_eq!(app_window_title(""), "QLPM-AI — Máy giáo viên");
    }
}
