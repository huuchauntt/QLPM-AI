# Build QLPM-AI v1.0 trên Windows 10/11

## Cách 1 — Tải bản build tự động (không cần cài gì)
1. Vào kho → tab **Actions** → workflow **Windows build (.exe)**.
2. Chọn lần chạy mới nhất (xanh ✓) → mục **Artifacts** → tải `QLPM-AI-v1.0-windows-x64.zip`.

## Cách 2 — Tự build trên máy
1. Cài **Visual Studio Build Tools 2022** (chọn "Desktop development with C++").
2. Cài Rust: https://rustup.rs → chạy `rustup-init.exe` (mặc định MSVC).
3. Mở PowerShell:
   ```powershell
   git clone https://github.com/huuchauntt/QLPM-AI.git
   cd QLPM-AI
   cargo test --workspace
   cargo build --workspace --release
   ```
4. File kết quả trong `target\release\`:

| File | Cài ở | Vai trò |
|---|---|---|
| `QLPM_AI_Server.exe` | Máy giáo viên | Server LAN + HTTP API (`--serve`) |
| `teacher-ui\dist\index.html` | Máy giáo viên | Giao diện giám sát kiểu NetSupport School |
| `CaiDat_QLPM_AI.exe` | Máy học sinh | Bộ cài: mật khẩu gỡ, tự khởi động, WOL |
| `MayTram.exe` | Máy học sinh | Agent chạy ngầm, SafeGuard, khóa Cốc Cốc |

## Chạy nhanh trên máy giáo viên & máy học sinh
1. **Máy giáo viên** (chạy trong thư mục chứa `QLPM_AI_Server.exe` và thư mục `teacher-ui`):
   ```powershell
   .\QLPM_AI_Server.exe --serve --room phongmay --http-port 8787 --ui-html teacher-ui\index.html
   ```
   Sau đó mở trình duyệt vào `http://127.0.0.1:8787` để giám sát phòng máy trực tiếp.
2. **Máy học sinh** (chạy PowerShell bằng **Run as administrator**):
   ```powershell
   .\CaiDat_QLPM_AI.exe --install-student --room phongmay --password <MAT_KHAU_GV>
   .\MayTram.exe --discover --room phongmay --id MAY01 --student "Nguyễn Văn A"
   ```

> Bộ cài và `MayTram.exe` cần chạy **Run as administrator** để ghi registry/firewall/schtasks.
> Mật khẩu gỡ cài đặt do giáo viên nhập trực tiếp lúc cài — không lưu trong mã nguồn.
