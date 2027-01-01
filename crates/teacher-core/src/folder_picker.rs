//! Hộp thoại chọn thư mục native của Windows cho máy giáo viên
//! (`SHBrowseForFolderW` qua WinAPI thuần, không thêm dependency).
//!
//! Giáo viên bấm chọn thư mục gửi bài/thu bài bằng chuột; thư mục đang
//! lưu được mở sẵn làm vị trí bắt đầu. Hủy hộp thoại trả `Ok(None)`.
//! Ngoài Windows trả lỗi rõ ràng để giao diện báo đúng, không giả vờ đã
//! chọn. Hộp thoại chạy trên luồng HTTP của yêu cầu đó (các yêu cầu khác
//! vẫn xử lý song song) và chỉ kết thúc khi giáo viên chọn/hủy.

use std::path::{Path, PathBuf};

/// Mở hộp thoại chọn thư mục. `title` hiện trên hộp thoại,
/// `initial_dir` (nếu tồn tại) là thư mục mở sẵn.
pub fn pick_folder(title: &str, initial_dir: Option<&Path>) -> Result<Option<PathBuf>, String> {
    #[cfg(all(windows, not(test)))]
    {
        windows_pick::pick_folder(title, initial_dir)
    }
    #[cfg(any(not(windows), test))]
    {
        let _ = (title, initial_dir);
        Err(
            "Hộp thoại chọn thư mục chỉ mở được trên Windows (máy giáo viên); bản chạy này không phải Windows nên chưa chọn được thư mục."
                .to_string(),
        )
    }
}

/// Mở hộp thoại chọn file cập nhật học sinh (`MayTram.exe` hoặc gói
/// ZIP chứa file đó). `initial_dir` là thư mục lần chọn gần nhất.
pub fn pick_update_package(initial_dir: Option<&Path>) -> Result<Option<PathBuf>, String> {
    #[cfg(all(windows, not(test)))]
    {
        windows_pick::pick_update_package(initial_dir)
    }
    #[cfg(any(not(windows), test))]
    {
        let _ = initial_dir;
        Err(
            "Hộp thoại chọn file cập nhật chỉ mở được trên Windows (máy giáo viên); bản chạy này không phải Windows nên chưa chọn được file."
                .to_string(),
        )
    }
}

#[cfg(all(windows, not(test)))]
mod windows_pick {
    use std::ffi::c_void;
    use std::path::{Path, PathBuf};

    type Hwnd = *mut c_void;
    type Hresult = i32;

    const BIF_RETURNONLYFSDIRS: u32 = 0x0000_0001;
    const BIF_NEWDIALOGSTYLE: u32 = 0x0000_0040;
    const BIF_EDITBOX: u32 = 0x0000_0010;
    const BFFM_INITIALIZED: u32 = 1;
    const BFFM_SETSELECTIONW: u32 = 0x0000_0467;
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const RPC_E_CHANGED_MODE: Hresult = -2147417850; // 0x80010106

    type BrowseCallback = Option<unsafe extern "system" fn(Hwnd, u32, isize, isize) -> i32>;

    #[repr(C)]
    struct BrowseInfoW {
        hwnd_owner: Hwnd,
        pidl_root: *mut c_void,
        psz_display_name: *mut u16,
        lpsz_title: *const u16,
        ul_flags: u32,
        lpfn: BrowseCallback,
        l_param: isize,
        i_image: i32,
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHBrowseForFolderW(bi: *mut BrowseInfoW) -> *mut c_void;
        fn SHGetPathFromIDListW(pidl: *const c_void, psz_path: *mut u16) -> i32;
    }
    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *const c_void, co_init: u32) -> Hresult;
        fn CoUninitialize();
        fn CoTaskMemFree(pv: *mut c_void);
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> Hwnd;
        fn SendMessageW(hwnd: Hwnd, msg: u32, w_param: usize, l_param: isize) -> isize;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Đặt thư mục mở sẵn khi hộp thoại khởi tạo: `l_param` trỏ tới chuỗi
    /// UTF-16 đường dẫn ban đầu (sống suốt lời gọi SHBrowseForFolderW).
    unsafe extern "system" fn browse_callback(
        hwnd: Hwnd,
        msg: u32,
        _l_param: isize,
        lp_data: isize,
    ) -> i32 {
        if msg == BFFM_INITIALIZED && lp_data != 0 {
            SendMessageW(hwnd, BFFM_SETSELECTIONW, 1, lp_data);
        }
        0
    }

    pub fn pick_folder(title: &str, initial_dir: Option<&Path>) -> Result<Option<PathBuf>, String> {
        // BIF_NEWDIALOGSTYLE cần COM STA trên luồng gọi. Nếu luồng đã ở
        // chế độ COM khác (RPC_E_CHANGED_MODE) vẫn dùng tiếp chế độ đó và
        // không CoUninitialize thay chủ sở hữu ban đầu.
        let hr = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED) };
        let com_owned = hr >= 0;
        if hr < 0 && hr != RPC_E_CHANGED_MODE {
            return Err(format!(
                "Không khởi tạo được COM để mở hộp thoại chọn thư mục (mã {hr:#010x})."
            ));
        }

        let title_w = wide(title);
        let initial_w: Option<Vec<u16>> = initial_dir
            .filter(|p| p.is_dir())
            .map(|p| wide(&p.to_string_lossy()));
        let mut display_name = vec![0u16; 260];
        let mut info = BrowseInfoW {
            hwnd_owner: unsafe { GetForegroundWindow() },
            pidl_root: std::ptr::null_mut(),
            psz_display_name: display_name.as_mut_ptr(),
            lpsz_title: title_w.as_ptr(),
            ul_flags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX,
            lpfn: if initial_w.is_some() {
                Some(browse_callback)
            } else {
                None
            },
            l_param: initial_w.as_ref().map(|w| w.as_ptr() as isize).unwrap_or(0),
            i_image: 0,
        };

        let pidl = unsafe { SHBrowseForFolderW(&mut info) };
        let result = if pidl.is_null() {
            // Giáo viên bấm Hủy/đóng hộp thoại: không phải lỗi hệ thống.
            Ok(None)
        } else {
            let mut path_buf = vec![0u16; 32_768];
            let ok = unsafe { SHGetPathFromIDListW(pidl, path_buf.as_mut_ptr()) };
            unsafe { CoTaskMemFree(pidl) };
            if ok == 0 {
                Err("Không đọc được đường dẫn thư mục đã chọn từ hộp thoại Windows.".to_string())
            } else {
                let len = path_buf
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(path_buf.len());
                let path = String::from_utf16_lossy(&path_buf[..len]);
                if path.trim().is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(PathBuf::from(path)))
                }
            }
        };

        if com_owned {
            unsafe { CoUninitialize() };
        }
        result
    }

    #[repr(C)]
    struct OpenFileNameW {
        l_struct_size: u32,
        hwnd_owner: Hwnd,
        h_instance: Hwnd,
        lpstr_filter: *const u16,
        lpstr_custom_filter: *mut u16,
        n_max_cust_filter: u32,
        n_filter_index: u32,
        lpstr_file: *mut u16,
        n_max_file: u32,
        lpstr_file_title: *mut u16,
        n_max_file_title: u32,
        lpstr_initial_dir: *const u16,
        lpstr_title: *const u16,
        flags: u32,
        n_file_offset: u16,
        n_file_extension: u16,
        lpstr_def_ext: *const u16,
        l_cust_data: isize,
        lpfn_hook: *mut c_void,
        lp_template_name: *const u16,
        pv_reserved: *mut c_void,
        dw_reserved: u32,
        flags_ex: u32,
    }

    #[link(name = "comdlg32")]
    extern "system" {
        fn GetOpenFileNameW(ofn: *mut OpenFileNameW) -> i32;
        fn CommDlgExtendedError() -> u32;
    }

    pub fn pick_update_package(initial_dir: Option<&Path>) -> Result<Option<PathBuf>, String> {
        const OFN_HIDEREADONLY: u32 = 0x0000_0004;
        const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
        const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
        const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
        const OFN_EXPLORER: u32 = 0x0008_0000;

        let filter: Vec<u16> = "Gói cập nhật QLPM-AI (MayTram.exe, *.zip)\0MayTram.exe;*.zip\0File MayTram.exe\0MayTram.exe\0Gói ZIP QLPM-AI\0*.zip\0\0"
            .encode_utf16()
            .collect();
        let title = wide("Chọn file cập nhật máy học sinh (MayTram.exe hoặc gói ZIP)");
        let initial_w: Option<Vec<u16>> = initial_dir
            .filter(|p| p.is_dir())
            .map(|p| wide(&p.to_string_lossy()));
        let mut file_buf = vec![0u16; 32_768];
        let mut info = OpenFileNameW {
            l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
            hwnd_owner: unsafe { GetForegroundWindow() },
            h_instance: std::ptr::null_mut(),
            lpstr_filter: filter.as_ptr(),
            lpstr_custom_filter: std::ptr::null_mut(),
            n_max_cust_filter: 0,
            n_filter_index: 1,
            lpstr_file: file_buf.as_mut_ptr(),
            n_max_file: file_buf.len() as u32,
            lpstr_file_title: std::ptr::null_mut(),
            n_max_file_title: 0,
            lpstr_initial_dir: initial_w
                .as_ref()
                .map(|w| w.as_ptr())
                .unwrap_or(std::ptr::null()),
            lpstr_title: title.as_ptr(),
            flags: OFN_EXPLORER
                | OFN_FILEMUSTEXIST
                | OFN_PATHMUSTEXIST
                | OFN_NOCHANGEDIR
                | OFN_HIDEREADONLY,
            n_file_offset: 0,
            n_file_extension: 0,
            lpstr_def_ext: std::ptr::null(),
            l_cust_data: 0,
            lpfn_hook: std::ptr::null_mut(),
            lp_template_name: std::ptr::null(),
            pv_reserved: std::ptr::null_mut(),
            dw_reserved: 0,
            flags_ex: 0,
        };
        if unsafe { GetOpenFileNameW(&mut info) } == 0 {
            let code = unsafe { CommDlgExtendedError() };
            if code == 0 {
                return Ok(None); // Thầy bấm Hủy.
            }
            return Err(format!(
                "Không mở được hộp thoại chọn file cập nhật của Windows (mã {code:#x}). Thầy thử lại hoặc dùng file MayTram.exe cạnh máy giáo viên."
            ));
        }
        let len = file_buf
            .iter()
            .position(|c| *c == 0)
            .unwrap_or(file_buf.len());
        let path = String::from_utf16_lossy(&file_buf[..len]);
        if path.trim().is_empty() {
            Ok(None)
        } else {
            Ok(Some(PathBuf::from(path)))
        }
    }
}
