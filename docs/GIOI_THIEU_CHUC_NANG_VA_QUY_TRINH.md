# Giới thiệu Chức năng, Nguyên tắc Hoạt động & Quy trình Sử dụng **QLPM-AI v1.12.10**

Tài liệu mô tả từng mục trong giao diện **QLPM-AI v1.12.10**, kiến trúc Windows thật (JPEG/HD, điều khiển chuột/phím từ xa, Watchdog, khóa Win32, khóa USB, khóa Cốc Cốc 4 lớp, cửa sổ WebView2, 100% offline) và quy trình chuẩn cho phòng **30–50 máy**.

---

## 1. Giới thiệu Chức năng Từng Mục trong Ứng dụng

Giao diện giáo viên thiết kế theo phong cách **NetSupport School (Monitor-First)**, ưu tiên diện tích lớn nhất cho lưới màn hình học sinh, kết hợp bảng màu 5 màu (`#ffffff`, `#a6d9e5`, `#157a94`, `#ffd467`, `#fdb666`). Giao diện **100% offline**, nhúng thẳng trong chương trình máy giáo viên (không CDN, không thư mục giao diện rời trong gói phát hành).

### 1.1. Thanh Tiêu đề & Chỉ số nhanh (Header)

| Thành phần | Chức năng | Trạng thái v1.12.10 |
|---|---|---|
| Logo & tên **QLPM-AI `v1.12.10`** | Nhận diện phiên bản; dải trạng thái ca thi hiện lớp/trạng thái/thời gian còn lại/đã nộp khi còn ca chưa thu đủ | Live |
| Huy hiệu **Live / Xem thử Demo · 40 máy mẫu** | Trạng thái kết nối tới `QLPM_AI_Server.exe`; Demo là phòng mẫu 40 máy (4 dãy × 10) dùng chung giao diện/code thật, chỉ khác dữ liệu giả, lệnh chỉ mô phỏng; từng panel có dữ liệu mẫu tương ứng (Kiểm tra đủ 5 tab, Gửi/Thu file mẫu, Điện thoại QR/PIN mẫu, Trình chiếu đang chiếu mẫu) và không hiện dữ liệu thật khi chuyển Live→Demo; bấm huy hiệu để quay lại Live/dò lại server; đang Live mất kết nối thì giữ lưới thật làm mờ + băng đỏ “Mất kết nối, dữ liệu lúc HH:MM”, khóa nút lệnh, không tự sang Demo | Live |
| **Máy > Hồ sơ phòng** | Tạo/sửa/xóa/chuyển nhiều phòng học ngay trong ứng dụng không cần khởi động lại | Live |
| **Sửa tường lửa** | Kiểm tra & sửa tự động tường lửa Windows cho TCP `45450` / UDP `45451` | Live |
| Thẻ **Online** (`X/Y`) | Số máy học sinh đang kết nối / tổng máy trong sơ đồ | Live |
| Thẻ **Giơ tay** | Đếm và lọc nhanh máy học sinh đang giơ tay cần hỗ trợ | Live |
| Thẻ **Cảnh báo** | Đếm và lọc nhanh máy vi phạm SafeGuard & cảnh báo `TamperAttempt` | Live |
| Thẻ **Khóa & USB** | Số máy đang khóa màn hình và trạng thái khóa USB do agent kiểm chứng báo về | Live |
| Thẻ **Bài nộp** | Tỉ lệ máy đã thu được bài từ `Desktop\NopBai` về máy chủ giáo viên | Live |
| **`👁️ Tập trung giám sát`** | Ẩn menu trái & bảng phải, mở rộng tối đa lưới màn hình | Live |
| **`☰` / `◨ Chi tiết`** | Bật/tắt thanh menu trái và bảng chi tiết + nhật ký phải | Live |

### 1.2. Thanh Công cụ Hành động (Sticky Action Ribbon / Menu xổ xuống)

| Nút lệnh | Tác dụng | Trạng thái v1.12.10 |
|---|---|---|
| **Khóa màn hình / Mở khóa màn hình** | Khóa/mở màn hình Win32 topmost + hook `WH_KEYBOARD_LL` (không khóa Task Manager, scale DPI) | Live |
| **`🌐 Khóa/Mở Internet`** | Khóa cứng 4 lớp Cốc Cốc / trình duyệt (nằm trong menu **Khóa**) | Live |
| **Trình chiếu** | Chiếu màn hình giáo viên hoặc bài bạn; máy thuộc ca thi bị chặn/hoãn để không ghi vi phạm oan | Live |
| **Điểm danh** | Bảng điểm danh bắt buộc nhập Họ tên + Lớp, lưu theo `(room, date, period, machine_id)` | Live |
| **`📡 Chiếu GV`** / **`⭐ Chiếu bài bạn`** | Chiếu màn hình GV hoặc bài mẫu 1 học sinh, 1280×720, hồ sơ Slide 8/10/12 fps, Video mượt JPEG 15/18/20 fps hoặc H.264 thật 24–30 fps (Media Foundation, chỉ chiếu màn hình GV, máy không hỗ trợ tự nhận JPEG dự phòng) tự điều tiết khi quá tải, khung tĩnh chỉ gửi nhịp giữ ~1 fps, máy chậm tự bỏ khung, thống kê rớt khung từng máy; tùy chọn **Âm thanh kèm hình chiếu** (mặc định tắt, chỉ chiếu màn hình GV) phát tiếng đầu ra máy GV tới máy học sinh, khoảng 0,35 Mbps/máy | Live |
| **Lịch phòng** | Bảng thứ 2–thứ 7, sáng/chiều 5 tiết, lọc theo phòng, lặp theo học kỳ, chặn trùng lịch, xóa một buổi trong chuỗi | Live |
| **Cài đặt > Kết nối Điện thoại** | Điều khiển từ điện thoại cùng LAN qua QR + PIN 6 số hiện trên máy GV, mặc định tắt, điện thoại chỉ xem lịch | Live |
| **Vừa cả phòng / Chế độ đơn giản / Cỡ chữ lớn** | Lưới tự chọn cột cho 32–40 máy không cuộn ở 1366×768; chế độ đơn giản chỉ Khóa/Chặn, Gửi/Thu, Kiểm tra, Trình chiếu; cỡ chữ lớn cho máy chiếu; nhãn trạng thái chữ trên thẻ, lọc Giơ tay/Cảnh báo có Bỏ lọc, thanh lệnh khi chọn máy | Live |
| **Kiểm tra** | Panel 5 tab tổ chức ca lý thuyết/thực hành, phòng chờ, chấm bài, phúc khảo; thu bài hai pha có kiểm SHA-256 | Live |
| **Khóa USB / Mở USB** | Khóa/mở USB lưu trữ thật (`RemovableStorageDevices` + `USBSTOR Start=4` khi đủ quyền) | Live |
| **`⛔ Tắt hết App`** / **`🚀 Mở 1 App`** | Đóng toàn bộ ứng dụng học sinh (giữ Windows & `MayTram.exe`) hoặc mở đồng loạt Word/Excel/PowerPoint/Scratch/Paint | Live |
| **`🧹 Clear Desktop`** | Giữ `.lnk`, `.url`, `BaiTap`, `NopBai` và mọi thư mục `ThiThucHanh_*` (bài thi thực hành chưa thu đủ vẫn nguyên chỗ, kể cả sau khi ca kết thúc); chuyển rác vào `%LOCALAPPDATA%\QLPM-AI\Archive\clear_<ts>\` | Live |
| **`📤 Gửi bài`** | **3 chế độ** (chỉ gửi / gửi + mở thư mục / gửi + mở file); gửi 1 tệp (≤16 MB) hoặc **gửi cả thư mục đệ quy** (≤500 tệp, ≤64 MB, ≤15 MB/tệp) vào `Desktop\BaiTap` | Live |
| **`📥 Thu bài`** | Thu tệp trong `Desktop\NopBai` (≤500 MB) về `server_data\BaiDaThu\<phòng>\<ngày>\<giờ>_<máy>\` (hoặc thư mục GV chọn). **Chế độ kiểm tra:** kiểm kích thước + **SHA-256** trước khi xóa đúng các tệp đã thu | Live |
| **`⚡ Bật máy (WOL)`** / **Khởi động lại** / **`⏻ Tắt máy`** | Bật bằng Magic Packet; Khởi động lại/Tắt máy bắt chọn máy, hỏi xác nhận, mờ kèm lí do khi chưa chọn và bị chặn tới máy thuộc ca thi | Live |
| **Kiểm tra** | 5 tab Ra đề & Ngân hàng, Ca thi, Tổ chức & Thu bài, Chấm bài, Tổng hợp & Phúc khảo; nhiều ca độc lập, phòng chờ kiểu B, vắng/miễn thi, phiếu chấm Excel tải về/tải lên, tải lẻ file thực hành | Live |
| **Bảng trạng thái khóa / Mở khóa tạm thời** | Đầu menu Khóa/Chặn; mở màn hình/Internet/USB tạm thời, không mở khóa mặc định an toàn; nhắc khi chuyển phòng/Thoát còn khóa | Live |
| **`✏️ Sắp xếp dãy & số máy`** | Kéo-thả đổi vị trí, thêm/đổi tên/xóa dãy, tự đánh số hàng loạt, lưu riêng từng phòng tại **`server_data\layouts\<phòng>-<hash>.json`** | Live |
| **Lưới `3–10 cột` + `Vừa 40 máy 4×10`** | Khung 16:9 cố định, badge chồng góc màn hình, hover phóng to 1/4 màn hình | Live |

### 1.3. Xem & Điều khiển HD (`remote_input.rs`)
- Nhấp đúp máy hoặc bấm **`Điều khiển HD`** để chuyển riêng máy đó lên **HD JPEG 1280×720**; hỗ trợ chế độ **Chỉ xem** và **Điều khiển chuột/phím từ xa** (đồng bộ khóa `INPUT_EXEC_LOCK`, tự thả mọi phím/nút trái+phải khi khóa màn hình hoặc ngắt kết nối). Khi đóng modal tự hạ về **320×180**.

---

## 2. Nguyên tắc Hoạt động (Kiến trúc Kỹ thuật v1.12.10)

- **Ngôn ngữ & phụ thuộc:** `qlpm-common`, `qlpm-agent`, `qlpm-installer` viết bằng **Rust thuần (0 crate ngoài)**; riêng `qlpm-teacher` trên Windows nhúng **WebView2** qua crate `wry` (`0.53`) để mở cửa sổ chương trình độc lập (không mở trình duyệt).
- **Mã hóa LAN TCP:** **RFC 8439 ChaCha20-Poly1305 AEAD** + xác thực hai chiều challenge-response + nonce đếm đơn điệu chống phát lại trong phiên + capability negotiation tương thích ngược.
- **Lưu trữ máy giáo viên (`server_data\`):**
  - `layouts\<phòng>-<hash>.json` (sơ đồ phòng riêng từng phòng).
  - `BaiDaThu\<phòng>\<ngày>\<giờ>_<máy>\` (bài thu, hoặc thư mục tùy chọn trong `teacher_paths.conf`).
  - `DiemDanh\` (điểm danh theo ngày & tiết học).
  - `NhatKyHoatDong\` & `NhatKyLop\` (nhật ký tiết học và nhật ký lớp bền vững).
  - `logs\violations_YYYY-MM-DD.csv` (nhật ký vi phạm theo ngày, UTF-8 BOM, chống CSV Formula Injection).
  - `teacher_rooms.conf` (cạnh `QLPM_AI_Server.exe`, chỉ lưu tên phòng + khóa dẫn xuất PBKDF2).
  - `LichPhong\lich_phong.tsv` (lịch phòng lặp học kỳ + ngày ngoại lệ của buổi đã xóa riêng, ghi nguyên tử).

```mermaid
flowchart LR
    UI["Cửa sổ QLPM-AI (WebView2)<br/>index.html 100% offline, 0 CDN"] <-->|"HTTP/1.1 127.0.0.1:8787<br/>X-QLPM-Token 32B"| SRV["QLPM_AI_Server.exe<br/>(Teacher Core v1.12.10)"]
    SRV -.->|"UDP 45451 Beacon"| A1["MayTram.exe --watchdog<br/>→ --worker (Máy HS)"]
    SRV -.->|"UDP 9/7 WOL 102B"| A2["Máy HS đang tắt"]
    A1 <-->|"TCP 45450 ChaCha20-Poly1305<br/>JPEG 320x180 / HD 1280x720"| SRV
    SRV -->|"Lưu nguyên tử & CSV"| DATA["server_data/<br/>layouts, BaiDaThu, DiemDanh, NhatKy, logs"]
```

### 2.1. Bảo mật & Quyền thực thi
- **HTTP Bridge (`http_api.rs`):** Chỉ bind `127.0.0.1`, sinh token ngẫu nhiên 32 byte (`X-QLPM-Token`), kiểm tra `Host`/`Origin` chặt, đặt CSP + `X-Frame-Options: DENY`, không mở CORS `*`.
- **Không bí mật mặc định:** cài mới bằng tên phòng + mã phòng đúng 4 ký tự thầy tự đặt (secret dài >= 24 ký tự chỉ là đường cũ tương thích); mật khẩu GV >= 10 ký tự đặt tại máy giáo viên lưu bằng **PBKDF2-HMAC-SHA256 600.000 vòng** + muối CSPRNG 16 byte trong `agent_secret.conf` (ACL `Users` chỉ đọc).
- **MSI (`installer/wix/QLPM-AI-Student.wxs`, Version khớp phiên bản gói):** Cài/gỡ im lặng chỉ chấp nhận **`PARAMSFILE`** chứa `room_name` + mã phòng 4 ký tự (chặn truyền thẳng `ROOM=`/`PASSWORD=` trên CLI), dừng agent 2 lớp (`StopAgentImmediate` + `StopAgentBeforeInstallFiles`).

---

## 3. Quy trình Sử dụng Chuẩn cho 1 Tiết Thực hành

```mermaid
flowchart TD
    B1["1. Trước tiết học<br/>Nhấp đúp QLPM_AI_Server.exe mở cửa sổ chương trình<br/>Chọn đúng Hồ sơ phòng / Bấm ⚡ Bật máy (WOL)"]
    B2["2. Đầu giờ<br/>Kiểm tra Live Server & số máy Online<br/>Bấm Điểm danh (lưu theo tiết)"]
    B3["3. Vào bài mới<br/>⛔ Tắt hết App → 🚀 Mở 1 App (Word/Excel/Scratch)<br/>Hoặc 📤 Gửi bài (tệp/thư mục) vào Desktop\\BaiTap"]
    B4["4. Trong giờ thực hành<br/>👁️ Tập trung giám sát (3-10 cột / 4x10)<br/>Nhấp đúp xem HD & điều khiển từ xa / Theo dõi TamperAttempt"]
    B5["5. Kiểm tra / Thi<br/>Kiểm tra (khóa Internet/USB theo ca)"]
    B6["6. Cuối tiết<br/>📥 Thu bài (kiểm SHA-256) → 🧹 Clear Desktop<br/>Xuất CSV vi phạm/điểm danh → ⏻ Tắt máy"]
    B1 --> B2 --> B3 --> B4 --> B5 --> B6
```

### Chức năng hiện có ở v1.12.10
- Trình chiếu màn hình giáo viên & chiếu bài bạn (toàn màn hình khóa hoặc cửa sổ thu phóng; Slide/Video JPEG/H.264 24–30 fps với JPEG dự phòng từng máy), bỏ khung tĩnh, máy chậm tự bỏ khung không kéo cả lớp. Âm thanh kèm hình chiếu tùy chọn (mặc định tắt, chỉ nguồn màn hình GV): thu tiếng đầu ra máy giáo viên, phát đồng bộ tới máy học sinh, máy chậm tự bỏ gói tiếng không kéo chậm hình, lỗi thiết bị tiếng không làm hỏng chiếu hình.
- Kết nối điều khiển phòng máy từ điện thoại qua Wi-Fi LAN (bật thủ công, mã QR + PIN 6 số chỉ hiện trên máy giáo viên).
- Lịch phòng máy thứ 2–thứ 7, sáng/chiều 5 tiết, lọc theo phòng, lặp theo học kỳ, chặn trùng lịch, xóa một buổi trong chuỗi lặp.

### Lộ trình tiếp theo
- Biểu mẫu soạn câu trực quan, bốc câu ngẫu nhiên theo ma trận/mức độ và đính kèm file riêng cho từng câu tự luận.
- Chia nhỏ tệp thu bài trên 14 MB (chunking) và lõi Windows Service cho phần đặc quyền.

## Mã phòng 4 ký tự, tự vào, xóa máy thu hồi

- Mã phòng mới gồm **đúng 4 ký tự** chữ/số (ví dụ `A1B2`). Phòng cũ mã dài vẫn chạy; khi sửa/tạo phòng mới phải đặt mã 4 ký tự.
- Cài máy học sinh: chọn đúng tên phòng trong danh sách quét (phòng trùng tên phân biệt bằng tên máy giáo viên + địa chỉ IP), nhập mã phòng 4 ký tự, bấm Cài đặt. Đúng phòng, đúng mã là tự kết nối, không cần thầy phê duyệt, không nhập mã ghép nối, không gõ mật khẩu giáo viên tại máy học sinh.
- Máy học sinh chỉ nhận **bản băm** mật khẩu giáo viên đã niêm phong để kiểm tra khi gỡ cài đặt/mở khóa khẩn cấp; mật khẩu gốc không rời máy giáo viên. Đổi mật khẩu chỉ ghi nhật ký thời điểm/số máy đã cập nhật, không ghi mật khẩu cũ hay mới.
- Sai mã phòng nhiều lần từ một máy sẽ bị tạm khóa gia nhập 5 phút (chống dò mã).
- Mỗi lần cài máy học sinh tạo một khóa thiết bị riêng. Thầy chuột phải vào máy > **Xóa máy này khỏi phòng (thu hồi)**: máy bị ngắt ngay, khóa cũ bị chặn kể cả đổi tên/IP/khởi động lại; muốn vào lại phải cài lại và nhập đúng mã phòng. Xóa không gỡ cài đặt trên máy học sinh.
- Mã ghép nối 6 số cũ vẫn dùng được như cách dự phòng, không còn bắt buộc.

## Cập nhật máy học sinh từ máy giáo viên (chữ ký Ed25519)

- Máy giáo viên phát `MayTram.exe` thầy chọn ở thư mục bất kỳ (file rời hoặc trong gói ZIP cùng phiên bản, mặc định file cạnh chương trình giáo viên, lựa chọn được nhớ) theo đợt 5 máy qua phiên LAN đã xác thực; gói chia đoạn 256 KB, kiểm SHA-256 + chữ ký Ed25519 bằng khóa công khai đã ghim lúc cài đặt, chống hạ cấp. Khóa riêng chỉ ở `server_data` máy giáo viên (sao lưu cả thư mục; mất khóa phải cài thủ công ghim lại từng máy); máy v1.3.0/bản cũ được báo cài thủ công một lần cuối để ghim khóa.
- Agent báo phiên bản trong Hello; giao diện hiện phiên bản/trạng thái/tiến độ từng máy, chọn một máy/nhóm/cả phòng, cập nhật ngay/sau giờ học/khi khởi động lại, tạm dừng/tiếp tục/hủy/thử lại.
- Máy ngoại tuyến vào hàng chờ bền vững, tự cập nhật khi kết nối lại. Chặn cập nhật khi đang chiếu/thu bài/điểm danh và chặn ngược chiếu/thu bài khi đang cập nhật.
- Bộ cập nhật quyền hệ thống do bộ cài đăng ký một lần chỉ thay `MayTram.exe`, giữ cấu hình/khóa thiết bị/bản băm mật khẩu; bản mới không báo khỏe trong 4 phút tự quay về bản cũ.
