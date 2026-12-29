//! Click-only installer window (Windows).
//!
//! Double-clicking `CaiDat_QLPM_AI.exe` with no arguments opens this
//! window instead of flashing a console help text and exiting (teacher
//! feedback 26/12/2026: "cài đặt đơn giản nhất chỉ với các thao tác nhấp
//! chuột. Sử dụng powershell với các câu lệnh không phải ai cũng làm
//! được"). The window self-elevates through UAC, lets the teacher paste
//! the room secret, type the teacher password twice (masked with '*'
//! by the native EDIT control), and install or uninstall with buttons.
//! CLI / MSI silent modes are unchanged for bulk deployment.

use std::path::PathBuf;

/// Validate the GUI form. Pure logic, unit-tested without a window.
pub fn validate_gui_form(room_name: &str, room_code: &str, password: &str, confirm: &str) -> Result<(), String> {
    if room_name.trim().is_empty() {
        return Err("Thầy chọn tên phòng trong danh sách hoặc nhập tên phòng giúp em.".to_string());
    }
    let code = qlpm_common::discovery::normalize_room_secret(room_code);
    let legacy = code.len() == 64 && code.chars().all(|c| c.is_ascii_hexdigit());
    if !legacy {
        qlpm_common::discovery::validate_room_code(&code)?;
    }
    if password.chars().count() < 10 {
        return Err("Mật khẩu giáo viên cần dài ít nhất 10 ký tự.".to_string());
    }
    if password != confirm {
        return Err("Hai ô mật khẩu chưa giống nhau. Hãy nhập lại cho khớp.".to_string());
    }
    Ok(())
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
    use super::validate_gui_form;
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
    const WS_BORDER: u32 = 0x0080_0000;
    const WS_TABSTOP: u32 = 0x0001_0000;
    const WS_VSCROLL: u32 = 0x0020_0000;
    const ES_PASSWORD: u32 = 0x0020;
    const ES_AUTOHSCROLL: u32 = 0x0080;
    const ES_MULTILINE: u32 = 0x0004;
    const ES_READONLY: u32 = 0x0800;
    const BS_DEFPUSHBUTTON: u32 = 0x0001;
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
        fn LoadImageW(h_instance: Hinstance, lp_name: *const u16, u_type: u32, cx: i32, cy: i32, fu_load: u32) -> *mut c_void;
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
        fn GetStockObject(i: i32) -> *mut c_void;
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

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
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
        let hinst = GetModuleHandleW(null());
        let hwnd = CreateWindowExW(
            0,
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
        if list.is_null() { return None; }
        let sel = SendMessageW(list, 0x0188, 0, 0); // LB_GETCURSEL
        if sel < 0 { return None; }
        let mut buf = [0u16; 512];
        let len = SendMessageW(list, 0x0189, sel as usize, buf.as_mut_ptr() as isize).max(0) as usize;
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
        for id in [ID_INSTALL, ID_UNINSTALL, ID_CLOSE, ID_SCAN, ID_CHECK] {
            let btn = GetDlgItem(parent, id as i32);
            if !btn.is_null() {
                EnableWindow(btn, if busy { 0 } else { 1 });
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
        let dir = INSTALL_DIR.get().cloned().unwrap_or_else(|| PathBuf::from(r"C:\ProgramData\QLPM-AI"));
        spawn_worker(hwnd, move |progress| {
            progress("Đang kiểm tra kết nối tới máy giáo viên, thầy chờ vài giây...");
            let check = diagnostics::check_connection_detailed(&room_name, &code);
            let since = qlpm_common::agent_status::now_secs().saturating_sub(180);
            let agent_ok = qlpm_common::agent_status::read_agent_status(&dir)
                .map(|st| st.is_connected_fresh(since, qlpm_common::agent_status::active_console_session_id()))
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
        let password = get_text(hwnd, ID_PASSWORD);
        let confirm = get_text(hwnd, ID_CONFIRM);
        if let Err(e) = validate_gui_form(&room_name, &code, &password, &confirm) {
            set_status(hwnd, &e);
            message(hwnd, &e, MB_ICONERROR);
            return;
        }
        let dir = INSTALL_DIR.get().cloned().unwrap_or_else(|| PathBuf::from(r"C:\ProgramData\QLPM-AI"));
        let selected_ip = selected_teacher_ip(hwnd);
        spawn_worker(hwnd, move |progress| {
            progress("Đang kiểm tra kết nối tới máy giáo viên, thầy chờ vài giây...");
            // Resolve the selected teacher address BEFORE writing config
            // so the agent can fall back to it when UDP discovery later
            // fails. The diagnostic identity itself never counts as the
            // real agent.
            let pre_check = diagnostics::check_connection_detailed(&room_name, &code);
            let mut cli = base_cli(&dir);
            cli.install = true;
            // GUI verifies the real agent itself below; CLI --start-now
            // would duplicate the wait and hide the step-by-step result.
            cli.start_now = false;
            cli.room = Some(diagnostics::room_key_from_input(&room_name, &code));
            cli.password = Some(password);
            cli.server = Some("AUTO".to_string());
            cli.last_teacher_ip = pre_check.teacher_ip.clone().or(selected_ip);
            let install_started_at = qlpm_common::agent_status::now_secs().saturating_sub(1);
            progress("Đang cài đặt máy học sinh, thầy chờ vài giây...");
            let code_rc = run_install(&cli, dir.clone());
            if code_rc != 0 {
                let text = "Cài đặt chưa thành công.\n\nThầy thử:\n1. Đóng cửa sổ này, bấm chuột phải vào CaiDat_QLPM_AI.exe, chọn Run as administrator và bấm Yes.\n2. Kiểm tra MayTram.exe nằm cùng thư mục với bộ cài.\n3. Bấm Cài đặt lại.\n\nNếu vẫn lỗi, thầy chụp màn hình này gửi hỗ trợ.".to_string();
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
                    format!("Cài đặt thành công!\n\nMáy học sinh đã kết nối tới máy giáo viên và sẽ hiện trên màn hình của thầy.\nHãy ghi nhớ mật khẩu giáo viên vừa đặt.{autostart_note}"),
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
        let password = get_text(hwnd, ID_PASSWORD);
        if password.is_empty() {
            let e = "Hãy nhập mật khẩu giáo viên vào ô mật khẩu rồi bấm Gỡ cài đặt.";
            set_status(hwnd, e);
            message(hwnd, e, MB_ICONERROR);
            return;
        }
        let dir = INSTALL_DIR.get().cloned().unwrap_or_else(|| PathBuf::from(r"C:\ProgramData\QLPM-AI"));
        spawn_worker(hwnd, move |progress| {
            progress("Đang gỡ cài đặt và hoàn nguyên cài đặt hệ thống, thầy chờ vài giây...");
            let mut cli = base_cli(&dir);
            cli.uninstall = true;
            cli.password = Some(password);
            if run_uninstall(&cli, dir) == 0 {
                WorkerOutcome::message(
                    "Đã gỡ cài đặt QLPM-AI khỏi máy này và hoàn nguyên cài đặt hệ thống.".to_string(),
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

    unsafe extern "system" fn wnd_proc(hwnd: Hwnd, msg: u32, w_param: usize, l_param: isize) -> isize {
        match msg {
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
                        let text = format!("{} ({})", room.room_name, room.teacher_ip);
                        SendMessageW(list, 0x0180, 0, wide(&text).as_ptr() as isize); // LB_ADDSTRING
                    }
                    if let Some(first) = rooms.first() {
                        SendMessageW(list, 0x0186, 0, 0); // LB_SETCURSEL
                        SetWindowTextW(GetDlgItem(hwnd, ID_ROOM as i32), wide(&first.room_name).as_ptr());
                    }
                }
                set_status(hwnd, &outcome.status);
                if let Some((text, ok)) = &outcome.dialog {
                    message(hwnd, text, if *ok { MB_ICONINFORMATION } else { MB_ICONERROR });
                }
                0
            }
            WM_COMMAND => {
                match w_param & 0xFFFF {
                    ID_INSTALL => do_install(hwnd),
                    ID_SCAN => do_scan(hwnd),
                    ID_CHECK => do_check(hwnd),
                    ID_ROOMLIST => {
                        if (w_param >> 16) & 0xFFFF == LBN_SELCHANGE {
                            let list = GetDlgItem(hwnd, ID_ROOMLIST as i32);
                            let sel = SendMessageW(list, 0x0188, 0, 0);
                            if sel >= 0 {
                                let mut buf = [0u16; 512];
                                let len = SendMessageW(list, 0x0189, sel as usize, buf.as_mut_ptr() as isize).max(0) as usize;
                                let text = String::from_utf16_lossy(&buf[..len.min(511)]);
                                let name = text.rsplit_once(" (").map(|(n, _)| n.to_string()).unwrap_or(text);
                                SetWindowTextW(GetDlgItem(hwnd, ID_ROOM as i32), wide(&name).as_ptr());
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
                hbr_background: GetStockObject(0), // WHITE_BRUSH
                lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(),
                h_icon_sm: app_icon(hinst, true),
            };
            if RegisterClassExW(&wc) == 0 {
                return 1;
            }
            let (w, h) = (560, 700);
            let x = (GetSystemMetrics(0) - w) / 2;
            let y = (GetSystemMetrics(1) - h) / 2;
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
            let font = CreateFontW(
                -16, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 0, 0,
                wide("Segoe UI").as_ptr(),
            );
            let label = |text: &str, y: i32, height: i32| {
                control(hwnd, "STATIC", text, 0, 24, y, 496, height, 0, font)
            };
            label("Cài đặt QLPM-AI cho máy học sinh này — chỉ cần nhấp chuột (Tab để chuyển ô):", 16, 24);
            label("1. Chọn phòng trong mạng LAN:", 44, 24);
            control(hwnd, "LISTBOX", "", WS_BORDER | WS_TABSTOP | WS_VSCROLL, 24, 70, 340, 64, ID_ROOMLIST, font);
            control(hwnd, "BUTTON", "Quét phòng", WS_TABSTOP, 380, 70, 140, 40, ID_SCAN, font);
            label("Tên phòng (tự điền khi chọn, hoặc thầy tự nhập):", 142, 24);
            let room_edit = control(hwnd, "EDIT", "", WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL, 24, 168, 496, 30, ID_ROOM, font);
            label("2. Mã phòng do thầy tự đặt trên máy giáo viên:", 206, 24);
            control(hwnd, "EDIT", "", WS_BORDER | WS_TABSTOP | ES_PASSWORD | ES_AUTOHSCROLL, 24, 232, 496, 30, ID_CODE, font);
            label("3. Mật khẩu giáo viên (từ 10 ký tự, hiện dấu * khi gõ):", 270, 24);
            control(hwnd, "EDIT", "", WS_BORDER | WS_TABSTOP | ES_PASSWORD | ES_AUTOHSCROLL, 24, 296, 496, 30, ID_PASSWORD, font);
            label("4. Nhập lại mật khẩu giáo viên để xác nhận:", 334, 24);
            control(hwnd, "EDIT", "", WS_BORDER | WS_TABSTOP | ES_PASSWORD | ES_AUTOHSCROLL, 24, 360, 496, 30, ID_CONFIRM, font);
            control(hwnd, "BUTTON", "Cài đặt", WS_TABSTOP | BS_DEFPUSHBUTTON, 24, 402, 150, 40, ID_INSTALL, font);
            control(hwnd, "BUTTON", "Kiểm tra kết nối", WS_TABSTOP, 188, 402, 170, 40, ID_CHECK, font);
            control(hwnd, "BUTTON", "Gỡ cài đặt", WS_TABSTOP, 372, 402, 148, 40, ID_UNINSTALL, font);
            let initial_status = if !is_elevated() {
                "Chương trình chưa có quyền quản trị. Hãy đóng cửa sổ này, bấm chuột phải vào CaiDat_QLPM_AI.exe và chọn \"Run as administrator\", hoặc nhấp đúp lại và bấm Yes ở hộp thoại xin quyền."
            } else if existing.is_some() {
                "Máy này đã cài QLPM-AI trước đó. Chọn đúng tên phòng, nhập mã phòng và mật khẩu mới rồi bấm Cài đặt để cập nhật. Nếu máy giáo viên vừa đổi mã phòng, bắt buộc cài lại bằng mã mới. Bấm Gỡ cài đặt cần nhập đúng mật khẩu hiện tại."
            } else {
                "Sẵn sàng cài đặt. Bấm Quét phòng để chọn tên phòng, nhập mã phòng do thầy đặt, rồi bấm Kiểm tra kết nối hoặc Cài đặt. Hai máy cần cùng mạng LAN."
            };
            control(hwnd, "EDIT", initial_status, WS_BORDER | ES_MULTILINE | ES_READONLY | WS_VSCROLL, 24, 456, 496, 150, ID_STATUS, font);
            control(hwnd, "BUTTON", "Đóng", WS_TABSTOP, 370, 618, 150, 36, ID_CLOSE, font);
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
    fn gui_form_validation() {
        assert!(validate_gui_form("Phòng Tin học 1", "phongtin1-2026", "matkhau123", "matkhau123").is_ok());
        assert!(validate_gui_form("", "phongtin1-2026", "matkhau123", "matkhau123").is_err());
        assert!(validate_gui_form("Phòng Tin học 1", "ngan", "matkhau123", "matkhau123").is_err());
        assert!(validate_gui_form("Phòng Tin học 1", "phongtin1-2026", "ngan", "ngan").is_err());
        assert!(validate_gui_form("Phòng Tin học 1", "phongtin1-2026", "matkhau123", "matkhau124").is_err());
    }
}
