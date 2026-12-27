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

    type BrowseCallback =
        Option<unsafe extern "system" fn(Hwnd, u32, isize, isize) -> i32>;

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

    pub fn pick_folder(
        title: &str,
        initial_dir: Option<&Path>,
    ) -> Result<Option<PathBuf>, String> {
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
            l_param: initial_w
                .as_ref()
                .map(|w| w.as_ptr() as isize)
                .unwrap_or(0),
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
                Err(
                    "Không đọc được đường dẫn thư mục đã chọn từ hộp thoại Windows."
                        .to_string(),
                )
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
}
