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
pub fn validate_gui_form(room: &str, password: &str, confirm: &str) -> Result<(), String> {
    if room.trim().chars().count() < 24 {
        return Err(
            "Mã bí mật phòng chưa đúng: hãy sao chép mã dài từ giao diện máy giáo viên (nút \"Mã phòng\") rồi dán vào ô đầu tiên."
                .to_string(),
        );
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
    use crate::provisioning;
    use crate::{is_elevated, run_install, run_uninstall, Cli};
    use std::ffi::c_void;
    use std::path::PathBuf;
    use std::ptr::{null, null_mut};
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
        fn TranslateMessage(lp_msg: *const Msg) -> i32;
        fn DispatchMessageW(lp_msg: *const Msg) -> isize;
        fn PostQuitMessage(n_exit_code: i32);
        fn GetDlgItem(hwnd_dlg: Hwnd, n_id_dlg_item: i32) -> Hwnd;
        fn GetWindowTextW(hwnd: Hwnd, lp_string: *mut u16, n_max_count: i32) -> i32;
        fn SetWindowTextW(hwnd: Hwnd, lp_string: *const u16) -> i32;
        fn SendMessageW(hwnd: Hwnd, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn EnableWindow(hwnd: Hwnd, b_enable: i32) -> i32;
        fn SetFocus(hwnd: Hwnd) -> Hwnd;
        fn MessageBoxW(hwnd: Hwnd, text: *const u16, caption: *const u16, u_type: u32) -> i32;
        fn GetSystemMetrics(index: i32) -> i32;
        fn LoadCursorW(h_instance: Hinstance, lp_cursor_name: *const u16) -> *mut c_void;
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

    unsafe fn set_status(parent: Hwnd, text: &str) {
        let status = GetDlgItem(parent, ID_STATUS as i32);
        if !status.is_null() {
            SetWindowTextW(status, wide(text).as_ptr());
            UpdateWindow(status);
            UpdateWindow(parent);
        }
    }

    unsafe fn set_busy(parent: Hwnd, busy: bool) {
        for id in [ID_INSTALL, ID_UNINSTALL, ID_CLOSE] {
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

    unsafe fn do_install(hwnd: Hwnd) {
        let room = get_text(hwnd, ID_ROOM);
        let password = get_text(hwnd, ID_PASSWORD);
        let confirm = get_text(hwnd, ID_CONFIRM);
        if let Err(e) = validate_gui_form(&room, &password, &confirm) {
            set_status(hwnd, &e);
            message(hwnd, &e, MB_ICONERROR);
            return;
        }
        let dir = INSTALL_DIR.get().cloned().unwrap_or_else(|| PathBuf::from(r"C:\ProgramData\QLPM-AI"));
        set_busy(hwnd, true);
        set_status(
            hwnd,
            "Đang cài đặt máy học sinh, thầy chờ vài giây...\r\n- Chép chương trình và ghi cấu hình\r\n- Đăng ký tự khởi động khi đăng nhập\r\n- Thiết lập tường lửa mạng nội bộ",
        );
        let mut cli = base_cli(&dir);
        cli.install = true;
        cli.start_now = true;
        cli.room = Some(room.trim().to_string());
        cli.password = Some(password);
        cli.server = Some("AUTO".to_string());
        let code = run_install(&cli, dir);
        set_busy(hwnd, false);
        if code == 0 {
            let ok = "Cài đặt thành công!\r\n\r\nMáy học sinh sẽ tự kết nối về máy giáo viên. Thầy quay lại giao diện máy giáo viên để kiểm tra máy đã hiện trong lưới màn hình chưa.\r\n\r\nHãy ghi nhớ mật khẩu giáo viên vừa đặt: dùng để mở khóa khẩn cấp và gỡ cài đặt.";
            set_status(hwnd, ok);
            message(hwnd, ok, MB_ICONINFORMATION);
        } else {
            let err = "Cài đặt chưa thành công. Thầy kiểm tra lại mã bí mật phòng (sao chép từ giao diện máy giáo viên) rồi bấm Cài đặt lại. Nếu vẫn lỗi, chụp màn hình này gửi hỗ trợ.";
            set_status(hwnd, err);
            message(hwnd, err, MB_ICONERROR);
        }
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
        set_busy(hwnd, true);
        set_status(hwnd, "Đang gỡ cài đặt và hoàn nguyên cài đặt hệ thống, thầy chờ vài giây...");
        let mut cli = base_cli(&dir);
        cli.uninstall = true;
        cli.password = Some(password);
        let code = run_uninstall(&cli, dir);
        set_busy(hwnd, false);
        if code == 0 {
            let ok = "Đã gỡ cài đặt QLPM-AI khỏi máy này và hoàn nguyên cài đặt hệ thống.";
            set_status(hwnd, ok);
            message(hwnd, ok, MB_ICONINFORMATION);
        } else {
            let err = "Gỡ cài đặt chưa thành công. Mật khẩu giáo viên có thể chưa đúng; hãy nhập lại rồi thử lại.";
            set_status(hwnd, err);
            message(hwnd, err, MB_ICONERROR);
        }
    }

    unsafe extern "system" fn wnd_proc(hwnd: Hwnd, msg: u32, w_param: usize, l_param: isize) -> isize {
        match msg {
            WM_COMMAND => {
                match w_param & 0xFFFF {
                    ID_INSTALL => do_install(hwnd),
                    ID_UNINSTALL => do_uninstall(hwnd),
                    ID_CLOSE => {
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
                h_icon: null_mut(),
                h_cursor: LoadCursorW(null_mut(), 32512usize as *const u16),
                hbr_background: GetStockObject(0), // WHITE_BRUSH
                lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(),
                h_icon_sm: null_mut(),
            };
            if RegisterClassExW(&wc) == 0 {
                return 1;
            }
            let (w, h) = (560, 520);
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
            label("Cài đặt QLPM-AI cho máy học sinh này — chỉ cần nhấp chuột:", 16, 24);
            label("1. Mã bí mật phòng (sao chép từ giao diện máy giáo viên, nút \"Mã phòng\", rồi dán vào đây):", 48, 40);
            let room_edit = control(
                hwnd, "EDIT", "", WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL,
                24, 92, 496, 30, ID_ROOM, font,
            );
            label("2. Mật khẩu giáo viên (từ 10 ký tự, hiện dấu * khi gõ):", 132, 24);
            control(
                hwnd, "EDIT", "", WS_BORDER | WS_TABSTOP | ES_PASSWORD | ES_AUTOHSCROLL,
                24, 158, 496, 30, ID_PASSWORD, font,
            );
            label("3. Nhập lại mật khẩu giáo viên để xác nhận:", 196, 24);
            control(
                hwnd, "EDIT", "", WS_BORDER | WS_TABSTOP | ES_PASSWORD | ES_AUTOHSCROLL,
                24, 222, 496, 30, ID_CONFIRM, font,
            );
            control(
                hwnd, "BUTTON", "Cài đặt", WS_TABSTOP | BS_DEFPUSHBUTTON,
                24, 266, 150, 40, ID_INSTALL, font,
            );
            control(
                hwnd, "BUTTON", "Gỡ cài đặt", WS_TABSTOP,
                188, 266, 150, 40, ID_UNINSTALL, font,
            );
            control(
                hwnd, "BUTTON", "Đóng", WS_TABSTOP,
                370, 266, 150, 40, ID_CLOSE, font,
            );
            let initial_status = if !is_elevated() {
                "Chương trình chưa có quyền quản trị. Hãy đóng cửa sổ này, bấm chuột phải vào CaiDat_QLPM_AI.exe và chọn \"Run as administrator\", hoặc nhấp đúp lại và bấm Yes ở hộp thoại xin quyền."
            } else if existing.is_some() {
                "Máy này đã cài QLPM-AI trước đó. Bấm Cài đặt sẽ cập nhật và đặt mật khẩu giáo viên mới theo ô nhập phía trên. Bấm Gỡ cài đặt cần nhập đúng mật khẩu hiện tại."
            } else {
                "Sẵn sàng cài đặt. Máy học sinh và máy giáo viên cần cùng mạng LAN. Sau khi cài, máy sẽ tự hiện trên giao diện máy giáo viên."
            };
            control(
                hwnd, "EDIT", initial_status,
                WS_BORDER | ES_MULTILINE | ES_READONLY | WS_VSCROLL,
                24, 322, 496, 140, ID_STATUS, font,
            );
            ShowWindow(hwnd, SW_SHOWNORMAL);
            UpdateWindow(hwnd);
            SetFocus(room_edit);
            let mut msg = Msg::default();
            loop {
                let rc = GetMessageW(&mut msg, null_mut(), 0, 0);
                if rc <= 0 {
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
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
        assert!(validate_gui_form(&"a".repeat(64), "matkhau123", "matkhau123").is_ok());
        assert!(validate_gui_form("1234567890", "matkhau123", "matkhau123").is_err());
        assert!(validate_gui_form(&"a".repeat(64), "ngan", "ngan").is_err());
        assert!(validate_gui_form(&"a".repeat(64), "matkhau123", "matkhau124").is_err());
    }
}
