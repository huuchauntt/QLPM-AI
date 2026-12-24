# Build QLPM AI vNext trên Windows 10/11

## Cách 1 — Tải bản build tự động (không cần cài gì)
1. Vào repo → tab **Actions** → workflow **Windows build (.exe)**.
2. Chọn lần chạy mới nhất (xanh ✓) → mục **Artifacts** → tải `QLPM-AI-vNext-windows-x64.zip`.

## Cách 2 — Tự build trên máy
1. Cài **Visual Studio Build Tools 2022** (chọn "Desktop development with C++").
2. Cài Rust: https://rustup.rs → chạy `rustup-init.exe` (mặc định MSVC).
3. Mở PowerShell:
   ```powershell
   git clone https://github.com/huuchauntt/qlpm-ai-vnext.git
   cd qlpm-ai-vnext
   cargo test --workspace
   cargo build --workspace --release
   ```
4. File kết quả trong `target\release\`:

| File | Cài ở | Vai trò |
|---|---|---|
| `QuanLiPhongMay_Server.exe` | Máy giáo viên | Server LAN + HTTP API (`--serve`) |
| `teacher-ui\dist\index.html` | Máy giáo viên | Giao diện kiểu NetSupport School |
| `CaiDat_QuanLiPhongMay_vNext.exe` | Máy học sinh | Bộ cài: mật khẩu gỡ, tự khởi động, WOL |
| `MayTram.exe` | Máy học sinh | Agent chạy ngầm, SafeGuard, khóa Cốc Cốc |

> Bộ cài và MayTram cần chạy **Run as administrator** để ghi registry/firewall/schtasks.
> Mật khẩu gỡ cài đặt do giáo viên nhập trực tiếp lúc cài — không lưu trong mã nguồn.
