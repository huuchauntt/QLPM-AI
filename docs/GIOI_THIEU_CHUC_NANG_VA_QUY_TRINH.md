# Giới thiệu Chức năng, Nguyên tắc Hoạt động & Quy trình Sử dụng **QLPM-AI v1.0**

Tài liệu mô tả cấu trúc giao diện từng mục trong **QLPM-AI v1.0**, cách hệ thống vận hành bên trong (mạng LAN, giao thức, bảo mật, SafeGuard, khóa Cốc Cốc 4 lớp) và quy trình chuẩn cho một tiết thực hành phòng máy.

---

## 1. Giới thiệu Chức năng Từng Mục trong Ứng dụng

Giao diện giáo viên thiết kế theo phong cách **NetSupport School (Monitor-First)**, ưu tiên diện tích lớn nhất cho lưới màn hình học sinh, kết hợp bảng màu 5 màu (`#ffffff`, `#a6d9e5`, `#209fbd`, `#ffd467`, `#fdb666`).

### 1.1. Thanh Tiêu đề & Chỉ số nhanh (Header)

| Thành phần | Chức năng | Trạng thái v1.0 |
|---|---|---|
| Logo & tên **QLPM-AI `v1.0`** | Nhận diện phiên bản, trạng thái tiết học (`Giảng dạy thường` / `⏱ THI`) | Live |
| Huy hiệu **Live Server / Chế độ Demo** | Báo trạng thái kết nối tới `QLPM_AI_Server.exe`; bấm để dò lại server hoặc quay về Live | Live |
| Thẻ **Online** (`X/Y`) | Số máy học sinh đang kết nối / tổng máy trong sơ đồ | Live |
| Thẻ **Giơ tay** | Đếm và lọc nhanh máy học sinh đang giơ tay cần hỗ trợ | Demo / UI |
| Thẻ **Cảnh báo** | Đếm và lọc nhanh máy phát sinh vi phạm SafeGuard / web bị chặn | Live |
| Thẻ **Khóa & USB** | Số máy đang khóa màn hình và trạng thái khóa USB | Khóa: Live · USB: UI |
| Thẻ **Bài nộp** | Tỉ lệ máy đã thu được bài về máy chủ giáo viên | Live |
| **`👁️ Tập trung giám sát`** | Ẩn menu trái & bảng chi tiết phải, mở rộng lưới màn hình lên 100% bề ngang | Live |
| **`☰` / `◨ Chi tiết`** | Bật/tắt nhanh thanh menu trái và bảng chi tiết + nhật ký phải | Live |

### 1.2. Thanh Công cụ Hành động (Sticky Action Ribbon)

Luôn bám trên đầu màn hình kể cả khi cuộn phòng 30–40 máy:

| Nút lệnh | Tác dụng | Trạng thái v1.0 |
|---|---|---|
| **`🔒 Khóa`** / **`🔓 Mở khóa`** | Khóa hoặc mở khóa chuột/phím & màn hình trên các máy đã chọn (hoặc cả phòng) | Live |
| **`🖥️ Che màn`** | Che màn hình kèm thông báo *"Chú ý nghe giảng"* | Live |
| **`📡 Chiếu GV`** / **`⭐ Chiếu bài bạn`** | Trình chiếu màn hình giáo viên hoặc màn hình mẫu của 1 học sinh | Giao diện mẫu |
| **`⏱️ Chế độ Thi`** | Bật đếm ngược thi thực hành, tự khóa Internet cứng; khi dừng tự phát lệnh thu bài & khóa máy | Live (Internet/Thu/Khóa) |
| **`🔌 USB: Mở/Khóa`** | Đánh dấu trạng thái khóa/mở cổng USB lưu trữ | Giao diện mẫu |
| **`⛔ Tắt hết App (Cả phòng)`** | Đóng mọi ứng dụng học sinh đang chạy, giữ nguyên tiến trình hệ thống Windows và `MayTram.exe` | Live |
| **`🚀 Mở 1 App (Cả phòng)`** | Mở hộp thoại chọn nhanh (Word, Excel, PowerPoint, Python IDLE, Scratch 3, Paint) hoặc nhập đường dẫn `.exe` / URL để mở đồng loạt (tùy chọn Maximize) | Live |
| **`🧹 Clear Desktop`** | Dọn Desktop an toàn: giữ nguyên shortcut dạy học, chuyển tệp rác vào `Archive` có dấu thời gian | Live |
| **`📤 Gửi bài`** | Mở hộp chọn tệp trên máy GV và gửi dữ liệu nhị phân xuống thư mục `BaiTap` trên máy học sinh | Live |
| **`📥 Thu bài`** | Thu tệp trong thư mục `NopBai` (giới hạn 500 MB) về `server_data\ThuBai\<MayTram>\` | Live |
| **`⚡ Bật máy (WOL)`** | Phát gói Magic Packet 102 byte qua UDP 9/7 tới địa chỉ MAC các máy đang tắt | Live |
| **`⏻ Tắt máy`** | Tắt từ xa các máy **đã tích chọn** (an toàn: từ chối nếu chưa chọn máy nào), đếm ngược 10 giây | Live |
| **`🎮 Game 3D`** | Chế độ trò chơi tương tác Fansipan 3D | Giao diện mẫu |
| **`✏️ Sắp xếp dãy & số máy`** | Mở trình chỉnh sơ đồ (kéo-thả đổi vị trí, thêm/đổi tên/xóa dãy, tự đánh số hàng loạt, lưu `localStorage`) | Live |
| **`Chọn tất cả (N)`** | Chọn nhanh / bỏ chọn toàn bộ máy đang online | Live |

### 1.3. Menu Trái (6 Phân hệ & Bộ lọc)

1. **`Giám sát phòng máy`**: Lưới màn hình trực tiếp theo dãy hoặc liền mạch, tùy chọn 3–6 cột, hiển thị ảnh BMP thật từ máy học sinh (cập nhật mỗi 2 giây) và nút phóng to.
2. **`Trình chiếu & Camera`**: Khu vực quản lý trình chiếu màn hình GV, chiếu bài bạn và giám sát camera PiP *(lộ trình kết nối luồng video ở bản tiếp theo)*.
3. **`Web, Ứng dụng & USB`**: Quản lý **Always-On SafeGuard** (từ khóa nhạy cảm/18+/bạo lực, giả lập game, Roblox, Garena, Mini World, Minecraft), nút **`🌐 Bật Khóa Internet Cứng (Diệt nền Cốc Cốc)`** (Live) và 3 nút mô phỏng vi phạm để giáo viên thử nghiệm cảnh báo.
4. **`Kiểm tra & Thu bài`**: Bật/tắt chế độ thi thực hành, tự chia **Đề Chẵn / Đề Lẻ** theo số máy đã sắp xếp và thu bài tự động.
5. **`Trắc nghiệm AI & Game 3D`**: Khung tích hợp tạo câu hỏi trắc nghiệm bằng AI và 6 trò chơi 3D HTML5 *(lộ trình)*.
6. **`Sổ điểm & Báo cáo`**: Khung nhập/xuất sổ điểm vnEdu/SMAS và báo cáo nhật ký vi phạm CSV.

**Bộ lọc giám sát** (nằm dưới menu trái): Lọc theo trạng thái (`Bình thường`, `Đang giơ tay`, `Cảnh báo Web/App`, `Đang khóa / Che`) và lọc theo dãy máy tùy biến của phòng.

### 1.4. Bảng Chi tiết Phải & Cửa sổ Xem lớn (Modal)
- **Chi tiết máy trạm**: Xem nhanh tên học sinh, dãy, mã đề, IP/MAC, ảnh màn hình, danh sách tiến trình đang mở, CPU/RAM, trạng thái nộp bài, nút khóa/mở riêng từng máy.
- **Nhật ký lớp học (Live)**: Hiển thị tức thời mọi phản hồi `ActionAck` từ máy học sinh và cảnh báo vi phạm SafeGuard.
- **Cửa sổ Xem & Điều khiển HD**: Nhấp đúp vào màn hình học sinh để mở lớn, có nút **`🔄 Làm mới ảnh`**, **`📸 Chụp ảnh`** (tải file `.bmp` về máy GV) và **`Chiếu bài bạn`**.

---

## 2. Nguyên tắc Hoạt động (Kiến trúc Kỹ thuật)

QLPM-AI v1.0 được viết bằng **Rust thuần (không phụ thuộc thư viện ngoài)** nên khởi chạy nhanh, nhẹ máy và dễ đóng gói thành 3 file `.exe` độc lập.

```mermaid
flowchart LR
    UI["Giao diện Giáo viên<br/>(index.html / Tauri v2)"] <-->|"HTTP/1.1 nội bộ<br/>127.0.0.1:8787"| SRV["QLPM_AI_Server.exe<br/>(Teacher Core)"]
    SRV -.->|"UDP 45451 Broadcast<br/>Beacon dò máy"| A1["MayTram.exe<br/>(Máy HS 01)"]
    SRV -.->|"UDP 9/7 Magic Packet<br/>Wake-on-LAN (102B)"| A2["Máy HS đang tắt<br/>(Card mạng WOL)"]
    A1 <-->|"TCP 45450<br/>Giao thức nhị phân"| SRV
    SRV -->|"Ghi file tự động"| DATA["server_data/<br/>ThuBai/ & logs/CSV"]
```

### 2.1. Chu trình Tự kết nối & Giám sát

```mermaid
sequenceDiagram
    participant GV as QLPM_AI_Server (GV)
    participant HS as MayTram (HS)
    GV-->>HS: UDP 45451: QLPM-AI-TEACHER-V1|room_key|tcp_port|label
    HS->>GV: TCP 45450: Hello(room_key, machine_id, hostname, student, mac)
    alt room_key khớp
        GV->>HS: Welcome(accepted=true, thumb_interval_ms=2000)
        HS->>GV: Heartbeat (app đang mở, tiêu đề, CPU/RAM, danh sách tiến trình)
        HS->>GV: ScreenThumb (ảnh BMP 160x90)
    else sai room_key
        GV->>HS: Welcome(accepted=false) & đóng kết nối
    end
    Note over HS,GV: Khi có vi phạm SafeGuard, HS tự khóa & đẩy SafetyViolation → GV ghi CSV
```

### 2.2. Nguyên tắc Bảo mật & Chống gian lận
- **Chống học sinh gỡ cài đặt:** Bộ cài `CaiDat_QLPM_AI.exe` băm mật khẩu giáo viên bằng **SHA-256 có muối (salt ngẫu nhiên)** kết hợp domain prefix `QLPM-AI-v1:` và kiểm tra thời gian hằng (`constant_time_eq`). Khi gỡ phải nhập đúng mật khẩu, nếu sai hệ thống từ chối.
- **Bảo vệ tệp & chống leo thang đường dẫn (Path Traversal):** Cả phía gửi bài (`PushFile`) lẫn phía thu bài (`FileCollected`) đều lọc bỏ `..`, ổ đĩa lạ (`C:\`), ký tự điều khiển và chỉ chấp nhận tên tệp/thư mục con hợp lệ bên trong thư mục được phép.
- **Giới hạn dung lượng thu bài:** Mặc định tối đa **500 MB** để tránh treo máy giáo viên hoặc đầy ổ cứng.
- **Không lưu mật khẩu/khóa API trong mã nguồn:** Mật khẩu gỡ cài đặt do giáo viên nhập trực tiếp lúc cài đặt.

### 2.3. Cơ chế Always-On SafeGuard (Tự động chạy nền)
Ngay khi `MayTram.exe` khởi chạy, động cơ SafeGuard luôn hoạt động với 3 nhóm quy tắc:
1. **Từ khóa nhạy cảm / nội dung 18+ / bạo lực:** Quét tiêu đề cửa sổ & thanh địa chỉ trình duyệt (có xử lý chống chặn nhầm từ hợp lệ).
2. **Phần mềm giả lập chơi game:** BlueStacks, LDPlayer, Nox, MEmu, GameLoop, MuMu.
3. **4 game phổ biến:** Roblox (`RobloxPlayerBeta.exe`), Garena (`Garena.exe`), Mini World (`MiniWorld.exe`), và Minecraft (phân biệt thông minh tiến trình `javaw.exe` để **không khóa nhầm bài tập lập trình Java**).

Khi phát hiện vi phạm: tự đóng tiến trình → tự khóa máy → gửi gói `SafetyViolation` về máy giáo viên → server tự ghi dòng mới vào `server_data\logs\violations_live.csv` (chuẩn UTF-8 BOM).

### 2.4. Cơ chế Khóa triệt để Cốc Cốc (4 lớp)
Sở dĩ khóa Internet thông thường vẫn để lọt TikTok trên thẻ nền Cốc Cốc là do trình duyệt dùng **Background Mode**, **DoH (DNS over HTTPS)**, **QUIC (UDP 443)** và **Sidebar/PiP**. QLPM-AI v1.0 xử lý bằng 4 lớp:

| Lớp | Cơ chế | Tác dụng |
|---|---|---|
| **Lớp 1 · Firewall** | Chặn cả **TCP & UDP 443 (QUIC)** của `browser.exe`, giữ nguyên dải IP LAN máy giáo viên | Ngắt kết nối ngoài nhưng không mất điều khiển lớp học |
| **Lớp 2 · Policy Registry** | Đặt `BackgroundModeEnabled=0`, `DnsOverHttpsMode="off"`, `QuicAllowed=0`, `URLBlocklist` | Tắt chạy nền, chống vượt chặn bằng DoH/QUIC |
| **Lớp 3 · Diệt cây tiến trình** | Kết thúc toàn bộ `browser.exe` (gồm cả icon khay hệ thống & Sidebar/PiP) | Đóng hẳn các thẻ nền đang phát TikTok/video |
| **Lớp 4 · Hoàn nguyên sạch** | Đặt tên rule theo tiền tố `QLPM_Block_*` | Khi mở khóa hoặc gỡ cài đặt sẽ dọn sạch, không làm hỏng mạng máy học sinh |

---

## 3. Quy trình Sử dụng Chuẩn cho 1 Tiết Thực hành

```mermaid
flowchart TD
    B1["1. Trước tiết học<br/>Bật QLPM_AI_Server.exe & mở 127.0.0.1:8787<br/>Bấm ⚡ Bật máy (WOL) nếu máy còn tắt"]
    B2["2. Đầu giờ<br/>Kiểm tra huy hiệu Live Server & số máy Online<br/>Sắp xếp dãy/số máy (chỉ làm 1 lần, tự lưu)"]
    B3["3. Vào bài mới<br/>Bấm ⛔ Tắt hết App → 🚀 Mở 1 App (Word/Python/Scratch)<br/>Hoặc 📤 Gửi bài xuống thư mục BaiTap"]
    B4["4. Trong giờ thực hành<br/>Bật 👁️ Tập trung giám sát (4–6 cột)<br/>Nhấp đúp xem chi tiết máy HS / khóa máy vi phạm"]
    B5["5. Kiểm tra / Thi (nếu có)<br/>Bật ⏱️ Chế độ Thi (tự khóa Internet cứng & đếm ngược)"]
    B6["6. Cuối tiết<br/>Bấm 📥 Thu bài → 🧹 Clear Desktop<br/>Xuất/xem violations_live.csv → Chọn tất cả → ⏻ Tắt máy"]
    B1 --> B2 --> B3 --> B4 --> B5 --> B6
```

### Danh sách kiểm tra nhanh cho Giáo viên (Checklist)
- [ ] **Trước tiết:** Máy giáo viên đã mở `QLPM_AI_Server.exe --serve --room phongmay`.
- [ ] **Đầu giờ:** Đủ số máy học sinh hiện xanh trên lưới; những máy tắt đã bật bằng **WOL**.
- [ ] **Trong tiết:** Mọi vi phạm từ **SafeGuard** đều được ghi tự động tại `server_data\logs\violations_live.csv`.
- [ ] **Cuối tiết:** Đã bấm **`📥 Thu bài`** và kiểm tra thư mục `server_data\ThuBai\` trước khi bấm **`⏻ Tắt máy`**.
