# Hướng dẫn Cài đặt & Sử dụng **QLPM-AI v1.1**

Tài liệu dành cho **giáo viên Tin học** và **kỹ thuật viên quản lý phòng máy** sử dụng **QLPM-AI v1.1** trên Windows 10/11 (phù hợp phòng **30–50 máy**, kể cả khi máy học sinh có quyền **Admin** và phòng **không có Internet**).

> [!NOTE]
> Phiên bản **v1.1** bổ sung **lõi Windows thật** (chụp màn hình GDI → JPEG 320×180 & HD 1280×720 theo yêu cầu, thực thi lệnh OS ẩn console, khóa màn hình Win32 `WH_KEYBOARD_LL`, Watchdog + cảnh báo `TamperAttempt`, thư mục thật `Desktop\BaiTap`/`Desktop\NopBai`/`Archive`, điểm danh học sinh, lưu sơ đồ trên server, giao diện **100% offline không CDN**, và bộ cài im lặng **`.msi`**). Khuyến nghị **smoke-test thực tế trên 1 máy GV + 1–2 máy HS Windows 10/11** trước khi triển khai toàn phòng. Các mục nâng cao (trình chiếu màn hình GV, chiếu bài bạn, điều khiển chuột/phím từ xa, khóa USB, Tauri 1-click app, tạo câu hỏi AI, Game 3D, sổ điểm vnEdu/SMAS) dự kiến ở **v1.2**.

---

## 1. Yêu cầu hệ thống & Chuẩn bị

| Hạng mục | Máy Giáo viên (Server + UI) | Máy Học sinh (MayTram) |
|---|---|---|
| Hệ điều hành | Windows 10 / 11 (64-bit) | Windows 10 / 11 (64-bit) |
| Quyền chạy | Tài khoản thường hoặc Admin | **Administrator** (bắt buộc khi cài đặt) |
| Mạng | Cùng mạng LAN (không cần Internet) | Cùng mạng LAN với máy giáo viên |
| Trình duyệt | Edge / Chrome / Firefox hiện đại | — |
| Phần cứng bổ sung | — | Card mạng hỗ trợ **Wake-on-LAN (WOL)** nếu muốn bật máy từ xa |

### Các tệp trong gói `QLPM-AI-v1.1-windows-x64.zip`

| Tệp / Thư mục | Đặt ở đâu | Vai trò |
|---|---|---|
| `QLPM_AI_Server.exe` | Máy giáo viên | Máy chủ LAN (TCP/UDP) + cầu nối HTTP API cho giao diện |
| `teacher-ui\` | Máy giáo viên | Giao diện web giám sát **100% offline** (không CDN, chứa `index.html`) |
| `QLPM-AI-Student-v1.1.msi` | Máy học sinh | Gói cài đặt im lặng (WiX v5) cho triển khai hàng loạt |
| `CaiDat_QLPM_AI.exe` | Máy học sinh | Bộ cài thật: mật khẩu gỡ, Watchdog, ACL, Firewall & WOL |
| `MayTram.exe` | Máy học sinh | Agent chạy ngầm: GDI JPEG/HD, SafeGuard, khóa Win32 & khóa Cốc Cốc |
| `docs\`, `BUILD_WINDOWS.md` | Tham khảo | Tài liệu hướng dẫn & tự biên dịch từ mã nguồn |

> [!TIP]
> **Tải gói v1.1 mới nhất:** Vào kho GitHub `huuchauntt/QLPM-AI` → tab **Actions** → chọn lần chạy xanh ✓ mới nhất của **Windows build (.exe + .msi)** → mục **Artifacts** → tải **`QLPM-AI-v1.1-windows-x64.zip`**.

### Bảng cổng mạng (Firewall / LAN)

| Cổng | Giao thức | Mục đích |
|---|---|---|
| `45450` | TCP | Kênh điều khiển, ảnh JPEG 320×180 / HD 1280×720, gửi/thu bài, điểm danh & cảnh báo |
| `45451` | UDP | Phát sóng tự động dò tìm máy chủ giáo viên trong LAN (Beacon) |
| `8787` | TCP (nội bộ `127.0.0.1`) | Cổng mở giao diện giáo viên trên trình duyệt |
| `9` và `7` | UDP Broadcast | Gửi gói Magic Packet **Wake-on-LAN (102 byte)** |

---

## 2. Hướng dẫn Cài đặt

### 2.1. Cài đặt trên **Máy Giáo viên**

1. Tạo thư mục `C:\QLPM-AI\` và giải nén `QLPM-AI-v1.1-windows-x64.zip`, giữ **`QLPM_AI_Server.exe`** và thư mục **`teacher-ui\`** nằm cạnh nhau:
   ```text
   C:\QLPM-AI\
   ├── QLPM_AI_Server.exe
   ├── teacher-ui\
   │   └── index.html
   └── server_data\           (tự động tạo khi chạy)
       ├── room_layout.json   (sơ đồ dãy & số máy lưu bền vững)
       ├── ThuBai\            (bài học sinh nộp về theo từng máy)
       └── logs\              (nhật ký vi phạm CSV UTF-8 BOM)
   ```
2. Cho phép **Windows Defender Firewall** (Inbound, *Private networks*): **TCP `45450`** và **UDP `45451`**.
3. Khởi chạy máy chủ bằng PowerShell tại `C:\QLPM-AI\`:
   ```powershell
   .\QLPM_AI_Server.exe --serve --room phongmay --http-port 8787
   ```
   Các tham số tùy chọn:
   | Tham số | Mặc định | Ý nghĩa |
   |---|---|---|
   | `--room` | `phongmay` | Mã phòng học (máy học sinh phải nhập **trùng khớp**) |
   | `--tcp-port` | `45450` | Cổng TCP nhận kết nối máy học sinh |
   | `--udp-port` | `45451` | Cổng UDP phát dò tìm (`0` để tắt) |
   | `--http-port` | `8787` | Cổng mở giao diện web trên máy giáo viên |
   | `--data-dir` | `.\server_data` | Thư mục lưu `room_layout.json`, bài thu & nhật ký CSV |
   | `--ui-html` | Tự tìm `teacher-ui\dist\index.html` / `teacher-ui\index.html` | Đường dẫn tệp giao diện |
4. Mở trình duyệt tại **`http://127.0.0.1:8787`**. Khi hiện huy hiệu **`🟢 Live Server · Phòng phongmay`** là sẵn sàng (chạy được hoàn toàn không cần Internet).

> [!TIP]
> Có thể tạo `KhoiChay_GV.bat` đặt cạnh `QLPM_AI_Server.exe` để mỗi tiết chỉ cần nhấp đúp:
> ```bat
> @echo off
> start "" "http://127.0.0.1:8787"
> "%~dp0QLPM_AI_Server.exe" --serve --room phongmay --http-port 8787
> ```

---

### 2.2. Cài đặt trên **Máy Học sinh**

> [!IMPORTANT]
> Bắt buộc mở PowerShell / Command Prompt bằng **Run as administrator**.

#### Cách A — Cài im lặng hàng loạt bằng `.msi` (Khuyến nghị cho 30–50 máy)
```powershell
msiexec /i QLPM-AI-Student-v1.1.msi /qn ROOM=phongmay PASSWORD=<MAT_KHAU_GV> SERVER=AUTO
```
- Thay `<MAT_KHAU_GV>` bằng mật khẩu quản trị riêng của giáo viên (tối thiểu 4 ký tự; **không dùng mật khẩu mặc định mẫu trong `.wxs`** cho môi trường thật).
- Nếu mạng phòng máy chặn UDP broadcast hoặc chia nhiều VLAN, thay `SERVER=AUTO` bằng IP cố định của máy giáo viên (VD: `SERVER=192.168.1.100`).
- Bộ cài `.msi` tự giải nén `MayTram.exe` + `CaiDat_QLPM_AI.exe` vào `C:\ProgramData\QLPM-AI\`, gọi `--install-student --quiet` và tự khởi động **Watchdog** ngay lập tức (không cần khởi động lại máy).

#### Cách B — Cài trực tiếp bằng `CaiDat_QLPM_AI.exe`
```powershell
cd C:\ProgramData\QLPM-AI
.\CaiDat_QLPM_AI.exe --install-student --room phongmay --password <MAT_KHAU_GV> --server AUTO
```
Cờ tùy chọn hữu ích:
- `--quiet` / `-q`: Chạy im lặng không in log.
- `--dry-run`: Chỉ ghi `agent_config.conf` và mô phỏng để kiểm thử, không sửa Registry/Firewall/`schtasks`.
- `--maytram-src <path>`: Chỉ định nguồn sao chép `MayTram.exe` nếu đặt khác thư mục.

#### Những gì bộ cài tự động thiết lập:
1. Ghi `agent_config.conf` chứa mã phòng, IP/AUTO, cổng và **mã băm SHA-256 có muối** của mật khẩu GV (không lưu mật khẩu thô).
2. Đăng ký Task tự khởi động `QLPM_MayTram_AutoStart` (`schtasks`) + khóa `HKLM\...\Run` gọi **`MayTram.exe --watchdog --config "<cfg>"`**.
3. Phân quyền `icacls` bảo vệ `C:\ProgramData\QLPM-AI`.
4. Mở Firewall LAN cho TCP `45450` và UDP `45451`.
5. Bật **Wake-on-LAN** trên card mạng (`WakeOnMagicPacket`, `ShutdownWakeOnLan`) và tắt **Fast Startup** (`HiberbootEnabled=0`, `powercfg /h off`).
6. Tự khởi động tiến trình Watchdog ở chế độ ẩn console.

> [!NOTE]
> `MayTram.exe` tự động đọc **`%COMPUTERNAME%`** làm mã máy và tự dò **địa chỉ MAC thật** phục vụ WOL. Khi cần thử nhanh thủ công hoặc kiểm tra chẩn đoán, vẫn có thể chạy:
> ```powershell
> .\MayTram.exe --selftest
> .\MayTram.exe --connect 192.168.1.100:45450 --room phongmay --id MAY01 --student "Nguyễn Minh Anh"
> ```
> Thư mục chuẩn trên máy học sinh: **`%USERPROFILE%\Desktop`**, **`Desktop\BaiTap`** (nhận bài), **`Desktop\NopBai`** (nộp bài), và **`%LOCALAPPDATA%\QLPM-AI\Archive\clear_<ts>\`** (nơi lưu tệp khi Clear Desktop).

*(Tùy chọn 1 lần/máy)* Vào BIOS/UEFI → *Power Management* → bật **Wake on LAN / Power On By PCI-E** để bật máy từ trạng thái tắt nguồn.

### 2.3. Bảo vệ chống tắt & Mở khóa khẩn cấp (Máy HS có quyền Admin)
- **Watchdog (không khóa Task Manager):** QLPM-AI v1.1 **không chỉnh `DisableTaskMgr`**. Nếu học sinh mở Task Manager tắt `MayTram.exe`, tiến trình **Watchdog** tự khởi động lại sau **1 giây** và gửi ngay cảnh báo đỏ **`TamperAttempt` (`watchdog_restart`)** về màn hình giáo viên kèm ghi vào `violations_live.csv`.
- **Mở khóa màn hình khẩn cấp cục bộ:** Khi máy đang bị khóa màn hình Win32 mà mất kết nối LAN, giáo viên nhấn **`Ctrl+Alt+Shift+U`** trên bàn phím máy học sinh và nhập mật khẩu giáo viên (kiểm tra theo mã băm SHA-256) để mở khóa an toàn.

### 2.4. Gỡ cài đặt trên Máy Học sinh (Yêu cầu mật khẩu GV)
```powershell
C:\ProgramData\QLPM-AI\CaiDat_QLPM_AI.exe --uninstall --password <MAT_KHAU_GV>
```
Nhập đúng mật khẩu, bộ gỡ sẽ kết thúc `MayTram.exe`, xóa `schtasks`/Run key, xóa toàn bộ rule Firewall (`QLPM_Allow_LAN_*`, `QLPM_Block_Browser_*`) và xóa sạch các Policy Registry của Cốc Cốc / Chrome / Edge. Nếu sai mật khẩu, bộ gỡ **từ chối thực thi**.

---

## 3. Hướng dẫn Sử dụng Hàng ngày (Dành cho Giáo viên)

### 3.1. Trạng thái kết nối & Điểm danh học sinh
- **`🟢 Live Server · Phòng phongmay`**: Đang kết nối thật tới `QLPM_AI_Server.exe` (tự cập nhật danh sách máy, ảnh JPEG và vi phạm).
- **`🟡 Chế độ Demo · Kết nối lại`**: Chưa thấy server chạy. Bấm để dò lại.
- **`🪪 Điểm danh HS`**: Bấm nút trên thanh công cụ để đẩy hộp thoại WinForms xuống máy học sinh (cả phòng hoặc máy đã chọn) cho học sinh tự điền **Họ tên / Lớp**; tên máy tự cập nhật tức thì trên lưới giáo viên.

### 3.2. Sắp xếp dãy máy & đánh số thứ tự (Lưu trên Server)
1. Bấm **`✏️ Sắp xếp dãy & số máy`**.
2. Thêm / đổi tên / xóa dãy máy; kéo-thả hoặc bấm `◀` `▶` để xếp lại vị trí; sửa số máy; hoặc dùng **`🔢 Đánh số lại`** (tự chia **Đề Lẻ / Đề Chẵn**).
3. Bấm **`💾 Lưu sơ đồ`** → **`✔ Xong`**. Sơ đồ được lưu bền vững trong **`server_data\room_layout.json`** (không bị mất khi xóa bộ nhớ trình duyệt).

### 3.3. Giám sát tối ưu 30–50 máy (JPEG gọn → HD theo yêu cầu)
- Bấm **`👁️ Tập trung giám sát`** để ẩn menu trái & bảng phải, chọn `3–6 cột`, xem `Theo từng dãy` hoặc `Lưới liền mạch`.
- Trên lưới, mỗi máy truyền ảnh **JPEG ~320×180** (mỗi 2–3 giây, huy hiệu **`LIVE JPEG`**) giúp nhẹ mạng LAN.
- **Nhấp đúp** vào bất kỳ máy nào (hoặc bấm `🔍`): server tự yêu cầu riêng máy đó chuyển sang **HD JPEG ~1280×720** (~700–800 ms/khung). Khi **đóng cửa sổ xem lớn**, máy đó tự hạ về `320×180` để tiết kiệm băng thông.
- Trong cửa sổ xem lớn có nút **`🔄 Làm mới ảnh`** và **`📸 Chụp ảnh`** (lưu đúng định dạng `.jpg` hoặc `.bmp`).

### 3.4. Gửi lệnh điều khiển lớp học
Không tích chọn máy → áp dụng cho **toàn bộ máy online** (trừ **Tắt máy** bắt buộc tích chọn trước).

| Thao tác | Cách làm | Kết quả |
|---|---|---|
| Khóa / Mở khóa máy | **`🔒 Khóa`** / **`🔓 Mở khóa`** | Khóa/mở bằng màn hình Win32 topmost + hook `WH_KEYBOARD_LL` (không tắt Task Manager) |
| Che màn hình nghe giảng | **`🖥️ Che màn`** | Hiển thị thông báo chú ý nghe giảng |
| Điểm danh học sinh | **`🪪 Điểm danh HS`** | Hiện hộp thoại nhập Họ tên/Lớp trên máy HS |
| Tắt hết ứng dụng HS | **`⛔ Tắt hết App (Cả phòng)`** | Đóng mọi ứng dụng học sinh, giữ nguyên Windows & `MayTram.exe` |
| Mở 1 ứng dụng cả phòng | **`🚀 Mở 1 App (Cả phòng)`** | Mở đồng loạt Word/Excel/PowerPoint/Python IDLE/Scratch 3/Paint hoặc đường dẫn `.exe`/URL |
| Dọn sạch Desktop | **`🧹 Clear Desktop`** | Giữ `.lnk`, `.url`, `BaiTap`, `NopBai`; chuyển tệp rác vào `%LOCALAPPDATA%\QLPM-AI\Archive\clear_<ts>\` |
| Gửi bài tập | **`📤 Gửi bài`** | Đẩy tệp nhị phân vào **`%USERPROFILE%\Desktop\BaiTap\`** |
| Thu bài làm | **`📥 Thu bài`** | Thu tệp trong **`%USERPROFILE%\Desktop\NopBai\`** (tối đa 500 MB) về `server_data\ThuBai\<MayTram>\` |
| Bật máy từ xa | **`⚡ Bật máy (WOL)`** | Phát Magic Packet 102 byte tới MAC thật của các máy đang tắt |
| Tắt máy từ xa | Tích chọn máy → **`⏻ Tắt máy`** | Gửi lệnh tắt máy có đếm ngược 10 giây |
| Khóa cứng Internet / Cốc Cốc | Tab **`Web, Ứng dụng & USB`** → **`🌐 Bật Khóa Internet Cứng`** | Áp dụng khóa 4 lớp (tự suy ra subnet LAN `AUTO`); tắt khóa sẽ hoàn nguyên firewall sạch |

### 3.5. Nhật ký vi phạm tự động
Mọi vi phạm **SafeGuard** (từ khóa nhạy cảm/18+/bạo lực, giả lập, Roblox, Garena, Mini World, Minecraft, Cốc Cốc) và cảnh báo **`TamperAttempt` (`watchdog_restart`)** đều hiển thị trực tiếp qua `/api/violations` và tự động ghi vào **`server_data\logs\violations_live.csv`** (UTF-8 BOM, mở đúng tiếng Việt trên Excel).

---

## 4. Xử lý sự cố thường gặp

| Hiện tượng | Nguyên nhân thường gặp | Cách khắc phục |
|---|---|---|
| Trình duyệt hiện `Chế độ Demo` dù đã bật server | Mở trực tiếp `index.html` thay vì `http://127.0.0.1:8787` | Truy cập đúng `http://127.0.0.1:8787`; hoặc đổi `--http-port 8788` |
| Máy học sinh không tự dò thấy máy giáo viên | Khác `--room`, khác VLAN, hoặc Firewall chặn UDP `45451` | Kiểm tra trùng `ROOM`; mở UDP `45451` & TCP `45450`; hoặc cài với `SERVER=<IP_GV>` |
| Báo *`TamperAttempt` / `watchdog_restart`* màu đỏ | Học sinh đã tắt `MayTram.exe` bằng Task Manager | Watchdog đã tự bật lại sau 1 giây; kiểm tra nhật ký CSV để nhắc nhở học sinh |
| Mất mạng khi máy đang bị khóa mà cần mở ngay | Máy GV mất kết nối | Nhấn **`Ctrl+Alt+Shift+U`** trên máy HS rồi nhập mật khẩu giáo viên |
| Không thấy tệp khi Thu bài | Học sinh chưa lưu vào `Desktop\NopBai` | Nhắc học sinh lưu bài vào đúng **`Desktop\NopBai`** |
| Không gỡ được phần mềm trên máy HS | Sai mật khẩu GV | Nhập đúng mật khẩu đã đặt lúc cài đặt (`PASSWORD=...`) |
