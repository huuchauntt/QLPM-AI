# QLPM-AI v1.0 (Kiến trúc Rust + Tauri v2)

Mã nguồn **QLPM-AI (v1.0)** xây dựng trên nền Rust thuần + giao diện **NetSupport School Monitor-First** kết hợp bảng màu Dashboard 5 màu (`#ffffff`, `#a6d9e5`, `#209fbd`, `#ffd467`, `#fdb666`).

## Cấu trúc Workspace
- `crates/common` (`qlpm-common`): Giao thức khung tin nhắn (`ToAgentCommand`, `SafetyViolationEvent`, `ClearDesktopOptions`, `PowerAction`), giao thức nhị phân TCP (`wire.rs`), băm mật khẩu SHA-256 có muối (`password.rs`), gói **Wake-on-LAN 102 byte** (`wol.rs`), và LAN UDP Discovery Beacon (`discovery.rs`).
- `crates/agent` (`MayTram`): Phần mềm Máy Học Sinh chạy ngầm cùng Windows + Watchdog:
  - `safeguard.rs`: **Always-On SafeGuard** tự động chạy nền chặn từ khóa nhạy cảm/18+/bạo lực, giả lập chơi game (BlueStacks, LDPlayer, Nox, MEmu, GameLoop, MuMu) và 4 game (Roblox, Garena, Mini World, Minecraft + lọc thông minh `javaw.exe`). Tự đóng tiến trình, tự khóa máy và đẩy cảnh báo lên máy giáo viên.
  - `coccoc_lock.rs`: **Khóa Cốc Cốc 4 lớp** (Policy Registry `BackgroundModeEnabled=0`, `DnsOverHttpsMode="off"`, `QuicAllowed=0`, `URLBlocklist`; Firewall TCP+UDP trừ LAN; diệt cây tiến trình `browser.exe`; hoàn nguyên sạch `QLPM_*`).
  - `actions.rs`: Mở/Tắt ứng dụng từ xa, tắt hết ứng dụng toàn phòng, **Clear Desktop an toàn** (giữ shortcut + chuyển rác vào lưu tạm có dấu thời gian), Gửi file (chặn path traversal), Thu bài (giới hạn 500 MB), và Tắt/Khởi động lại máy từ xa.
  - `capture.rs` & `net_client.rs`: Chụp ảnh màn hình BMP 160x90 và kết nối TCP/UDP tự động với máy chủ giáo viên.
  - `config.rs`: Cấu hình bền vững kèm khóa xác thực mật khẩu giáo viên chống học sinh gỡ.
- `crates/installer` (`CaiDat_QLPM_AI`): Bộ cài đặt máy học sinh tự động thiết lập:
  - Mật khẩu bảo vệ chống gỡ cài đặt (`--install-student --room ... --password ...` và `--uninstall --password ...`).
  - Task tự khởi động khi bật máy + Watchdog + ACL bảo vệ thư mục cài đặt.
  - **Tự động cấu hình Wake-on-LAN & Bật/Tắt từ xa** (bật `WakeOnMagicPacket`, `ShutdownWakeOnLan`, tắt Fast Startup `HiberbootEnabled=0`, mở Firewall LAN).
- `crates/teacher-core` (`QLPM_AI_Server`): Máy chủ giáo viên chạy LAN TCP/UDP server, cầu nối HTTP/1.1 API (`http_api.rs`), quản lý sơ đồ phòng máy tùy biến (`room_layout.rs`) và **Nhật ký vi phạm tự động** xuất CSV UTF-8 BOM cho Excel (`violation_log.rs`).
- `teacher-ui/`: Giao diện **QLPM-AI v1.0** (Monitor-First NetSupport School + 5 màu Dashboard), kết nối trực tiếp API thời gian thực với `QLPM_AI_Server`.

## Kiểm thử & Chạy thử ngay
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

## Build ra file `.exe` trên Windows 10/11
Xem chi tiết trong [BUILD_WINDOWS.md](BUILD_WINDOWS.md), hoặc chạy trực tiếp:
```powershell
cargo build --release --workspace
```
