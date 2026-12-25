# Hướng dẫn Cài đặt & Sử dụng **QLPM-AI v1.0**

Tài liệu dành cho **giáo viên Tin học** và **kỹ thuật viên quản lý phòng máy** sử dụng **QLPM-AI v1.0** trên Windows 10/11.

> [!NOTE]
> Phiên bản **v1.0** đã hoạt động thật ở phần kết nối mạng LAN (TCP/UDP), ảnh màn hình BMP, khóa/mở khóa máy, tắt hết ứng dụng, mở 1 ứng dụng cả phòng, Clear Desktop, gửi tệp, thu bài, Wake-on-LAN, tắt/khởi động lại máy từ xa, khóa Cốc Cốc 4 lớp và nhật ký vi phạm CSV. Một số mục nâng cao (trình chiếu màn hình GV thời gian thực, camera PiP, điều khiển chuột/phím trực tiếp, Game 3D HTML5, tạo câu hỏi AI) hiện có **giao diện mẫu (Demo/Lộ trình)** và sẽ được kết nối dần ở các bản tiếp theo.

---

## 1. Yêu cầu hệ thống & Chuẩn bị

| Hạng mục | Máy Giáo viên (Server + UI) | Máy Học sinh (MayTram) |
|---|---|---|
| Hệ điều hành | Windows 10 / 11 (64-bit) | Windows 10 / 11 (64-bit) |
| Quyền chạy | Tài khoản thường hoặc Admin | **Administrator** (bắt buộc khi cài đặt) |
| Mạng | Cùng mạng LAN với phòng máy | Cùng mạng LAN với máy giáo viên |
| Trình duyệt | Edge / Chrome / Firefox hiện đại | — |
| Phần cứng bổ sung | — | Card mạng hỗ trợ **Wake-on-LAN (WOL)** nếu muốn bật máy từ xa |

### Các tệp trong gói `QLPM-AI-v1.0-windows-x64.zip`

| Tệp / Thư mục | Đặt ở đâu | Vai trò |
|---|---|---|
| `QLPM_AI_Server.exe` | Máy giáo viên | Máy chủ LAN (TCP/UDP) + cầu nối HTTP cho giao diện |
| `teacher-ui\` | Máy giáo viên | Giao diện web giám sát (chứa `index.html`) |
| `CaiDat_QLPM_AI.exe` | Máy học sinh | Bộ cài đặt bảo vệ mật khẩu, tự khởi động, ACL & WOL |
| `MayTram.exe` | Máy học sinh | Tác vụ chạy ngầm giám sát, SafeGuard & khóa Cốc Cốc |
| `BUILD_WINDOWS.md` | Tham khảo | Hướng dẫn tự biên dịch từ mã nguồn |

> [!TIP]
> **Tải gói `.exe` mới nhất:** Vào kho GitHub `huuchauntt/QLPM-AI` → tab **Actions** → chọn lần chạy xanh ✓ mới nhất của **Windows build (.exe)** → mục **Artifacts** → tải **`QLPM-AI-v1.0-windows-x64.zip`**.

### Bảng cổng mạng (Firewall / LAN)

| Cổng | Giao thức | Mục đích |
|---|---|---|
| `45450` | TCP | Kênh điều khiển, truyền ảnh màn hình BMP, gửi/thu bài & cảnh báo vi phạm |
| `45451` | UDP | Phát sóng tự động dò tìm máy chủ giáo viên trong LAN (Beacon) |
| `8787` | TCP (nội bộ `127.0.0.1`) | Cổng mở giao diện giáo viên trên trình duyệt |
| `9` và `7` | UDP Broadcast | Gửi gói Magic Packet **Wake-on-LAN (102 byte)** |

---

## 2. Hướng dẫn Cài đặt

### 2.1. Cài đặt trên **Máy Giáo viên**

1. Tạo thư mục, ví dụ `C:\QLPM-AI\`.
2. Giải nén gói `QLPM-AI-v1.0-windows-x64.zip`, giữ nguyên **`QLPM_AI_Server.exe`** và thư mục **`teacher-ui\`** nằm cạnh nhau:
   ```text
   C:\QLPM-AI\
   ├── QLPM_AI_Server.exe
   ├── teacher-ui\
   │   └── index.html
   └── server_data\        (tự động tạo khi chạy)
       ├── ThuBai\         (bài học sinh nộp về theo từng máy)
       └── logs\           (nhật ký vi phạm CSV mở bằng Excel)
   ```
3. Mở **Windows Defender Firewall** → cho phép kết nối vào (Inbound) với:
   - **TCP `45450`** (nhận kết nối từ máy học sinh)
   - **UDP `45451`** (phát beacon tự động dò máy)
   - Khi Windows hiện hộp thoại *Windows Security Alert*, tích chọn **Private networks** → **Allow access**.
4. Mở **PowerShell** tại thư mục `C:\QLPM-AI\` và khởi chạy máy chủ:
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
   | `--data-dir` | `.\server_data` | Thư mục lưu bài thu & nhật ký vi phạm |
   | `--ui-html` | `teacher-ui\dist\index.html` | Tự động tìm `teacher-ui\index.html` nếu chạy từ bản zip |
5. Mở trình duyệt và truy cập: **`http://127.0.0.1:8787`**.
   Khi tiêu đề hiện huy hiệu **`🟢 Live Server · Phòng phongmay`** là đã sẵn sàng.

> [!TIP]
> Có thể tạo một file `KhoiChay_GV.bat` đặt trong `C:\QLPM-AI\` với nội dung sau để mỗi tiết chỉ cần nhấp đúp:
> ```bat
> @echo off
> start "" "http://127.0.0.1:8787"
> "%~dp0QLPM_AI_Server.exe" --serve --room phongmay --http-port 8787
> ```

---

### 2.2. Cài đặt trên **Máy Học sinh**

> [!IMPORTANT]
> Bắt buộc mở PowerShell bằng **Run as administrator** (chuột phải vào PowerShell → *Run as administrator*) để bộ cài đặt được quyền thiết lập Task tự khởi động, ACL bảo vệ thư mục, Firewall và Wake-on-LAN.

1. Chép hai tệp **`CaiDat_QLPM_AI.exe`** và **`MayTram.exe`** vào thư mục **`C:\ProgramData\QLPM-AI\`** (mặc định của bộ cài).
2. Chạy lệnh cài đặt (thay `<MAT_KHAU_GV>` bằng mật khẩu quản trị do giáo viên tự chọn, tối thiểu 4 ký tự):
   ```powershell
   cd C:\ProgramData\QLPM-AI
   .\CaiDat_QLPM_AI.exe --install-student --room phongmay --password <MAT_KHAU_GV> --server AUTO
   ```
   > Không dùng mật khẩu quá dễ đoán. Bộ cài **chỉ lưu mã băm SHA-256 có muối**, không lưu mật khẩu thô.

3. **Bộ cài sẽ tự động chuẩn bị các mục cấu hình Windows sau:**
   - Tạo tệp cấu hình `agent_config.conf` chứa mã phòng, cổng và mã băm mật khẩu.
   - Thiết lập lệnh tự khởi động cùng Windows (`schtasks` + `HKLM\...\Run`).
   - Thiết lập phân quyền `icacls` bảo vệ thư mục khỏi tài khoản học sinh thường.
   - Mở tường lửa LAN cho TCP `45450` và UDP `45451`.
   - Bật **Wake-on-LAN** trên card mạng (`WakeOnMagicPacket`, `ShutdownWakeOnLan`) và tắt **Fast Startup** (`HiberbootEnabled=0`, `powercfg /h off`).

4. **Kiểm tra trước khi dùng cho cả phòng:**
   ```powershell
   .\MayTram.exe --selftest
   ```
   Kết quả `[QLPM-AI v1.0 · MayTram SelfTest OK]` xác nhận SafeGuard, bộ khóa Cốc Cốc 4 lớp và bộ chụp ảnh BMP đều hoạt động bình thường.

5. **Kết nối máy học sinh tới máy giáo viên:**
   - **Tự động dò máy chủ qua LAN (khuyến nghị):**
     ```powershell
     .\MayTram.exe --discover --room phongmay --id MAY01 --student "Nguyễn Minh Anh"
     ```
   - **Kết nối thẳng theo IP máy giáo viên** (khi mạng chặn UDP broadcast):
     ```powershell
     .\MayTram.exe --connect 192.168.1.100:45450 --room phongmay --id MAY01 --student "Nguyễn Minh Anh"
     ```
   - Có thể truyền thêm `--mac AA:BB:CC:DD:EE:01` để giao diện giáo viên lưu địa chỉ MAC phục vụ **Bật máy từ xa (WOL)** và `--workdir C:\QLPM-AI-Work` để chỉ định thư mục làm việc (`Desktop`, `BaiTap`, `NopBai`, `Archive`).

6. *(Tùy chọn)* **Bật Wake-on-LAN trong BIOS/UEFI** của máy học sinh (chỉ làm 1 lần/máy):
   Vào BIOS → *Power Management* → bật **Wake on LAN / Power On By PCI-E** → lưu và khởi động lại.

### 2.3. Gỡ cài đặt trên Máy Học sinh (Bảo vệ bằng mật khẩu)

Chỉ giáo viên hoặc kỹ thuật viên có mật khẩu mới được phép gỡ:
```powershell
C:\ProgramData\QLPM-AI\CaiDat_QLPM_AI.exe --uninstall --password <MAT_KHAU_GV>
```
Nếu học sinh nhập sai mật khẩu, ứng dụng **từ chối gỡ** và giữ nguyên cấu hình bảo vệ.

---

## 3. Hướng dẫn Sử dụng Hàng ngày (Dành cho Giáo viên)

### 3.1. Nhận biết trạng thái kết nối
Trên thanh tiêu đề xanh phía trên cùng:
- **`🟢 Live Server · Phòng phongmay`**: Đang kết nối thật tới `QLPM_AI_Server.exe`. Danh sách máy và ảnh màn hình tự cập nhật mỗi **2 giây**.
- **`🟡 Chế độ Demo · Kết nối lại`**: Chưa thấy `QLPM_AI_Server.exe` chạy. Bấm vào huy hiệu này để dò lại server.
- Khi chưa có máy học sinh nào online ở chế độ Live, màn hình hiện hướng dẫn kết nối nhanh và nút **`🧪 Xem thử 12 máy mẫu`** để giáo viên xem trước bố cục.

### 3.2. Sắp xếp dãy máy & đánh số thứ tự theo phòng thật
1. Trên thanh công cụ, bấm **`✏️ Sắp xếp dãy & số máy`**.
2. Trong khung **Chế độ chỉnh sơ đồ**:
   - **Thêm / Đổi tên / Xóa dãy máy** (VD: `Dãy 1`, `Dãy 2`, `Dãy Cửa sổ`...).
   - **Kéo-thả trực tiếp** thẻ máy sang vị trí hoặc dãy mong muốn, hoặc dùng nút **`◀` `▶`** trên từng thẻ.
   - **Sửa tên/số máy** ngay trong ô nhập trên thẻ.
   - Dùng **`🔢 Đánh số lại`** (tiền tố `MÁY `, bắt đầu từ `1`) để tự đánh số hàng loạt và tự chia **Đề Lẻ / Đề Chẵn**.
3. Bấm **`💾 Lưu sơ đồ`** rồi bấm **`✔ Xong`**. Sơ đồ được lưu bền vững trên trình duyệt.

### 3.3. Tối ưu diện tích khi giám sát 30–40 máy
- Bấm **`👁️ Tập trung giám sát`** để ẩn menu trái và bảng chi tiết phải, mở rộng tối đa lưới màn hình.
- Chọn **Số cột**: `3 cột` (rõ nhất), `4 cột` (tối ưu), `5 cột` (nhiều máy), `6 cột` (phòng 30–40 máy).
- Chuyển đổi giữa **`Theo từng dãy`** và **`Lưới liền mạch`**.
- Nhấp đúp vào bất kỳ màn hình máy nào (hoặc bấm nút **`🔍`**) để mở **cửa sổ xem lớn**, bấm **`🔄 Làm mới ảnh`** hoặc **`📸 Chụp ảnh`** để tải file `.bmp`.

### 3.4. Chọn máy mục tiêu & gửi lệnh
- **Không tích chọn máy nào:** Lệnh áp dụng cho **tất cả máy đang online** (trừ lệnh **Tắt máy** bắt buộc phải tích chọn trước để tránh tắt nhầm).
- **Tích ô vuông trên từng thẻ** (hoặc giữ `Ctrl` + click, hoặc bấm **`Chọn tất cả`**): Lệnh chỉ gửi tới các máy đã chọn.

| Thao tác | Cách làm | Kết quả |
|---|---|---|
| Khóa / Mở khóa máy | Bấm **`🔒 Khóa`** / **`🔓 Mở khóa`** | Khóa hoặc mở màn hình trên máy mục tiêu |
| Che màn hình nghe giảng | Bấm **`🖥️ Che màn`** | Hiển thị thông báo chú ý nghe giảng |
| Tắt hết ứng dụng HS | Bấm **`⛔ Tắt hết App (Cả phòng)`** | Đóng mọi ứng dụng học sinh đang mở, **giữ nguyên Windows & `MayTram.exe`** |
| Mở 1 ứng dụng cả phòng | Bấm **`🚀 Mở 1 App (Cả phòng)`** → chọn Word / Excel / PowerPoint / Python IDLE / Scratch 3 / Paint hoặc nhập đường dẫn `.exe` / URL | Mở đồng loạt (tùy chọn **Maximize**) trên tất cả máy online |
| Dọn sạch Desktop | Bấm **`🧹 Clear Desktop`** | Giữ nguyên shortcut dạy học, chuyển tệp rác vào `Archive` có dấu thời gian |
| Gửi bài tập | Chọn máy → bấm **`📤 Gửi bài`** → chọn tệp trên máy GV | Đẩy tệp nhị phân trực tiếp vào thư mục `BaiTap` của máy học sinh |
| Thu bài làm | Bấm **`📥 Thu bài`** | Thu toàn bộ tệp trong `NopBai` (giới hạn 500 MB) về `server_data\ThuBai\<MayTram>\` |
| Bật máy từ xa | Bấm **`⚡ Bật máy (WOL)`** | Gửi gói Magic Packet 102 byte tới địa chỉ MAC các máy đang tắt |
| Tắt máy từ xa | Tích chọn máy → bấm **`⏻ Tắt máy`** | Gửi lệnh tắt máy có đếm ngược 10 giây |
| Khóa cứng Internet / Cốc Cốc | Vào tab **`Web, Ứng dụng & USB`** → **`🌐 Bật Khóa Internet Cứng`** | Áp dụng khóa 4 lớp (Firewall TCP/UDP 443 + Policy + diệt `browser.exe` chạy nền) |

### 3.5. Theo dõi nhật ký & cảnh báo vi phạm
- Bấm **`◨ Chi tiết`** ở góc trên phải để mở bảng **Chi tiết máy trạm** và **Nhật ký lớp học Live**.
- Mọi phản hồi từ máy học sinh (`ActionAck`) đều hiện tức thời trên thanh trạng thái dưới cùng và trong danh sách nhật ký.
- Mọi vi phạm **SafeGuard** (từ khóa nhạy cảm/18+/bạo lực, giả lập game, Roblox, Garena, Mini World, Minecraft, Cốc Cốc lách nền) được máy chủ tự động ghi vào tệp:
  `server_data\logs\violations_live.csv` (chuẩn **UTF-8 BOM**, mở trực tiếp bằng Excel không bị lỗi font tiếng Việt).

---

## 4. Xử lý sự cố thường gặp

| Hiện tượng | Nguyên nhân thường gặp | Cách khắc phục |
|---|---|---|
| Trình duyệt hiện `Chế độ Demo` dù đã mở server | Mở trực tiếp file `index.html` thay vì `http://127.0.0.1:8787`, hoặc cổng `8787` bị chiếm | Truy cập đúng địa chỉ `http://127.0.0.1:8787`; hoặc đổi cổng bằng `--http-port 8788` |
| Máy học sinh không tự tìm thấy máy giáo viên | Khác mã `--room`, khác VLAN, hoặc Firewall chặn UDP `45451` | Kiểm tra trùng `--room`; mở Firewall UDP `45451` & TCP `45450`; hoặc dùng `--connect <IP_GV>:45450` |
| Báo *Từ chối kết nối: sai mã phòng* | `--room` của học sinh không khớp giáo viên | Chạy lại đúng `--room` với máy giáo viên |
| Không bật được máy bằng WOL | BIOS chưa bật WOL, hoặc Fast Startup chưa tắt | Vào BIOS bật *Wake on LAN*; kiểm tra lại `CaiDat_QLPM_AI.exe` đã chạy bằng Administrator |
| Không thấy tệp khi Thu bài | Học sinh chưa lưu bài vào thư mục `NopBai` | Nhắc học sinh lưu bài vào đúng thư mục `NopBai` trong thư mục làm việc |
| Không gỡ được phần mềm trên máy HS | Nhập sai mật khẩu giáo viên | Nhập đúng mật khẩu đã đặt lúc chạy `--install-student` |
