# Build & Triển khai QLPM-AI v1.12.10 trên Windows 10/11

## Cách 1 — Tải bản build tự động (`.exe` + `.msi`, không cần cài gì)
1. Vào kho → tab **Actions** → workflow **Windows build (.exe + .msi)**.
2. Chọn lần chạy mới nhất (xanh ✓) → mục **Artifacts** → tải gói **`QLPM-AI-v<phiên bản>-windows-x64.zip`** của đúng lần chạy đó.

Gói phát hành gồm: `QLPM_AI_Server.exe`, `MayTram.exe`, `CaiDat_QLPM_AI.exe`, **`QLPM-AI-Student-v<phiên bản>.msi`** (tên mang đúng phiên bản gói), `docs\`, `BUILD_WINDOWS.md`, `README.md`.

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
   wix build -arch x64 installer\wix\QLPM-AI-Student.wxs -d BinDir=target\release -o dist_win\QLPM-AI-Student-v<phiên bản>.msi
   ```
   Tên file `.msi` phải khớp `Version` trong `installer\wix\QLPM-AI-Student.wxs` (workflow CI kiểm tra điều này và tự đặt tên theo version).
5. File kết quả trong `target\release\` (và `dist_win\`):

| File | Cài ở | Vai trò |
|---|---|---|
| `QLPM_AI_Server.exe` | Máy giáo viên | Server LAN (TCP/UDP) + HTTP API (`--serve`) |
| Giao diện giám sát | Máy giáo viên | Nhúng trong `QLPM_AI_Server.exe`, 100% offline (0 CDN), không có thư mục giao diện rời trong gói |
| `QLPM-AI-Student-v<phiên bản>.msi` | Máy học sinh | Gói cài đặt im lặng (WiX v5) tự chạy `CaiDat_QLPM_AI.exe` |
| `CaiDat_QLPM_AI.exe` | Máy học sinh | Bộ cài đặt thật: mật khẩu gỡ, Scheduled Task, Firewall, WOL (`--quiet`/`--dry-run`/`--params-file`) |
| `MayTram.exe` | Máy học sinh | Agent chạy ngầm: GDI JPEG/HD, SafeGuard, khóa Win32, khóa Cốc Cốc |

## Chuẩn bị trước khi cài (v1.12.10: mã phòng 4 ký tự)
- **Tên phòng + mã phòng đúng 4 ký tự** do thầy tự đặt trên máy giáo viên (lần đầu mở chương trình giáo viên, hoặc **Hồ sơ phòng**). Không còn mã phòng mặc định công khai. Chuỗi secret dài >= 24 ký tự chỉ là đường cài cũ còn được nhận để tương thích, không dùng cho cài mới.
- **Mật khẩu giáo viên**: giáo viên tự chọn, **ít nhất 10 ký tự**, đặt một lần tại máy giáo viên (nút **Cài máy HS**, cạnh **Cập nhật máy HS**), dùng để gỡ cài đặt/mở khóa khẩn cấp. Không gõ mật khẩu này tại máy học sinh khi cài bằng mã phòng; máy học sinh chỉ nhận bản băm đã niêm phong. Không có mật khẩu mặc định.
- **Cách truyền khuyến nghị — file tham số** (bí mật không nằm trên dòng lệnh `msiexec`/bộ cài): script triển khai ghi file `params.txt` vào thư mục chỉ quản trị viên đọc được, bộ cài đọc rồi **xóa file ngay**:
  ```text
  room_name=<tên phòng thầy đã đặt>
  room=<mã phòng đúng 4 ký tự>
  server=AUTO
  ```
  Không ghi mật khẩu giáo viên, không cần mã ghép nối 6 số (chỉ thêm `pairing_code=` khi dùng cách dự phòng, mỗi mã một máy).
- **MSI (`QLPM-AI-Student-v<phiên bản>.msi`) chỉ chấp nhận `PARAMSFILE`** (truyền thẳng `ROOM=`/`PASSWORD=` trên dòng lệnh `msiexec` bị `<Launch>` chặn để tránh lộ mật khẩu và lỗi dấu `"`/`\`).

## Chạy nhanh trên máy giáo viên & máy học sinh
1. **Máy giáo viên** (giao diện đã nhúng trong chương trình, không cần thư mục giao diện rời): nhấp đúp `QLPM_AI_Server.exe` để mở **cửa sổ chương trình QLPM-AI** (không mở trình duyệt; đóng cửa sổ vẫn chạy nền ở khay hệ thống, nhấp biểu tượng khay để mở lại, **Thoát** trong menu khay mới dừng hẳn). Cửa sổ chương trình cần Microsoft Edge WebView2 Runtime (có sẵn trên Windows 11 và hầu hết Windows 10 đã cập nhật); máy chưa có, chương trình báo rõ và tạm mở giao diện bằng trình duyệt. `--serve --open` là cách dòng lệnh cho kỹ thuật viên.

2. **Máy học sinh — Cài im lặng bằng `.msi` (khuyến nghị cho 30–50 máy):**
   Mở PowerShell / CMD bằng **Run as administrator**:
   ```powershell
   msiexec /i QLPM-AI-Student-v<phiên bản>.msi /qn PARAMSFILE=C:\QLPM-Setup\params.txt
   ```
   *(Đổi `server=AUTO` trong file tham số thành IP máy GV nếu mạng chặn UDP broadcast. Cài mới thiếu `PARAMSFILE` sẽ thất bại; truyền trực tiếp `ROOM`/`PASSWORD` qua dòng lệnh MSI cũng bị chặn.)*

3. **Máy học sinh — Hoặc cài bằng `CaiDat_QLPM_AI.exe`:**
   ```powershell
   .\CaiDat_QLPM_AI.exe --install-student --params-file C:\QLPM-Setup\params.txt
   ```
   - `--dry-run`: chỉ in kế hoạch, **tuyệt đối không ghi/xóa file hay sửa hệ thống** (file tham số cũng không bị xóa khi dry-run).
   - `--quiet`: chạy im lặng.
   - Agent tự khởi động ở **lần đăng nhập tiếp theo** của học sinh qua Scheduled Task `QLPM_MayTram_AutoStart` (kèm HKLM Run dự phòng). Thêm `--start-now` nếu muốn yêu cầu task chạy ngay sau khi cài tay.

4. **Nâng cấp / sửa chữa:** chạy lại `.msi` bản mới. Không truyền `PARAMSFILE` thì giữ nguyên secret + mật khẩu cũ (truyền `SERVER` mới vẫn áp dụng); truyền `PARAMSFILE` thì áp dụng thông tin mới. Bộ cài dừng agent theo 2 lớp (`StopAgentImmediate` trước `InstallValidate` + `StopAgentBeforeInstallFiles` quyền SYSTEM trước `InstallFiles`) trước khi thay file.

5. **Gỡ cài đặt trên máy học sinh (yêu cầu mật khẩu GV):**
   ```powershell
   # Cách 1: bộ gỡ hỏi mật khẩu (không hiện trên dòng lệnh)
   C:\ProgramData\QLPM-AI\CaiDat_QLPM_AI.exe --uninstall
   # sau đó gỡ nốt bản ghi MSI bằng quyền quản trị:
   msiexec /x QLPM-AI-Student-v<phiên bản>.msi /qn QLPM_ADMIN_FORCE_UNINSTALL=1

   # Cách 2: gỡ thẳng bằng MSI kèm file tham số chứa password
   msiexec /x QLPM-AI-Student-v<phiên bản>.msi /qn PARAMSFILE=C:\QLPM-Setup\params.txt
   ```
   Thêm `PURGEARCHIVE=1` (MSI) hoặc `--purge-archive` (exe) nếu muốn xóa cả thư mục `Archive` của Clear Desktop; mặc định giữ nguyên. Gỡ qua **Apps and Features** không mật khẩu sẽ **bị chặn**; chỉ quản trị viên mới gỡ được không mật khẩu bằng cờ tường minh `QLPM_ADMIN_FORCE_UNINSTALL=1` / `--admin-force-uninstall`. Khi gỡ, bộ cài dừng agent/watchdog, xóa Scheduled Task + Run key, rule Firewall, config/secret, và hoàn nguyên policy trình duyệt, Fast Startup, hibernate, WOL theo bản sao lưu lúc cài.

> [!IMPORTANT]
> **Thử trước trên 1 máy cô lập** (không nối vào phòng đang dạy) trọn vòng: cài mới → đăng nhập lại kiểm tra agent lên server → nâng cấp/repair → đổi mật khẩu → gỡ sai mật khẩu (phải bị chặn) → gỡ đúng mật khẩu → cài lại. Chỉ triển khai cả phòng khi vòng thử này đạt trên đúng bản Windows/tài khoản học sinh (standard user hay admin) của phòng.

> [!NOTE]
> - Bộ cài cần chạy **Run as administrator** để ghi Registry/Firewall/`schtasks`/WOL/ACL.
> - Cấu hình tách hai file trong `C:\ProgramData\QLPM-AI\`: `agent_config.conf` (không bí mật) và `agent_secret.conf` (secret phòng + hash PBKDF2-HMAC-SHA256 600.000 vòng của mật khẩu GV). ACL: `SYSTEM`/`Administrators` toàn quyền, `Users` chỉ đọc (không sửa/xóa được). Vì agent chạy trong phiên đăng nhập của học sinh nên tài khoản học sinh vẫn *đọc* được file secret; đây là tồn dư đã biết cho tới khi lõi agent chuyển thành Windows Service + helper theo phiên (xem README).
> - Firewall máy học sinh chỉ mở **UDP discovery từ mạng con cục bộ** (`remoteip=LocalSubnet`, `profile=any`); không mở TCP inbound vì agent tự kết nối ra máy giáo viên.
> - **Watchdog** không khóa Task Manager (`DisableTaskMgr`), mà tự chạy lại `MayTram.exe` nếu bị tắt và báo `TamperAttempt` về máy giáo viên. Học sinh có quyền Admin vẫn có thể can thiệp sâu vào hệ thống; QLPM-AI không hứa hẹn chống được quản trị viên cục bộ.
> - **Mở khóa khẩn cấp cục bộ** trên máy học sinh: nhấn **`Ctrl+Alt+Shift+U`** rồi nhập mật khẩu giáo viên.
