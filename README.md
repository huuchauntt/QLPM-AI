# QLPM-AI v1.1 (Kiến trúc Rust thuần · 100% Offline)

Mã nguồn **QLPM-AI (v1.1)** xây dựng trên nền **Rust thuần (không phụ thuộc crate ngoài)** + giao diện **NetSupport School Monitor-First** 100% offline (nhúng CSS nội tuyến, không CDN) kết hợp bảng màu Dashboard 5 màu (`#ffffff`, `#a6d9e5`, `#209fbd`, `#ffd467`, `#fdb666`).

## Điểm mới ở v1.1 (Lõi Windows thật & Triển khai 30–50 máy)
- **Chụp màn hình GDI thật + JPEG thuần Rust:** `capture.rs` (`StretchBlt`/`GetDIBits`) + `jpeg.rs` (Baseline DCT ITU-T T.81). Lưới phòng dùng ảnh gọn **JPEG ~320×180** (mỗi 2–3 giây); nhấp đúp 1 máy tự nâng riêng máy đó lên **HD JPEG ~1280×720** (~700–800 ms) qua `SetStreamMode` và trả về thumbnail khi đóng modal (vẫn giữ fallback BMP 160×90).
- **Thực thi lệnh Windows thật (ẩn console):** `win_os.rs` (`FreeConsole()`, `CREATE_NO_WINDOW`) tự nhận `%COMPUTERNAME%` và địa chỉ MAC thật (phục vụ WOL), dùng đúng `%USERPROFILE%\Desktop`, `Desktop\BaiTap`, `Desktop\NopBai`, và lưu rác `Clear Desktop` ra ngoài tại `%LOCALAPPDATA%\QLPM-AI\Archive\clear_<ts>\`.
- **Khóa màn hình Win32 + Watchdog cho máy HS có quyền Admin:** `screen_lock.rs` khóa topmost + hook phím hệ thống `WH_KEYBOARD_LL` (**không chạm `DisableTaskMgr`**), mở khóa khẩn cấp cục bộ bằng `Ctrl+Alt+Shift+U` + mật khẩu SHA-256 của giáo viên. Nếu `MayTram.exe` bị tắt, `--watchdog` tự chạy lại sau 1 giây và đẩy cảnh báo đỏ `TamperAttempt` (`watchdog_restart`) lên máy GV & ghi `violations_live.csv`.
- **Điểm danh HS & Lưu sơ đồ trên server:** Nút **`🪪 Điểm danh HS`** (`RequestCheckIn` → hộp thoại WinForms → `StudentCheckIn`); sơ đồ dãy/số máy lưu bền vững tại `server_data/room_layout.json` (`GET`/`POST /api/layout`).
- **Giao diện 100% offline + Bộ cài im lặng `.msi`:** Gỡ hoàn toàn phụ thuộc Tailwind CDN (nhúng CSS nội tuyến `#qlpm-offline-css`) và đóng gói **WiX v5 `.msi`** (`QLPM-AI-Student-v1.1.msi`) để triển khai hàng loạt qua `msiexec /qn`.

## Cấu trúc Workspace
- `crates/common` (`qlpm-common`): Giao thức khung tin nhắn (`ToAgentCommand`, `SafetyViolationEvent`, `ViolationCategory::TamperAttempt`, `ClearDesktopOptions`, `PowerAction`), giao thức nhị phân TCP (`wire.rs`: thêm `StudentCheckIn`, `SetStreamMode`, `RequestCheckIn`), băm mật khẩu SHA-256 có muối (`password.rs`), gói **Wake-on-LAN 102 byte** (`wol.rs`), và LAN UDP Discovery Beacon (`discovery.rs`).
- `crates/agent` (`MayTram`): Phần mềm Máy Học Sinh chạy ngầm cùng Windows + Watchdog (`--watchdog` / `--worker` / `--selftest` / `--connect` / `--discover` / `--dry-run-os` / `--live-loop` / `--tamper-alert`):
  - `safeguard.rs`: **Always-On SafeGuard** quét nền mỗi 1,2 giây (cooldown 10 giây, `kill_pid`), chặn từ khóa nhạy cảm/18+/bạo lực, giả lập chơi game (BlueStacks, LDPlayer, Nox, MEmu, GameLoop, MuMu) và 4 game (Roblox, Garena, Mini World, Minecraft + lọc thông minh `javaw.exe`).
  - `coccoc_lock.rs`: **Khóa Cốc Cốc 4 lớp** (Policy Registry `BackgroundModeEnabled=0`, `DnsOverHttpsMode="off"`, `QuicAllowed=0`, `URLBlocklist`; Firewall TCP+UDP trừ LAN với subnet `AUTO`; diệt cây tiến trình `browser.exe`; hoàn nguyên sạch `rollback_firewall_lock`).
  - `screen_lock.rs`: Khóa màn hình Win32 topmost + hook `WH_KEYBOARD_LL` (không khóa Task Manager) + mở khóa khẩn cấp `Ctrl+Alt+Shift+U`.
  - `actions.rs` & `win_os.rs`: Mở/Tắt ứng dụng từ xa, tắt hết ứng dụng toàn phòng, **Clear Desktop an toàn** (chuyển rác ra `Archive` có hỗ trợ copy cross-drive), Gửi file vào `Desktop\BaiTap`, Thu bài từ `Desktop\NopBai` (giới hạn 500 MB), điểm danh HS (WinForms), và Tắt/Khởi động lại máy.
  - `capture.rs`, `jpeg.rs` & `net_client.rs`: Chụp màn hình GDI → JPEG 320×180 / HD 1280×720 (fallback BMP), truyền nhị phân TCP/UDP tự động kết nối lại.
  - `config.rs`: Cấu hình bền vững kèm khóa xác thực mật khẩu giáo viên chống học sinh gỡ.
- `crates/installer` (`CaiDat_QLPM_AI`) & `installer/wix/QLPM-AI-Student.wxs`: Bộ cài máy học sinh hỗ trợ `--quiet`/`-q`, `--dry-run`, `--maytram-src`, tự sao chép `MayTram.exe`, ghi `agent_config.conf`, đăng ký `schtasks`/`Run` chạy `--watchdog --config`, mở Firewall, bật WOL, dọn sạch rule `QLPM_Block_Browser_*` & Policy khi gỡ có mật khẩu, và đóng gói `.msi` bằng WiX v5.
- `crates/teacher-core` (`QLPM_AI_Server`): Máy chủ LAN TCP/UDP, cầu nối HTTP/1.1 API (`http_api.rs`: `/api/info`, `/api/stations`, `/api/thumb/<id>`, `/api/violations`, `/api/layout`, `/api/action/stream-mode`, `/api/action/checkin`...), lưu `server_data/room_layout.json` nguyên tử và **Nhật ký vi phạm tự động** CSV UTF-8 BOM (`violation_log.rs`).
- `teacher-ui/dist/index.html`: Giao diện **QLPM-AI v1.1** (Monitor-First NetSupport School + 5 màu Dashboard, **100% offline, 0 CDN**).

## Kiểm thử & Chạy thử nhanh
```bash
cargo test --workspace
```

Khởi chạy Server Giáo viên + mở giao diện tại `http://127.0.0.1:8787`:
```bash
cargo run -p qlpm-teacher -- --serve --room phongmay --http-port 8787
```

Kiểm tra tự động Máy Học Sinh:
```bash
cargo run -p qlpm-agent -- --selftest
```

## Build & Triển khai trên Windows 10/11
Xem chi tiết trong [BUILD_WINDOWS.md](BUILD_WINDOWS.md), [Hướng dẫn Cài đặt & Sử dụng](docs/HUONG_DAN_CAI_DAT_VA_SU_DUNG.md) và [Giới thiệu Chức năng & Quy trình](docs/GIOI_THIEU_CHUC_NANG_VA_QUY_TRINH.md).

> **Lưu ý:** Các phần nâng cao (trình chiếu màn hình GV, chiếu bài bạn, điều khiển chuột/phím từ xa, khóa USB, Tauri 1-click app, tạo câu hỏi AI, Game 3D, sổ điểm vnEdu/SMAS) dự kiến triển khai ở **v1.2**. Trước khi cài toàn phòng 30–50 máy, hãy smoke-test thực tế bản v1.1 trên 1 máy GV + 1–2 máy HS Windows 10/11.
