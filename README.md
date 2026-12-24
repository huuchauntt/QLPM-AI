# QUẢN LÍ PHÒNG MÁY AI — vNext (Kiến trúc Rust + Tauri v2)

Mã nguồn nền tảng **vNext (v17.0.0-alpha.1)** thiết kế lại từ kiến trúc Ver 16.7.0, sử dụng giao diện **NetSupport School Monitor-First** kết hợp bảng màu Dashboard 5 màu (`#ffffff`, `#a6d9e5`, `#209fbd`, `#ffd467`, `#fdb666`).

## Cấu trúc Workspace
- `crates/common` (`qlpm-common`): Giao thức khung tin nhắn (`ToAgentCommand`, `SafetyViolationEvent`, `ClearDesktopOptions`, `PowerAction`), băm mật khẩu SHA-256 có muối (`password.rs`), gói **Wake-on-LAN 102 byte** (`wol.rs`), và LAN UDP Discovery Beacon (`discovery.rs`).
- `crates/agent` (`MayTram`): Phần mềm Máy Học Sinh chạy ngầm cùng Windows + Watchdog:
  - `safeguard.rs`: **Always-On SafeGuard** tự động chạy nền chặn từ khóa nhạy cảm/18+/bạo lực, giả lập chơi game (BlueStacks, LDPlayer, Nox, MEmu, GameLoop, MuMu) và 4 game (Roblox, Garena, Mini World, Minecraft + lọc thông minh `javaw.exe`). Tự đóng tiến trình, tự khóa máy và đẩy cảnh báo lên máy giáo viên.
  - `coccoc_lock.rs`: **Khóa Cốc Cốc 4 lớp** (Policy Registry `BackgroundModeEnabled=0`, `DnsOverHttpsMode="off"`, `QuicAllowed=0`, `URLBlocklist`; Firewall TCP+UDP trừ LAN; diệt cây tiến trình `browser.exe`; hoàn nguyên sạch `QLPM_*`).
  - `actions.rs`: Mở/Tắt ứng dụng từ xa, **Clear Desktop an toàn** (giữ shortcut + chuyển rác vào lưu tạm có dấu thời gian), Gửi file (chặn path traversal), Thu bài (giới hạn 500 MB), và Tắt/Khởi động lại máy từ xa.
  - `config.rs`: Cấu hình bền vững kèm khóa xác thực mật khẩu giáo viên chống học sinh gỡ.
- `crates/installer` (`CaiDat_QuanLiPhongMay_vNext`): Bộ cài đặt máy học sinh tự động thiết lập:
  - Mật khẩu bảo vệ chống gỡ cài đặt (`--install-student --room ... --password ...` và `--uninstall --password ...`).
  - Task tự khởi động khi bật máy + Watchdog + ACL bảo vệ thư mục cài đặt.
  - **Tự động cấu hình Wake-on-LAN & Bật/Tắt từ xa** (bật `WakeOnMagicPacket`, `ShutdownWakeOnLan`, tắt Fast Startup `HiberbootEnabled=0`, mở Firewall LAN).
- `crates/teacher-core` (`QuanLiPhongMay_Server`): Máy chủ giáo viên quản lý sơ đồ phòng máy tùy biến (`room_layout.rs`: tự thêm/sửa dãy, đánh số lại, chia Đề Chẵn/Lẻ, gửi gói WOL hàng loạt) và **Nhật ký vi phạm tự động** xuất CSV UTF-8 BOM cho Excel (`violation_log.rs`).
- `teacher-ui/`: Khung giao diện **Tauri v2** (Monitor-First NetSupport School + 5 màu Dashboard).

## Kiểm thử & Chạy thử ngay (1 lệnh)
```bash
cargo test --workspace
```

Chạy kiểm tra tự động Máy Học Sinh & Bộ cài đặt:
```bash
cargo run -p qlpm-agent -- --selftest
cargo run -p qlpm-teacher
```

## Build ra file `.exe` trên Windows 10/11
```powershell
cargo build --release --workspace
```
(Với giao diện Tauri v2, cài `@tauri-apps/cli` trong `teacher-ui/` và chạy `npx tauri build` trên máy Windows để đóng gói bộ cài `.exe`/`.msi`.)
