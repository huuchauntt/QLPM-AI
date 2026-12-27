# Giới thiệu Chức năng, Nguyên tắc Hoạt động & Quy trình Sử dụng **QLPM-AI v1.1.1**

Tài liệu mô tả từng mục trong giao diện **QLPM-AI v1.1.1**, kiến trúc lõi Windows thật (JPEG/HD, Watchdog, khóa Win32, khóa Cốc Cốc 4 lớp, hoàn toàn offline) và quy trình chuẩn cho một tiết thực hành phòng **30–50 máy**.

---

## 1. Giới thiệu Chức năng Từng Mục trong Ứng dụng

Giao diện giáo viên thiết kế theo phong cách **NetSupport School (Monitor-First)**, ưu tiên diện tích lớn nhất cho lưới màn hình học sinh, kết hợp bảng màu 5 màu (`#ffffff`, `#a6d9e5`, `#209fbd`, `#ffd467`, `#fdb666`). Từ **v1.1**, giao diện **100% offline** (đã loại bỏ CDN ngoài, nhúng toàn bộ CSS nội tuyến `#qlpm-offline-css`).

### 1.1. Thanh Tiêu đề & Chỉ số nhanh (Header)

| Thành phần | Chức năng | Trạng thái v1.1 |
|---|---|---|
| Logo & tên **QLPM-AI `v1.1`** | Nhận diện phiên bản, trạng thái tiết học (`Giảng dạy thường` / `⏱ THI`) | Live |
| Huy hiệu **Live Server / Chế độ Demo** | Trạng thái kết nối tới `QLPM_AI_Server.exe`; bấm để dò lại server | Live |
| Thẻ **Online** (`X/Y`) | Số máy học sinh đang kết nối / tổng máy trong sơ đồ | Live |
| Thẻ **Giơ tay** | Đếm và lọc nhanh máy học sinh giơ tay cần hỗ trợ | Demo / UI |
| Thẻ **Cảnh báo** | Đếm và lọc nhanh máy vi phạm SafeGuard & cảnh báo `TamperAttempt` | Live |
| Thẻ **Khóa & USB** | Số máy đang khóa màn hình và trạng thái khóa USB do agent kiểm chứng báo về | Live (USB cần thử máy thật) |
| Thẻ **Bài nộp** | Tỉ lệ máy đã thu được bài từ `Desktop\NopBai` về máy chủ giáo viên | Live |
| **`👁️ Tập trung giám sát`** | Ẩn menu trái & bảng phải, mở rộng tối đa lưới màn hình | Live |
| **`☰` / `◨ Chi tiết`** | Bật/tắt thanh menu trái và bảng chi tiết + nhật ký phải | Live |

### 1.2. Thanh Công cụ Hành động (Sticky Action Ribbon)

| Nút lệnh | Tác dụng | Trạng thái v1.1 |
|---|---|---|
| **`🔒 Khóa`** / **`🔓 Mở khóa`** | Khóa/mở màn hình Win32 topmost + hook `WH_KEYBOARD_LL` (không khóa Task Manager) | Live |
| **`🖥️ Che màn`** | Che màn hình kèm thông báo *"Chú ý nghe giảng"* | Chưa dùng được (chưa có lõi máy học sinh) |
| **`🪪 Điểm danh HS`** | Gửi lệnh `RequestCheckIn` mở hộp thoại WinForms nhập Họ tên / Lớp trên máy HS | Live (v1.1) |
| **`📡 Chiếu GV`** / **`⭐ Chiếu bài bạn`** | Trình chiếu màn hình GV hoặc màn hình mẫu của 1 học sinh | Giao diện mẫu (v1.2) |
| **`⏱️ Chế độ Thi`** | Đếm ngược thi thực hành, tự khóa Internet cứng; khi dừng tự thu bài & khóa máy | Live (Internet/Thu/Khóa) |
| **`🔌 USB: Mở/Khóa`** | Khóa/mở USB lưu trữ thật: chính sách `RemovableStorageDevices` theo tài khoản học sinh + thử `USBSTOR Start=4` khi có quyền quản trị, sao lưu/hoàn nguyên giá trị gốc, trạng thái bền vững và áp lại khi agent khởi động. USB đã cắm từ trước có thể cần rút/cắm lại | Live (cần thử máy thật) |
| **`⛔ Tắt hết App (Cả phòng)`** | Đóng mọi ứng dụng học sinh đang mở, giữ nguyên Windows & `MayTram.exe` | Live |
| **`🚀 Mở 1 App (Cả phòng)`** | Mở đồng loạt Word, Excel, PowerPoint, Python IDLE, Scratch 3, Paint hoặc `.exe`/URL (ẩn console khởi chạy) | Live |
| **`🧹 Clear Desktop`** | Giữ `.lnk`, `.url`, `BaiTap`, `NopBai`; chuyển rác vào `%LOCALAPPDATA%\QLPM-AI\Archive\clear_<ts>\` | Live |
| **`📤 Gửi bài`** | Đẩy tệp (tối đa 16 MB) từ thư mục gửi bài giáo viên chọn (nhớ lựa chọn, chọn bằng hộp thoại Windows) xuống `%USERPROFILE%\Desktop\BaiTap\` trên máy học sinh | Live |
| **`📥 Thu bài`** | Thu tệp trong `%USERPROFILE%\Desktop\NopBai\` (giới hạn 500 MB) về `<thư mục thu giáo viên chọn>\<phòng>\<ngày>\<giờ>_<máy>\` (mặc định `server_data\BaiDaThu\...`, nhớ lựa chọn). **Chế độ kiểm tra:** chỉ sau khi máy giáo viên lưu và kiểm chứng đủ số tệp/dung lượng mới xóa đúng các tệp đã thu trên máy học sinh; thu rỗng/lỗi/thiếu thì không xóa | Live |
| **`⚡ Bật máy (WOL)`** | Phát Magic Packet 102 byte qua UDP 9/7 tới địa chỉ MAC thật của các máy đang tắt | Live |
| **`⏻ Tắt máy`** | Tắt từ xa các máy **đã tích chọn** (từ chối nếu chưa chọn máy nào), đếm ngược 10 giây | Live |
| **`🎮 Game 3D`** | Chế độ trò chơi tương tác Fansipan 3D | Giao diện mẫu (v1.2) |
| **`✏️ Sắp xếp dãy & số máy`** | Kéo-thả đổi vị trí, thêm/đổi tên/xóa dãy, tự đánh số hàng loạt, lưu bền vững tại **`server_data\room_layout.json`** | Live (Server) |
| **`Chọn tất cả (N)`** | Chọn nhanh / bỏ chọn toàn bộ máy đang online | Live |

### 1.3. Menu Trái & Bảng Chi tiết Phải
- **6 phân hệ:** `Giám sát phòng máy` (JPEG 320×180 tự cập nhật + `thumb_seq`), `Trình chiếu & Camera` (v1.2), `Web, Ứng dụng & USB` (SafeGuard + Khóa Cốc Cốc 4 lớp), `Kiểm tra & Thu bài`, `Trắc nghiệm AI & Game 3D` (v1.2), `Sổ điểm & Báo cáo` (v1.2 + CSV vi phạm Live).
- **Bảng Chi tiết Phải & Nhật ký Live:** Hiển thị chi tiết máy trạm, `ActionAck` và đồng bộ danh sách vi phạm từ `GET /api/violations` (tối đa 200 mục gần nhất).
- **Cửa sổ Xem lớn (On-Demand HD):** Nhấp đúp màn hình học sinh → tự gửi `POST /api/action/stream-mode?mode=hd` nâng riêng máy đó lên **HD JPEG 1280×720** (~800 ms/khung). Nút **`📸 Chụp ảnh`** lưu `.jpg` (hoặc `.bmp` nếu fallback). Khi đóng modal, tự gửi `mode=thumb` hạ về **320×180**.

---

## 2. Nguyên tắc Hoạt động (Kiến trúc Kỹ thuật v1.1)

QLPM-AI v1.1 viết bằng **Rust thuần (0 crate ngoài)**, chạy **100% offline** trên mạng LAN nội bộ.

```mermaid
flowchart LR
    UI["Cửa sổ chương trình QLPM-AI<br/>(WebView2, index.html 100% offline, 0 CDN)"] <-->|"HTTP/1.1 nội bộ<br/>127.0.0.1:8787"| SRV["QLPM_AI_Server.exe<br/>(Teacher Core v1.1)"]
    SRV -.->|"UDP 45451 Beacon"| A1["MayTram.exe --watchdog<br/>→ --worker (Máy HS)"]
    SRV -.->|"UDP 9/7 WOL 102B"| A2["Máy HS đang tắt"]
    A1 <-->|"TCP 45450 nhị phân<br/>JPEG 320x180 / HD 1280x720"| SRV
    SRV -->|"Lưu nguyên tử & CSV"| DATA["server_data/<br/>room_layout.json, ThuBai/, logs/"]
```

### 2.1. Chu trình Tự kết nối, Chụp JPEG/HD & Điểm danh

```mermaid
sequenceDiagram
    participant GV as QLPM_AI_Server (GV)
    participant WD as MayTram --watchdog
    participant WK as MayTram --worker
    WD->>WK: Khởi chạy ẩn console (tự chạy lại sau 1s nếu bị tắt)
    GV-->>WK: UDP 45451: Beacon phòng học
    WK->>GV: TCP 45450: Hello(room_key, %COMPUTERNAME%, MAC thật)
    GV->>WK: Welcome(accepted=true)
    WK->>GV: Heartbeat + ScreenThumb (JPEG 320x180 qua GDI)
    opt Giáo viên nhấp đúp xem lớn
        GV->>WK: SetStreamMode(hd)
        WK->>GV: ScreenThumb (JPEG 1280x720)
        GV->>WK: SetStreamMode(thumb) (khi đóng modal)
    end
    opt Giáo viên bấm Điểm danh HS
        GV->>WK: RequestCheckIn
        WK->>GV: StudentCheckIn(họ tên, lớp)
    end
    opt Học sinh tắt MayTram bằng Task Manager
        WD->>WK: Restart sau 1s kèm --tamper-alert
        WK->>GV: SafetyViolation(TamperAttempt / watchdog_restart)
    end
```

### 2.2. Bảo mật, Chống tắt & Quyền Admin trên Máy HS
- **Không khóa Task Manager (`DisableTaskMgr`):** Theo định hướng vận hành thực tế, QLPM-AI dùng cơ chế **Watchdog** (tự phục hồi sau 1 giây) + **cảnh báo đỏ `TamperAttempt`** ghi `violations_live.csv` thay vì khóa công cụ hệ thống Windows.
- **Khóa màn hình Win32 + Mở khóa khẩn cấp:** `screen_lock.rs` tạo overlay topmost và chặn `Alt+Tab`, `Alt+F4`, `Win`, `Ctrl+Esc`, `Alt+Esc` qua `WH_KEYBOARD_LL`; nhấn **`Ctrl+Alt+Shift+U`** + mật khẩu giáo viên (PBKDF2) để mở khóa cục bộ khi mất mạng.
- **Bảo vệ gỡ cài đặt:** Không bí mật mặc định; secret phòng >= 24 ký tự do server giáo viên sinh, mật khẩu >= 10 ký tự lưu dạng **PBKDF2-HMAC-SHA256 600.000 vòng** + muối CSPRNG 16 byte trong `agent_secret.conf` (ACL `Users` chỉ đọc; học sinh standard user vẫn đọc được vì agent chạy trong phiên của học sinh — tồn dư đã biết). Một Scheduled Task ONLOGON duy nhất. Gỡ phải xác thực mật khẩu (gỡ không mật khẩu bị chặn trừ cờ quản trị tường minh) và hoàn nguyên task/Run key/firewall/policy/Fast Startup/hibernate/WOL từ bản sao lưu lúc cài.
- **Chống Path Traversal & Giới hạn dung lượng:** Kiểm tra nghiêm ngặt khi gửi bài vào `Desktop\BaiTap`, thu bài từ `Desktop\NopBai` (tối đa 500 MB) và lưu `room_layout.json` (tối đa 512 KB).

### 2.3. Always-On SafeGuard & Khóa Cốc Cốc 4 lớp
- **SafeGuard (luồng nền 1,2s, cooldown 10s):** Chặn từ khóa nhạy cảm/18+/bạo lực, giả lập game (BlueStacks, LDPlayer, Nox, MEmu, GameLoop, MuMu) và 4 game (Roblox, Garena, Mini World, Minecraft — phân biệt thông minh `javaw.exe`). Tự `kill_pid`, khóa màn hình và báo về máy GV.
- **Khóa Cốc Cốc 4 lớp (`coccoc_lock.rs`):** Policy Registry (`BackgroundModeEnabled=0`, `DnsOverHttpsMode="off"`, `QuicAllowed=0`, `URLBlocklist`) + Firewall TCP/UDP trừ subnet LAN (`AUTO` suy ra từ IP GV) + diệt cây tiến trình `browser.exe` + hoàn nguyên sạch (`rollback_firewall_lock`).

### 2.4. Điểm mới kỹ thuật của Bộ cài & HTTP API v1.1
- **HTTP API (`http_api.rs`):** `/api/info` (`version: "v1.1"`), `/api/stations` (kèm `thumb_format`, `thumb_seq`), `/api/thumb/<id>` (`image/jpeg` hoặc `image/bmp`), `GET /api/violations`, `GET`/`POST /api/layout`, `POST /api/action/stream-mode?mode=hd|thumb`, `POST /api/action/checkin`.
- **WiX v5 MSI (`installer/wix/QLPM-AI-Student.wxs`, Version 1.1.1.0):** Triển khai im lặng khuyến nghị `msiexec /i QLPM-AI-Student-v1.1.1.msi /qn PARAMSFILE=<file tham số>` để bí mật không nằm trên dòng lệnh; truyền `ROOM=`/`PASSWORD=` vẫn chạy nhưng lộ trong danh sách tiến trình lúc cài. Cài mới thiếu/yếu tham số sẽ thất bại; nâng cấp/repair không truyền tham số giữ nguyên secret + mật khẩu cũ.

---

## 3. Quy trình Sử dụng Chuẩn cho 1 Tiết Thực hành

```mermaid
flowchart TD
    B1["1. Trước tiết học<br/>Nhấp đúp QLPM_AI_Server.exe mở cửa sổ chương trình<br/>Bấm ⚡ Bật máy (WOL) nếu máy còn tắt"]
    B2["2. Đầu giờ<br/>Kiểm tra Live Server & số máy Online<br/>Bấm 🪪 Điểm danh HS (nếu cần tên/lớp)"]
    B3["3. Vào bài mới<br/>⛔ Tắt hết App → 🚀 Mở 1 App (Word/Python/Scratch)<br/>Hoặc 📤 Gửi bài vào Desktop\\BaiTap"]
    B4["4. Trong giờ thực hành<br/>👁️ Tập trung giám sát (JPEG 320x180)<br/>Nhấp đúp xem HD 1280x720 / Theo dõi TamperAttempt"]
    B5["5. Kiểm tra / Thi<br/>⏱️ Chế độ Thi (tự khóa Internet cứng & Cốc Cốc 4 lớp)"]
    B6["6. Cuối tiết<br/>📥 Thu bài từ Desktop\\NopBai → 🧹 Clear Desktop<br/>Kiểm tra violations_live.csv → Chọn máy → ⏻ Tắt máy"]
    B1 --> B2 --> B3 --> B4 --> B5 --> B6
```

### Lưu ý lộ trình **v1.2** (chưa triển khai trong v1.1)
- Trình chiếu màn hình giáo viên & chiếu bài bạn thời gian thực, điều khiển chuột/phím từ xa.
- Che màn hình nghe giảng (nút giao diện đã có nhưng chưa có lõi phía máy học sinh).
- Đóng gói Tauri v2 1-click cho máy giáo viên, tạo câu hỏi trắc nghiệm AI, Game 3D HTML5 và đồng bộ sổ điểm vnEdu/SMAS.
