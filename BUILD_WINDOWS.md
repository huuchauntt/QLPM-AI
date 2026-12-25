# Build & Triển khai QLPM-AI v1.1 trên Windows 10/11

## Cách 1 — Tải bản build tự động (`.exe` + `.msi`, không cần cài gì)
1. Vào kho → tab **Actions** → workflow **Windows build (.exe + .msi)**.
2. Chọn lần chạy mới nhất (xanh ✓) → mục **Artifacts** → tải **`QLPM-AI-v1.1-windows-x64.zip`**.

Gói phát hành gồm: `QLPM_AI_Server.exe`, `MayTram.exe`, `CaiDat_QLPM_AI.exe`, **`QLPM-AI-Student-v1.1.msi`**, thư mục `teacher-ui\`, `docs\`, `BUILD_WINDOWS.md`, `README.md`.

## Cách 2 — Tự build trên máy Windows
1. Cài **Visual Studio Build Tools 2022** (chọn *"Desktop development with C++"*).
2. Cài Rust: https://rustup.rs → chạy `rustup-init.exe` (mặc định MSVC).
3. *(Tùy chọn để xuất file `.msi`)* Cài .NET SDK rồi cài WiX v5:
   ```powershell
   dotnet tool install --global wix --version 5.0.2
   ```
4. Mở PowerShell:
   ```powershell
   git clone https://github.com/huuchauntt/QLPM-AI.git
   cd QLPM-AI
   cargo test --workspace --release
   cargo build --workspace --release
   wix build -arch x64 installer\wix\QLPM-AI-Student.wxs -d BinDir=target\release -o dist_win\QLPM-AI-Student-v1.1.msi
   ```
5. File kết quả trong `target\release\` (và `dist_win\`):

| File | Cài ở | Vai trò |
|---|---|---|
| `QLPM_AI_Server.exe` | Máy giáo viên | Server LAN (TCP/UDP) + HTTP API (`--serve`) |
| `teacher-ui\index.html` | Máy giáo viên | Giao diện giám sát 100% offline (0 CDN) |
| `QLPM-AI-Student-v1.1.msi` | Máy học sinh | Gói cài đặt im lặng (WiX v5) tự chạy `CaiDat_QLPM_AI.exe` |
| `CaiDat_QLPM_AI.exe` | Máy học sinh | Bộ cài đặt thật: mật khẩu gỡ, Watchdog, Firewall, WOL (`--quiet`/`--dry-run`) |
| `MayTram.exe` | Máy học sinh | Agent chạy ngầm: GDI JPEG/HD, SafeGuard, khóa Win32, khóa Cốc Cốc |

## Chạy nhanh trên máy giáo viên & máy học sinh
1. **Máy giáo viên** (giữ `QLPM_AI_Server.exe` và thư mục `teacher-ui` nằm cạnh nhau):
   ```powershell
   .\QLPM_AI_Server.exe --serve --room phongmay --http-port 8787
   ```
   Sau đó mở trình duyệt vào `http://127.0.0.1:8787` để giám sát phòng máy trực tiếp (tự lưu sơ đồ tại `server_data\room_layout.json`).

2. **Máy học sinh — Cài im lặng bằng `.msi` (khuyến nghị cho 30–50 máy):**
   Mở PowerShell / CMD bằng **Run as administrator**:
   ```powershell
   msiexec /i QLPM-AI-Student-v1.1.msi /qn ROOM=phongmay PASSWORD=<MAT_KHAU_GV> SERVER=AUTO
   ```
   *(Thay `<MAT_KHAU_GV>` bằng mật khẩu riêng do giáo viên tự chọn; không dùng giá trị mặc định mẫu trong mã nguồn `.wxs`. Đổi `SERVER=AUTO` thành IP máy GV nếu mạng chặn UDP broadcast.)*

3. **Máy học sinh — Hoặc cài bằng `CaiDat_QLPM_AI.exe`:**
   ```powershell
   .\CaiDat_QLPM_AI.exe --install-student --room phongmay --password <MAT_KHAU_GV> --server AUTO
   ```
   Có thể thêm `--dry-run` để xem trước/chỉ tạo file cấu hình mà chưa chỉnh hệ thống, hoặc `--quiet` để chạy im lặng.

4. **Gỡ cài đặt trên máy học sinh (yêu cầu mật khẩu GV):**
   ```powershell
   C:\ProgramData\QLPM-AI\CaiDat_QLPM_AI.exe --uninstall --password <MAT_KHAU_GV>
   ```

> [!NOTE]
> - Bộ cài và `MayTram.exe` cần chạy **Run as administrator** để ghi Registry/Firewall/`schtasks`/WOL.
> - **Watchdog** không khóa Task Manager (`DisableTaskMgr`), mà tự chạy lại `MayTram.exe` sau 1 giây nếu bị tắt và báo đỏ `TamperAttempt` về máy giáo viên.
> - **Mở khóa khẩn cấp cục bộ** trên máy học sinh: nhấn **`Ctrl+Alt+Shift+U`** rồi nhập mật khẩu giáo viên.
> - Khuyến nghị smoke-test thực tế trên **1 máy GV + 1–2 máy HS Windows 10/11** trước khi triển khai cả phòng 30–50 máy.
