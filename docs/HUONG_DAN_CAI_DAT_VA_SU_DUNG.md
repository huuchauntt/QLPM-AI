# Hướng dẫn Cài đặt & Sử dụng **QLPM-AI v1.12.10**

Tài liệu dành cho **giáo viên Tin học** và **kỹ thuật viên quản lý phòng máy** sử dụng **QLPM-AI v1.12.10** trên Windows 10/11. Cách cài chính hiện nay: máy giáo viên đặt **tên phòng + mã phòng đúng 4 ký tự**, máy học sinh chọn đúng tên phòng, nhập mã 4 ký tự là tự vào — không nhập mã ghép nối 6 số, không gõ mật khẩu giáo viên tại máy học sinh. (phù hợp phòng **30–50 máy**, phòng **không có Internet**). Lưu ý: học sinh có quyền **Admin** cục bộ vẫn can thiệp sâu được vào hệ thống; các biện pháp chống gỡ/chống tắt chỉ làm tăng chi phí can thiệp và để lại cảnh báo, không chống được quản trị viên cục bộ.

> Tổ chức một ca kiểm tra theo luồng ngắn: [Thi trong 7 bước](THI_TRONG_7_BUOC.md). Thử trước trên 1 máy cô lập: [Phiếu thử kiểm tra 1 máy](PHIEU_THU_KIEM_TRA_1_MAY.md).

---

## 1. Yêu cầu hệ thống & Chuẩn bị

| Hạng mục | Máy Giáo viên (Server + UI) | Máy Học sinh (MayTram) |
|---|---|---|
| Hệ điều hành | Windows 10 / 11 (64-bit) | Windows 10 / 11 (64-bit) |
| Quyền chạy | Tài khoản thường hoặc Admin | **Administrator** (bắt buộc khi cài đặt) |
| Mạng | Cùng mạng LAN (không cần Internet) | Cùng mạng LAN với máy giáo viên |
| Trình duyệt | Edge WebView2 Runtime (hoặc trình duyệt hiện đại khi dự phòng) | — |
| Phần cứng bổ sung | — | Card mạng hỗ trợ **Wake-on-LAN (WOL)** nếu muốn bật máy từ xa |

### Các tệp trong gói `QLPM-AI-v<phiên bản>-windows-x64.zip`

| Tệp / Thư mục | Đặt ở đâu | Vai trò |
|---|---|---|
| `QLPM_AI_Server.exe` | Máy giáo viên | Máy chủ LAN (TCP/UDP) + HTTP API + cửa sổ WebView2 |
| `QLPM-AI-Student-v<phiên bản>.msi` | Máy học sinh | Gói cài đặt im lặng (WiX v5) tự chạy `CaiDat_QLPM_AI.exe`; tên file mang đúng phiên bản của gói |
| `CaiDat_QLPM_AI.exe` | Máy học sinh | Bộ cài thật: mật khẩu gỡ, Watchdog, ACL, Firewall & WOL |
| `MayTram.exe` | Máy học sinh | Agent chạy ngầm: GDI JPEG/HD, SafeGuard, khóa Win32, khóa USB & khóa Cốc Cốc |
| `docs\`, `BUILD_WINDOWS.md` | Tham khảo | Tài liệu hướng dẫn & tự biên dịch từ mã nguồn |

> [!TIP]
> **Tải gói mới nhất:** Vào kho GitHub `huuchauntt/QLPM-AI` → tab **Actions** → chọn lần chạy xanh ✓ mới nhất của **Windows build (.exe + .msi)** → mục **Artifacts** → tải gói **`QLPM-AI-v<phiên bản>-windows-x64.zip`** của đúng lần chạy đó (không dùng gói của lần chạy cũ).

### Bảng cổng mạng (Firewall / LAN)

| Cổng | Giao thức | Mục đích |
|---|---|---|
| `45450` | TCP | Kênh điều khiển mã hóa AEAD, ảnh JPEG 320×180 / HD 1280×720, gửi/thu bài, điểm danh & cảnh báo |
| `45451` | UDP | Phát sóng tự động dò tìm máy chủ giáo viên trong LAN (Beacon) |
| `8787` | TCP (nội bộ `127.0.0.1`) | Cổng nội bộ cho cửa sổ WebView2 (có `X-QLPM-Token` 32 byte) |
| `9` và `7` | UDP Broadcast | Gửi gói Magic Packet **Wake-on-LAN (102 byte)** |

---

## 1.5. Cài đặt nhanh chỉ bằng nhấp chuột (khuyến nghị)

1. **Máy giáo viên:** giải nén gói, nhấp đúp **`QLPM_AI_Server.exe`**. Lần đầu, cửa sổ thiết lập hiện ra: thầy đặt **Tên phòng** (ví dụ Phòng Tin học 1) và **Mã phòng 4 ký tự do thầy tự chọn**, nhập lại mã để xác nhận rồi bấm **Lưu và mở giao diện giám sát**. Nếu Windows hỏi quyền tường lửa, bấm **Yes** một lần. **Cửa sổ chương trình QLPM-AI** tự mở (tiêu đề kèm tên phòng, có biểu tượng QLPM-AI) — **không mở trình duyệt**. Đóng cửa sổ chỉ ẩn xuống khay hệ thống, máy chủ vẫn chạy nền; **nhấp biểu tượng QLPM-AI ở khay** (góc dưới phải màn hình) hoặc nhấp đúp lại chương trình/lối tắt để hiện lại cửa sổ, **bấm chuột phải** vào biểu tượng để mở menu **Mở giao diện giám sát**, **Tự khởi động khi đăng nhập Windows**, **Sửa tường lửa / Kiểm tra cổng điều khiển** hoặc **Thoát** (chỉ **Thoát** mới dừng hẳn máy chủ). Sau lần chạy đầu tiên, chương trình tự đăng ký **tự khởi động khi thầy đăng nhập Windows** (không cần quyền quản trị, chỉ chạy khay, không bật cửa sổ) và tạo lối tắt **QLPM-AI Máy giáo viên** trên Desktop + Start Menu. Cửa sổ chương trình cần **Microsoft Edge WebView2 Runtime** (có sẵn trên Windows 11 và hầu hết Windows 10 đã cập nhật); máy chưa có, chương trình báo rõ và tạm mở giao diện bằng trình duyệt, máy chủ vẫn chạy ở khay. Giao diện giám sát cũng có nút **Sửa tường lửa** và hiện trạng thái tường lửa; nếu máy học sinh quét thấy phòng nhưng không hiện trong lưới, thầy bấm nút này rồi bấm **Yes** khi Windows hỏi quyền. Nếu một bản QLPM-AI cũ vẫn đang chạy ở khay hệ thống, nhấp đúp bản mới sẽ hỏi thầy có muốn dừng bản cũ và khởi động lại bằng bản mới không, thầy chọn **Yes**. Đóng cửa sổ chương trình không dừng máy chủ; không còn cửa sổ đen phải giữ mở.
2. **Máy học sinh:** sao chép cả thư mục gói sang máy học sinh (cùng mạng LAN), nhấp đúp **`CaiDat_QLPM_AI.exe`**, bấm **Yes** khi Windows hỏi quyền quản trị.
3. **Đặt mật khẩu giáo viên một lần trên máy giáo viên:** trong giao diện giám sát bấm **Máy > Cài máy HS** (**Cập nhật máy HS** ngay dưới trong cùng menu Máy), đặt mật khẩu giáo viên ở mục 1 (ít nhất 10 ký tự, nhập hai lần, xác nhận). Chương trình chỉ lưu bản băm (hash) trong `server_data`, không lưu mật khẩu gốc nên không xem lại được; quên thì đặt lại tại đây.
4. **Mã ghép nối 6 số là dự phòng, bình thường không cần:** chỉ tạo khi thầy muốn cài theo cách cũ.
5. **Trên máy học sinh:** bấm **Quét phòng**, nhấp chọn đúng **Tên phòng**, nhập **Mã phòng 4 ký tự**, để trống ô mã ghép nối rồi bấm **CÀI ĐẶT** — đúng phòng, đúng mã là máy tự kết nối, **không cần mã 6 số, không gõ mật khẩu giáo viên tại máy học sinh**. Phím **Tab** chuyển ô, **Enter** bấm nút chính.
6. Bấm **Kiểm tra kết nối** để xem chẩn đoán từng bước bằng tiếng Việt, hoặc bấm **Cài đặt** luôn. Bước 1-3 là kết nối chẩn đoán của bộ cài, chưa phải agent thật; bộ cài chỉ báo **Cài đặt thành công và kết nối tốt** ở Bước 4 khi agent MayTram thật đã xác thực, hiện biểu tượng QLPM-AI ở khay hệ thống máy học sinh và máy phải hiện trong lưới máy giáo viên. Địa chỉ máy giáo viên đã chọn được lưu làm dự phòng nếu lần sau dò phòng qua UDP không được.
7. Quay lại máy giáo viên kiểm tra máy học sinh đã hiện trong lưới màn hình.
8. **Gỡ cài đặt:** nhấp đúp `CaiDat_QLPM_AI.exe`, nhập **mật khẩu giáo viên hiện tại của máy đó** (mã ghép nối không dùng để gỡ), bấm **Gỡ cài đặt**.
9. **Đổi mã phòng:** nếu máy giáo viên đặt mã phòng mới, máy học sinh đã cài bằng mã cũ sẽ không kết nối nữa và phải cài lại bằng mã mới; cửa sổ cài đặt và nút Kiểm tra kết nối sẽ báo rõ điều này.


### Máy giáo viên: tự khởi động, lối tắt và nhiều phòng

- **Tự khởi động khi đăng nhập:** sau lần thiết lập/chạy đầu tiên, QLPM-AI tự đăng ký khởi động cùng tài khoản Windows của thầy (chỉ khay hệ thống, không bật cửa sổ, **không cần quyền quản trị** mỗi lần đăng nhập; quyền quản trị chỉ cần một lần lúc thiết lập tường lửa). Từ tiết sau thầy đăng nhập Windows là máy chủ đã chạy nền, máy học sinh tự kết nối; thầy nhấp biểu tượng khay để mở cửa sổ giám sát.
- **Lối tắt:** chương trình tạo lối tắt **QLPM-AI Máy giáo viên** trên **Desktop** và trong **Start Menu**; nhấp đúp lối tắt để mở cửa sổ giám sát (nếu máy chủ đang chạy nền, lối tắt hiện lại cửa sổ của bản đang chạy, không chạy bản thứ hai).
- **Bật/tắt tự khởi động:** bấm chuột phải vào biểu tượng QLPM-AI ở khay hệ thống máy giáo viên để mở menu, chọn **Tự khởi động khi đăng nhập Windows** (có dấu ✓ khi đang bật). Nhấp chuột trái vào biểu tượng là hiện lại cửa sổ giám sát. Tắt rồi thì chương trình không tự bật lại sau các lần chạy tay; muốn dùng lại chỉ cần chọn lại mục này trong menu. Lưu ý quy tắc này chỉ ở máy giáo viên: ở máy học sinh vẫn phải **Ctrl + Shift + nhấp chuột** vào biểu tượng khay mới mở trạng thái/menu, nhấp thường không mở gì để học sinh không tự tắt/gỡ.
- **Dạy nhiều phòng (hồ sơ phòng):** trong giao diện giám sát bấm **Máy > Hồ sơ phòng**, tạo hồ sơ cho từng phòng (tên phòng + mã phòng riêng, nhập mã hai lần). Phòng hiện tại (ví dụ Phòng Tin học 1) tự thành hồ sơ đầu tiên. Khi sang phòng khác, thầy chỉ cần **bấm tên phòng** trong danh sách và xác nhận: chương trình chuyển phòng ngay, **không cần khởi động lại**; máy học sinh của phòng cũ ngắt kết nối, máy học sinh của phòng mới (đã cài đúng tên phòng + mã phòng đó) tự dò thấy phòng và kết nối. Bộ cài máy học sinh khi **Quét phòng** chỉ thấy phòng đang được chọn. Mã phòng không lưu dạng gốc và không hiện lại; đổi tên phòng thì nhập lại mã phòng kèm xác nhận, xóa phòng có hộp xác nhận trước khi xóa.
- Hồ sơ phòng lưu trong `teacher_rooms.conf` cạnh `QLPM_AI_Server.exe` (chỉ chứa tên phòng + khóa dẫn xuất từ mã phòng). Thầy sao lưu/di chuyển thư mục chương trình thì mang theo tệp này để giữ các phòng.
- **Gửi bài cho máy học sinh:** có 3 lựa chọn **chỉ gửi** / **gửi + mở thư mục chứa file** / **gửi + mở file** (file mở bằng ứng dụng mặc định trên máy học sinh; chương trình/script/lối tắt không tự chạy vì an toàn, file vẫn được lưu và nhật ký ghi rõ). **Gửi cả thư mục** gửi đệ quy toàn bộ thư mục gửi đã chọn, giữ cấu trúc thư mục con dưới `Desktop\BaiTap\<tên thư mục gốc>\...` (giới hạn 500 file, tổng 64 MB, mỗi file 15 MB; liên kết symlink/junction bị bỏ qua; chọn mở file với cả thư mục thì máy học sinh mở thư mục gốc đã gửi). Cần cập nhật máy giáo viên và máy học sinh cùng một bản build.
- **Nhật ký lớp:** lưu bền vững trong `server_data\NhatKyLop\<phòng>\<ngày>.tsv`, tải lại giao diện (reload) vẫn còn, hiển thị tối đa 500 dòng cuối của hôm nay.

PowerShell/dòng lệnh và MSI im lặng chỉ dành cho triển khai hàng loạt nâng cao, xem hướng dẫn cài đặt.


## 2. Hướng dẫn Cài đặt

### 2.1. Cài đặt trên **Máy Giáo viên**

1. Tạo thư mục `C:\QLPM-AI\` và giải nén gói `QLPM-AI-v<phiên bản>-windows-x64.zip` vừa tải, giao diện giám sát đã nhúng trong **`QLPM_AI_Server.exe`**, không cần thư mục giao diện rời:
   ```text
   C:\QLPM-AI\
   ├── QLPM_AI_Server.exe
   ├── teacher_rooms.conf     (hồ sơ các phòng học)
   └── server_data\           (tự động tạo khi chạy)
       ├── teacher_paths.conf (thư mục gửi/thu bài đã nhớ)
       ├── layouts\           (sơ đồ dãy & số máy riêng từng phòng)
       ├── BaiDaThu\          (bài học sinh nộp về theo phòng/ngày/giờ_máy)
       ├── DiemDanh\          (danh sách điểm danh theo ngày & tiết)
       ├── NhatKyHoatDong\    (nhật ký hoạt động tiết)
       ├── NhatKyLop\         (nhật ký lớp học bền vững)
       └── logs\              (violations_YYYY-MM-DD.csv, UTF-8 BOM)
   ```
2. Cho phép **Windows Defender Firewall** trên máy giáo viên (Inbound): **TCP `45450`** (nhận kết nối từ máy học sinh) và **UDP `45451`** (beacon discovery). Máy học sinh không cần mở TCP inbound.
3. Khởi chạy máy chủ bằng PowerShell tại `C:\QLPM-AI\`:
   ```powershell
   .\QLPM_AI_Server.exe --serve --http-port 8787
   ```
   Các tham số tùy chọn:
   | Tham số | Mặc định | Ý nghĩa |
   |---|---|---|
   | Mã phòng | Thầy tự đặt khi thiết lập phòng | **Đúng 4 ký tự** chữ/số; máy học sinh chọn đúng tên phòng + nhập mã này là tự vào. Không còn mã phòng mặc định công khai; chuỗi secret dài >= 24 ký tự chỉ là đường cài cũ còn được nhận để tương thích, không dùng cho cài mới |
   | `--tcp-port` | `45450` | Cổng TCP nhận kết nối máy học sinh |
   | `--udp-port` | `45451` | Cổng UDP phát dò tìm (`0` để tắt) |
   | `--http-port` | `8787` | Cổng nội bộ cửa sổ chương trình QLPM-AI tải giao diện giám sát (kỹ thuật viên dùng `--serve --open` mới mở bằng trình duyệt) |
   | `--data-dir` | `.\server_data` | Thư mục lưu `layouts\`, `BaiDaThu\`, `DiemDanh\`, `NhatKy*\` & nhật ký CSV |
   | `--ui-html` | Giao diện nhúng trong chương trình | Đường dẫn tệp giao diện thay thế, chỉ dùng khi kỹ thuật viên chủ động chỉ định |
4. Cách dùng chính: nhấp đúp **`QLPM_AI_Server.exe`** để mở **cửa sổ chương trình QLPM-AI** (không mở trình duyệt). Khi hiện huy hiệu **Live Server** là sẵn sàng (chạy được hoàn toàn không cần Internet). Chỉ kỹ thuật viên mới dùng `--serve --open` để mở giao diện bằng trình duyệt tại `http://127.0.0.1:8787`.

> [!TIP]
> Mỗi tiết thầy chỉ cần nhấp đúp `QLPM_AI_Server.exe` (hoặc lối tắt **QLPM-AI Máy giáo viên** trên Desktop/Start Menu) để mở cửa sổ chương trình; đóng cửa sổ vẫn chạy nền ở khay hệ thống, nhấp biểu tượng khay để mở lại, chỉ **Thoát** trong menu khay mới dừng hẳn. Tự khởi động khi đăng nhập Windows chỉ chạy khay, không bật cửa sổ. Cửa sổ chương trình cần Microsoft Edge WebView2 Runtime (có sẵn trên Windows 11 và hầu hết Windows 10 đã cập nhật); máy chưa có, chương trình báo rõ và tạm mở giao diện bằng trình duyệt.

---

### 2.2. Cài đặt trên **Máy Học sinh**

> [!IMPORTANT]
> Bắt buộc mở PowerShell / Command Prompt bằng **Run as administrator**.

#### Chuẩn bị file tham số (khuyến nghị cho cài hàng loạt)
Bí mật không nên nằm trên dòng lệnh. Script triển khai ghi file `params.txt` vào thư mục chỉ quản trị viên đọc được; bộ cài đọc rồi **xóa file ngay**. Cách hiện tại chỉ cần **tên phòng + mã phòng 4 ký tự** (máy tự vào, tự nhận bản băm mật khẩu giáo viên đã niêm phong; không ghi mật khẩu giáo viên, không cần mã ghép nối):
```text
room_name=<tên phòng thầy đã đặt trên máy giáo viên>
room=<mã phòng đúng 4 ký tự>
server=AUTO
```
Cách dự phòng bằng **mã ghép nối một lần** (mỗi mã chỉ dùng cho một máy, khoảng 10 phút; bình thường không cần): thêm dòng `pairing_code=<mã ghép nối 6 số tạo trên máy giáo viên>` vào file trên. Đường cài cũ `room=<secret dài >= 24 ký tự>` kèm `password=<mật khẩu giáo viên >= 10 ký tự>` (không có `room_name`) chỉ còn để tương thích bản cũ, **không dùng cho cài mới**.
Cài mới thiếu tên phòng/mã phòng 4 ký tự (hoặc thiếu secret + mật khẩu ở đường cũ), mã phòng sai, hoặc mật khẩu đường cũ < 10 ký tự đều **thất bại** — không có giá trị mặc định nào được tự dùng. Không truyền cả `pairing_code` và `password` cùng lúc. `--dry-run` với mã ghép nối **không gửi mã** nên mã vẫn còn nguyên để cài thật.

#### Mật khẩu giáo viên, mã ghép nối và đặt lại mật khẩu

- **Đặt/đặt lại mật khẩu:** chỉ trên máy giáo viên, bấm **Máy > Cài máy HS** (điện thoại LAN không thao tác được kể cả đã đăng nhập PIN). Đặt lại có hộp xác nhận nêu rõ hậu quả. Chỉ hash được lưu (`server_data\teacher_password.conf`); mã ghép nối chỉ sống trong bộ nhớ máy giáo viên, không ghi đĩa/log, mất khi tắt chương trình, chuyển phòng hoặc đặt lại mật khẩu.
- **Khi đặt lại mật khẩu:** máy học sinh **đang kết nối** (agent bản mới) nhận hash mới ngay trong bộ nhớ cho mở khóa khẩn cấp/chiếu màn hình. Máy đang tắt, agent cũ, và việc **gỡ cài đặt/khởi động lại** vẫn dùng mật khẩu **cũ** cho tới khi cài lại bằng mã phòng (hoặc mã ghép nối dự phòng) — vì agent chạy bằng tài khoản học sinh, `agent_secret.conf` chỉ đọc nên không tự ghi hash mới bền vững được (ghi vào nơi học sinh sửa được sẽ thành lỗ hổng tự đổi mật khẩu). Thầy ghi nhớ mật khẩu cũ cho tới khi mọi máy đã ghép nối/cài lại xong.
- **Mã ghép nối sai/hết hạn/đã dùng:** bộ cài báo rõ bằng tiếng Việt; thầy tạo mã mới rồi thử lại. Nếu bộ cài đã gửi đúng mã mà không nhận được kết quả (mất mạng giữa chừng), mã coi như đã dùng — tạo mã mới. Trước khi gửi mã, bộ cài kiểm tra đúng tên phòng/mã phòng; sai phòng thì mã chưa bị dùng.

#### Cách A — Cài im lặng hàng loạt bằng `.msi` (Khuyến nghị cho 30–50 máy)
```powershell
msiexec /i QLPM-AI-Student-v<phiên bản>.msi /qn PARAMSFILE=C:\QLPM-Setup\params.txt
```
- Đổi `server=AUTO` trong file tham số thành IP cố định của máy giáo viên nếu mạng chặn UDP broadcast hoặc chia nhiều VLAN.
- **MSI chỉ chấp nhận `PARAMSFILE`** (truyền thẳng `ROOM=`/`PASSWORD=` trên dòng lệnh `msiexec` bị `<Launch>` chặn để tránh lộ mật khẩu và lỗi ký tự `"`/`\`). File tham số ghi `room_name` + `room` mã 4 ký tự như mục Chuẩn bị file tham số ở trên; cài mới thiếu `PARAMSFILE` sẽ thất bại.
- Bộ cài `.msi` giải nén `MayTram.exe` + `CaiDat_QLPM_AI.exe` vào `C:\ProgramData\QLPM-AI\` và chạy provisioning. Agent tự khởi động ở **lần đăng nhập tiếp theo** của học sinh qua Scheduled Task `QLPM_MayTram_AutoStart` (kèm HKLM Run dự phòng).

#### Cách B — Cài trực tiếp bằng `CaiDat_QLPM_AI.exe`
```powershell
.\CaiDat_QLPM_AI.exe --install-student --params-file C:\QLPM-Setup\params.txt
```
Cờ tùy chọn hữu ích:
- `--quiet` / `-q`: Chạy im lặng không in log.
- `--dry-run`: Chỉ in kế hoạch; **tuyệt đối không ghi/xóa file hay sửa hệ thống** (kể cả file tham số).
- `--maytram-src <path>`: Chỉ định nguồn sao chép `MayTram.exe` nếu đặt khác thư mục. Thiếu `MayTram.exe` nguồn và đích đều chưa có thì cài đặt **báo lỗi**, không báo thành công giả.
- `--start-now`: Yêu cầu Scheduled Task chạy agent ngay sau khi cài tay.
- Cách nhấp chuột không tham số trên máy chưa cài: nhấp đúp `CaiDat_QLPM_AI.exe`, bấm **Quét phòng**, chọn đúng tên phòng, nhập mã phòng 4 ký tự, để trống ô mã ghép nối rồi bấm **CÀI ĐẶT**. Trên máy đã cài, chạy không `PARAMSFILE` là **repair/nâng cấp giữ nguyên** cấu hình + mật khẩu cũ (truyền `--server` mới vẫn áp dụng).

#### Những gì bộ cài tự động thiết lập:
1. Sao lưu trạng thái hệ thống trước khi đổi (Fast Startup, hibernate, thuộc tính WOL card mạng, policy trình duyệt/URLBlocklist) vào `system_backup.conf` + `backup\*.reg` để hoàn nguyên khi gỡ; bản sao lưu gốc không bị ghi đè khi repair/nâng cấp.
2. Ghi `agent_config.conf` (không bí mật: server/cổng/cờ) và `agent_secret.conf` (secret phòng + **hash PBKDF2-HMAC-SHA256 600.000 vòng**, muối ngẫu nhiên 16 byte; không lưu mật khẩu thô). ACL: `SYSTEM`/`Administrators` toàn quyền, `Users` chỉ đọc — học sinh standard user không sửa/xóa được, nhưng vẫn đọc được file secret vì agent chạy trong phiên đăng nhập của học sinh (tồn dư đã biết; xem README).
3. Đăng ký Scheduled Task `QLPM_MayTram_AutoStart` (ONLOGON, nhóm `Users`, quyền cao nhất khả dụng) kèm HKLM Run dự phòng, gọi **`MayTram.exe --watchdog --config "<cfg>"`**, chống chạy trùng bằng mutex theo phiên.
4. Firewall máy học sinh: chỉ **UDP discovery từ mạng con cục bộ** (`remoteip=LocalSubnet`, `profile=any`); không mở TCP inbound vì agent tự kết nối ra máy giáo viên.
5. Bật **Wake-on-LAN** trên card mạng (`WakeOnMagicPacket`, `ShutdownWakeOnLan`) và tắt **Fast Startup** (`HiberbootEnabled=0`, `powercfg /h off`) — các bước tùy chọn này lỗi chỉ ghi cảnh báo vào `provisioning.log`.
6. Bước bắt buộc (chép file, ghi config, ACL, Scheduled Task, Firewall UDP) lỗi thì bộ cài thoát mã lỗi, ghi `provisioning.log` và hoàn nguyên phần vừa tạo ở cài mới.

> [!NOTE]
> `MayTram.exe` tự động đọc **`%COMPUTERNAME%`** làm mã máy và tự dò **địa chỉ MAC thật** phục vụ WOL. Thư mục chuẩn trên máy học sinh: **`%USERPROFILE%\Desktop`**, **`Desktop\BaiTap`** (nhận bài), **`Desktop\NopBai`** (nộp bài), và **`%LOCALAPPDATA%\QLPM-AI\Archive\`** (nơi lưu tệp khi Clear Desktop).

*(Tùy chọn 1 lần/máy)* Vào BIOS/UEFI → *Power Management* → bật **Wake on LAN / Power On By PCI-E** để bật máy từ trạng thái tắt nguồn.

### 2.3. Bảo vệ chống tắt & Mở khóa khẩn cấp (Máy HS có quyền Admin)
- **Watchdog (không khóa Task Manager):** QLPM-AI **không chỉnh `DisableTaskMgr`**. Nếu học sinh mở Task Manager tắt `MayTram.exe`, tiến trình **Watchdog** tự khởi động lại sau **1 giây** và gửi ngay cảnh báo đỏ **`TamperAttempt` (`watchdog_restart`)** về màn hình giáo viên kèm ghi vào `logs\violations_YYYY-MM-DD.csv`.
- **Mở khóa màn hình khẩn cấp cục bộ:** Khi máy đang bị khóa màn hình Win32 mà mất kết nối LAN, giáo viên nhấn **`Ctrl+Alt+Shift+U`** trên bàn phím máy học sinh và nhập mật khẩu giáo viên (kiểm tra theo hash PBKDF2) để mở khóa an toàn. Nếu máy chưa đặt mật khẩu (hash rỗng) thì không có đường mở khóa tại chỗ — vì vậy bộ cài bắt buộc đặt mật khẩu >= 10 ký tự.

### 2.4. Gỡ cài đặt trên Máy Học sinh (Yêu cầu mật khẩu GV)
```powershell
# Cách 1: bộ gỡ hỏi mật khẩu (không hiện trên dòng lệnh), rồi gỡ nốt bản ghi MSI
C:\ProgramData\QLPM-AI\CaiDat_QLPM_AI.exe --uninstall
msiexec /x QLPM-AI-Student-v<phiên bản>.msi /qn QLPM_ADMIN_FORCE_UNINSTALL=1

# Cách 2: gỡ thẳng bằng MSI kèm file tham số chứa password
msiexec /x QLPM-AI-Student-v<phiên bản>.msi /qn PARAMSFILE=C:\QLPM-Setup\params.txt
```
- Sai/thiếu mật khẩu: bộ gỡ **từ chối** và gỡ qua **Apps and Features** không mật khẩu cũng bị chặn. Chỉ quản trị viên mới gỡ không mật khẩu được bằng cờ tường minh `--admin-force-uninstall` / `QLPM_ADMIN_FORCE_UNINSTALL=1`.
- Thêm `--purge-archive` (exe) hoặc `PURGEARCHIVE=1` (MSI) để xóa cả thư mục `Archive`; mặc định giữ nguyên dữ liệu Clear Desktop. Archive trong profile từng học sinh (`%LOCALAPPDATA%`) chỉ xóa được của tài khoản đang chạy bộ gỡ; các profile khác giáo viên tự xóa nếu cần.
- Khi gỡ đúng mật khẩu: dừng agent/watchdog, xóa Scheduled Task + Run key, rule Firewall (`QLPM_Allow_LAN_UDP`, rule TCP cũ, `QLPM_Block_Browser_*`), config/secret/backup/`MayTram.exe`, và **hoàn nguyên** policy trình duyệt, Fast Startup, hibernate, WOL theo bản sao lưu lúc cài (máy cài từ bản cũ không có sao lưu sẽ xóa các giá trị QLPM-AI đã đặt và bật lại hibernate).

---

## 3. Hướng dẫn Sử dụng Hàng ngày (Dành cho Giáo viên)

### 3.1. Trạng thái kết nối & Điểm danh học sinh
- **`🟢 Live Server`**: Đang kết nối thật tới `QLPM_AI_Server.exe` (tự cập nhật danh sách máy, ảnh JPEG và vi phạm).
- **`🟡 Xem thử Demo · 40 máy mẫu`**: Đang xem Demo (khi chưa có máy học sinh kết nối, bấm **Xem thử Demo · 40 máy mẫu**; khi server đang chạy ở nền, huy hiệu này cho biết đang xem mẫu, bấm huy hiệu để quay lại Live). Demo dùng **cùng giao diện/code thật**, chỉ khác **dữ liệu giả**: phòng mẫu 40 máy, 4 dãy × 10, đủ trạng thái trực tuyến/giơ tay/vi phạm/khóa màn hình/che màn/mất kết nối/chờ điểm danh/khóa Internet-USB-phần mềm/đã nộp-chưa nộp, ứng dụng Word/Excel/PowerPoint/Scratch/LibreOffice/trình duyệt học tập. Lệnh trong Demo chỉ mô phỏng tại chỗ, không gửi tới máy thật; panel **Kiểm tra** có ca mẫu đủ 5 tab để xem bố cục đề/ca/roster/tổ chức/chấm/phổ điểm/phúc khảo/ngân hàng, **Gửi/Thu** có thư mục/file mẫu, **Kết nối Điện thoại** có bố cục đang bật với QR/PIN mẫu không quét/không truy cập được, **Trình chiếu** có trạng thái đang chiếu mẫu; ảnh màn hình thật, file thật, QR/PIN Điện thoại thật, sửa tường lửa thật và ca thi/bài làm/điểm thật không chạy/không hiện trong Demo (panel, menu chuột phải, hộp xác nhận và nhật ký ghi rõ **Demo · dữ liệu giả**; nhật ký Demo tách riêng, không gửi lên server thật). Layout Demo cũ đã lưu trong trình duyệt tự di trú sang 40 máy, layout thật theo phòng không bị thay đổi. Nếu mất kết nối Server LAN khi đang Live, giao diện **không tự chuyển sang Demo**: giữ nguyên lưới máy thật gần nhất, làm mờ, hiện băng đỏ **Mất kết nối, dữ liệu lúc HH:MM**, khóa các nút lệnh và tự kết nối lại mỗi 3 giây; Demo chỉ mở khi thầy tự bấm **Xem thử Demo** trên băng cảnh báo. Ô máy không còn nhãn Demo từng ô (chỉ giữ ở đầu trang), mỗi ô tối đa 2 biểu tượng trạng thái thường trực, phần còn lại hiện khi rê chuột hoặc chọn máy; phòng 32 máy **Vừa cả phòng** xếp 8×4. Nếu Trình chiếu hoặc Điện thoại LAN thật đang chạy ở nền khi vào Demo, dòng chi tiết/nhật ký cảnh báo quay lại Live để dừng/tắt; ô mã phòng/mật khẩu giáo viên bị xóa và khóa trong Demo.
- **Máy → Điểm danh**: Bấm để đẩy bảng điểm danh bắt buộc xuống máy học sinh (cả phòng hoặc máy đã chọn). Bảng luôn trên cùng, không đóng/thu nhỏ được; học sinh phải nhập đủ **Họ tên + Lớp** và gửi thành công mới đóng. Giáo viên bấm **Hủy điểm danh** để đóng từ xa. Dữ liệu lưu riêng theo từng tiết học tại `server_data\DiemDanh\`.

### 3.2. Sắp xếp dãy máy & đánh số thứ tự (Lưu riêng từng phòng trên Server)
1. Bấm **`✏️ Sắp xếp dãy & số máy`**.
2. Thêm / đổi tên / xóa dãy máy; kéo-thả hoặc bấm `◀` `▶` để xếp lại vị trí; sửa số máy; hoặc dùng **`🔢 Đánh số lại`** (tự chia **Đề Lẻ / Đề Chẵn**).
3. Bấm **`💾 Lưu sơ đồ`** → **`✔ Xong`**. Sơ đồ được lưu bền vững theo từng phòng trong **`server_data\layouts\<phòng>-<hash>.json`** (không bị mất khi xóa bộ nhớ trình duyệt).

### 3.3. Giám sát tối ưu 30–50 máy (JPEG gọn → HD theo yêu cầu)
- Bấm **`👁️ Tập trung giám sát`** để ẩn menu trái & bảng phải, chọn **`3–10 cột`** (hoặc nút **`Vừa 40 máy 4×10`** không cuộn), xem `Theo từng dãy` hoặc `Lưới liền mạch`.
- Trên lưới, mỗi máy truyền ảnh **JPEG ~320×180** (mỗi 2–3 giây, huy hiệu **`LIVE JPEG`**) giúp nhẹ mạng LAN.
- **Nhấp đúp** vào bất kỳ máy nào (hoặc bấm `🔍`): server tự yêu cầu riêng máy đó chuyển sang **HD JPEG ~1280×720** (~700–800 ms/khung). Khi **đóng cửa sổ xem lớn**, máy đó tự hạ về `320×180` để tiết kiệm băng thông.
- Trong cửa sổ xem lớn có nút **`🔄 Làm mới ảnh`** và **`📸 Chụp ảnh`** (lưu đúng định dạng `.jpg` hoặc `.bmp`).

### 3.4. Gửi lệnh điều khiển lớp học
Thanh công cụ gọn thành 5 nhóm **Giám sát · Khóa/Chặn · Gửi/Thu · Kiểm tra · Máy**, tách riêng nút **Điều khiển HD** (chỉ đúng 1 máy đang chọn) và **Trình chiếu**. Mọi lệnh khóa (màn hình, Internet, USB, phần mềm/nội dung) chỉ còn một vị trí ở nhóm **Khóa/Chặn**. Hàng trên cùng chỉ giữ tên phần mềm, phòng, trạng thái kết nối/tường lửa, **Kết nối/Giơ tay/Cảnh báo** và **Cài đặt** để tên **QLPM-AI** không bị che ở màn hình 1366×768; **Cài máy HS**, **Cập nhật máy HS**, **Hồ sơ phòng** nằm trong menu **Máy**, còn **Kết nối Điện thoại**, **Chế độ đơn giản**, **Cỡ chữ lớn** nằm trong **Cài đặt**. Lưới mặc định **Vừa cả phòng**: tự chọn số cột theo số máy và chiều cao màn hình để 32–40 máy hiện trọn không cuộn ở 1366×768 (kéo thanh trượt số cột ở thanh dưới là chỉnh tay, bấm **Vừa cả phòng** để tự động lại; nút **40 máy (4×10)** vẫn còn). Thẻ máy bất thường có nhãn chữ **Giơ tay/Đang khóa** (cam), **Vi phạm** (đỏ), **Mất kết nối** (xám) kèm viền màu, máy bình thường không thêm chữ. Bấm **Giơ tay** hoặc **Cảnh báo** ở hàng trên để lọc nhanh, thanh dưới hiện trạng thái đang lọc kèm nút **Bỏ lọc**. Chọn máy (nhấp, kéo khoanh, Ctrl+A) hiện thanh lệnh **Đang chọn n máy** kèm Khóa/Trình chiếu/Gửi-Thu/Kiểm tra/Bỏ chọn. **Chế độ đơn giản** chỉ hiện Khóa/Chặn, Gửi/Thu, Kiểm tra, Trình chiếu cho giáo viên mới (**Cài đặt > Hiện đầy đủ** để quay lại); **Cỡ chữ lớn** cho máy chiếu tự giảm cột để không tràn. Một màu xanh chủ đạo: thông tin nền xanh nhạt, lệnh thường trắng viền xanh, lệnh chính xanh đậm; cam/đỏ chỉ dành cho cảnh báo.
Không tích chọn máy → áp dụng cho **toàn bộ máy online** (trừ **Tắt máy** bắt buộc tích chọn trước).

**Khi đang có ca kiểm tra chưa thu đủ bài:** dải trạng thái ca (lớp, trạng thái, thời gian còn lại, đã nộp) luôn hiện ngay dưới thanh công cụ, kể cả khi panel **Kiểm tra** đang đóng, kèm nút **Mở đúng ca**. Lệnh cấm tới máy thuộc ca (khóa màn hình, mở Internet/USB, tắt/mở ứng dụng, gửi/thu bài thường, điểm danh, trình chiếu, điều khiển HD, tắt máy, cập nhật máy HS...) bị làm mờ/khóa: chọn riêng máy thuộc ca thì lệnh khóa thật; lệnh cả phòng vẫn bấm được nhưng máy thuộc ca tự bị bỏ qua và chương trình báo rõ máy bị bỏ qua, máy còn lại vẫn nhận lệnh; chọn riêng máy ngoài ca thì lệnh dùng bình thường. Mở khóa màn hình, xem màn hình HD (chỉ xem), nhắn tin và hủy điểm danh vẫn dùng được. Cập nhật máy HS bị chặn hẳn khi còn ca chưa thu đủ: bảng **Cập nhật máy HS** hiện khung vàng nêu lớp/trạng thái/số chưa thu kèm nút **Mở đúng ca lớp ...**; thu/kết thúc ca xong mới cập nhật, đợt đang chờ tự chạy lại sau ca.

| Thao tác | Cách làm | Kết quả |
|---|---|---|
| Khóa / Mở khóa màn hình | **Khóa/Chặn → Khóa màn hình / Mở khóa màn hình** | Khóa/mở bằng màn hình Win32 topmost + hook `WH_KEYBOARD_LL` (không tắt Task Manager) |
| Bảng trạng thái khóa / Mở khóa tạm thời | **Khóa/Chặn** (đầu menu) | Hiện số máy còn khóa màn hình/Internet/USB/phần mềm theo máy đã chọn hoặc cả phòng; **Mở khóa tạm thời** chỉ mở màn hình, Internet, USB do giáo viên đặt trong tiết, không mở khóa mặc định an toàn SafeGuard/từ khóa nhạy cảm/Cốc Cốc. Chuyển phòng hoặc Thoát khi còn khóa tạm thời sẽ được nhắc mở rồi rời/giữ nguyên/ở lại |
| Khởi động lại / Tắt máy | **Máy → Khởi động lại / Tắt máy** | Bắt chọn máy, hỏi xác nhận bài chưa lưu có thể mất; chưa chọn máy thì hai nút mờ kèm lí do; máy thuộc ca thi bị chặn |
| Điểm danh học sinh | **Máy → Điểm danh** | Bảng bắt buộc nhập Họ tên + Lớp; chỉ đóng khi gửi thành công hoặc giáo viên hủy |
| Tắt hết ứng dụng HS | **Máy → Tắt hết App** | Đóng mọi ứng dụng học sinh, giữ nguyên Windows & `MayTram.exe` |
| Mở 1 ứng dụng cả phòng | **Máy → Mở 1 ứng dụng...** | Mở đồng loạt Word/Excel/PowerPoint/Python IDLE/Scratch 3/Paint hoặc đường dẫn `.exe`/URL |
| Dọn sạch Desktop | **Máy → Clear Desktop** | Giữ `.lnk`, `.url`, `BaiTap`, `NopBai` và mọi thư mục `ThiThucHanh_*` (bài thi thực hành chưa thu đủ vẫn nguyên chỗ, kể cả sau khi ca kết thúc); chuyển tệp rác vào `%LOCALAPPDATA%\QLPM-AI\Archive\clear_<ts>\` |
| Gửi bài tập | **Gửi/Thu → Gửi bài** | **3 chế độ** (chỉ gửi / gửi + mở thư mục / gửi + mở file); gửi 1 tệp (≤16 MB) hoặc **cả thư mục đệ quy** (≤500 tệp, ≤64 MB, ≤15 MB/tệp) vào **`Desktop\BaiTap`** |
| Thu bài làm | **Gửi/Thu → Thu bài** | Thu tệp trong **`Desktop\NopBai`** (≤500 MB) về `<thư mục thu đã chọn>\<phòng>\<ngày>\<giờ>_<máy>\` (mặc định `server_data\BaiDaThu\...`); nút **Mở thư mục bài đã thu** mở đúng phiên thu của phòng hiện tại |
| Thu bài kiểm tra | **Thu bài** + bật **Chế độ kiểm tra** | Thu như trên; chỉ khi máy giáo viên đã lưu và kiểm chứng đủ số tệp + dung lượng + **SHA-256** mới xóa đúng các tệp đã thu trong `Desktop\NopBai`. Thu rỗng/lỗi/thiếu thì **không xóa** |
| Khóa / Mở USB | **Khóa/Chặn → Khóa USB / Mở USB** | Khóa USB lưu trữ thật trên máy học sinh đã chọn/cả phòng; trạng thái trên thẻ máy do agent kiểm chứng và báo về |
| Bật máy từ xa | **Máy → Bật máy (WOL)** | Phát Magic Packet 102 byte tới MAC thật của các máy đang tắt |
| Khóa cứng Internet / Cốc Cốc | **Khóa/Chặn → Khóa Internet** (Cốc Cốc ở cùng nhóm) | Áp dụng khóa 4 lớp (tự suy ra subnet LAN `AUTO`); tắt khóa sẽ hoàn nguyên firewall sạch |

### 3.5. Nhật ký vi phạm tự động
Mọi vi phạm **SafeGuard** (từ khóa nhạy cảm/18+/bạo lực, giả lập, Roblox, Garena, Mini World, Minecraft, Cốc Cốc) và cảnh báo **`TamperAttempt` (`watchdog_restart`)** đều hiển thị trực tiếp qua `/api/violations` và tự động ghi vào **`server_data\logs\violations_YYYY-MM-DD.csv`** (theo từng ngày, UTF-8 BOM, chống CSV Formula Injection khi mở trên Excel).

### 3.6. Bong bóng số máy, giơ tay và giao tiếp có kiểm soát
- Giáo viên đặt/sửa **số máy** trên từng thẻ máy; số được lưu theo máy/phòng và hiện lớn trên lưới giáo viên.
- Bong bóng nhỏ ở giữa mép trên màn hình học sinh chỉ hiện **số máy** và nút **Giơ tay/Hạ tay**. Mặc định học sinh **không nhắn tin tự do** để tránh phá giờ thực hành.
- Chỉ khi giáo viên bấm **Mở giao tiếp** cho máy đã chọn/cả phòng, học sinh mới có ô nhắn tin; bấm **Đóng giao tiếp** là khóa nhắn tin ngay. Giáo viên thấy giơ tay/tin nhắn trên lưới và bấm **Hạ tay / Đã xử lý**.
- Giáo viên bật/tắt và khóa bong bóng bằng nhấp chuột; khi khóa, học sinh không tắt hẳn được.

### 3.7. Xem & điều khiển HD
Nhấp đúp máy hoặc bấm **Xem & Điều khiển HD** để mở màn hình lớn. Chọn **Chỉ xem** hoặc **Điều khiển**; ở chế độ Điều khiển, chuột và bàn phím giáo viên điều khiển máy học sinh trong LAN. Bấm **Thoát** để đóng và trả ảnh lưới về chế độ gọn. Nhật ký lớp học chỉ ghi kết nối/ngắt, lệnh, lỗi, cảnh báo, điểm danh, gửi/thu bài và giơ tay; không ghi từng lần chụp ảnh bình thường.

### 3.8. Quy tắc lớp học
Giáo viên bật/tắt từng quy tắc bằng nhấp chuột cho máy đã chọn/cả phòng: **Khóa Internet**, **Khóa phần mềm/ứng dụng**, **Từ khóa nhạy cảm**, **Khóa nền/trình duyệt Cốc Cốc**. Ứng dụng học tập chỉ cảnh báo để tránh giết nhầm bài đang làm; chỉ tiến trình cấm rõ ràng mới bị chặn khi quy tắc tương ứng bật. Vi phạm hiện trên lưới/nhật ký và ghi CSV. Cần thử trên máy Windows thật với Word/Excel/Scratch/trình duyệt học tập trước khi áp dụng cả phòng, nhất là khóa Internet/Cốc Cốc vì liên quan firewall/policy; khóa Internet chặn cả app học tập cần Internet ngoài LAN, mở khóa khi bài học cần mạng.


### 3.9. Chọn nhiều máy, điểm danh và nhật ký tiết
- Kéo chuột trên lưới để khoanh chọn nhiều khung máy học sinh (Ctrl+kéo để cộng thêm); bấm từng máy hoặc nút **Chọn dãy** vẫn dùng được. Mọi nút lệnh có mô tả khi đưa chuột vào.
- Nút mũi tên ở mép trái mở/ẩn menu bộ lọc; khi mở, vùng giám sát được đẩy sang phải, không bị che.
- **Điểm danh & Nhật ký tiết**: xem danh sách điểm danh theo ngày, sửa họ tên/lớp khi học sinh gõ sai, xuất CSV; nhật ký chỉ lưu hoạt động quan trọng (vi phạm, giơ tay/báo cáo, mở/tắt ứng dụng, mở/đổi tab, tắt/khởi động lại máy, khóa/mở, điểm danh, gửi/thu bài), không lưu nhấp chuột/gõ phím; lọc theo máy, loại, từ khóa và xuất CSV đúng phần đã lọc.
- **Giám sát → Ứng dụng đang mở theo máy**: liệt kê từng máy, ứng dụng đang dùng, tiêu đề cửa sổ và mọi ứng dụng đang mở; tìm/lọc theo ứng dụng hoặc máy. Dữ liệu lưu tại `server_data\DiemDanh\` và `server_data\NhatKyHoatDong\` cạnh chương trình giáo viên.
- SafeGuard chạy nền, từ khóa nhạy cảm, chặn giả lập/game và khóa Cốc Cốc mặc định luôn khóa, không hỏi; giáo viên tắt được từng quy tắc trong panel Quy tắc khi cần. **Khóa Internet / Mở Internet** nằm ngay trong nhóm **Khóa/Chặn** cùng khóa màn hình/USB/phần mềm/nội dung. Lưu ý giới hạn: khóa Internet chặn mọi chương trình ra ngoài LAN (IPv4 ngoài subnet + IPv6 toàn cầu), khóa Cốc Cốc chặn riêng Cốc Cốc gồm IPv6; cần Windows Firewall đang bật và quyền quản trị, nếu không app báo lỗi thay vì báo khóa giả; Cốc Cốc đang mở từ trước không bị đóng ngay khi agent khởi động để tránh mất bài chưa lưu, kết nối mới ngoài LAN bị chặn.

### 3.10. Khóa USB, thư mục gửi/thu bài và thu bài kiểm tra

**Chọn thư mục gửi/thu bài (chỉ nhấp chuột):**
1. Bấm nút chọn **thư mục gửi bài**; hộp thoại chọn thư mục của Windows mở ra, thầy chọn thư mục chứa đề/bài tập (ví dụ `D:\DeThi`) rồi bấm **OK**. Bấm **Cancel** thì lựa chọn cũ giữ nguyên.
2. Bấm nút chọn **thư mục lưu bài đã thu** và chọn nơi lưu (ví dụ `D:\BaiKiemTra`); chương trình tạo thư mục ngay để kiểm chứng ghi được.
3. Lựa chọn được nhớ trong `server_data\teacher_paths.conf` cạnh chương trình giáo viên, lần sau mở lại vẫn còn. Chưa chọn thì bài thu lưu mặc định vào `server_data\BaiDaThu`.
4. Bài thu luôn lưu theo `<thư mục thu>\<phòng>\<ngày>\<giờ>_<máy>\`; nếu thư mục thầy chọn đã kết thúc bằng `BaiDaThu` thì không lồng thêm `BaiDaThu` nữa. Nút **Mở thư mục bài đã thu** mở đúng phiên thu gần nhất trong thư mục đã chọn.
5. Danh sách gửi bài chỉ hiện **tệp thường nằm thẳng trong thư mục gửi** (không hiện thư mục con), mỗi tệp tối đa **16 MB** như gửi bài thông thường.

**Khóa/mở USB lưu trữ:**
- Bấm **Khóa USB** cho máy đã chọn/cả phòng: agent trên máy học sinh đặt chính sách Windows `RemovableStorageDevices` (`Deny_Read`/`Deny_Write`) cho đĩa tháo rời trong tài khoản học sinh đang đăng nhập, đồng thời thử đặt dịch vụ `USBSTOR` về `Start=4` nếu có quyền quản trị. Agent đọc lại registry để kiểm chứng rồi mới báo trạng thái; ghi không được sẽ báo lỗi thật kèm lý do, không báo thành công giả.
- **USB đã cắm từ trước có thể vẫn đọc được cho tới khi rút ra cắm lại** — hãy khóa USB trước khi học sinh cắm USB, hoặc yêu cầu rút/cắm lại sau khi khóa.
- Trạng thái khóa được lưu bền vững trên máy học sinh: agent khởi động lại, học sinh đăng nhập lại thì tự áp lại và báo trạng thái về lưới máy giáo viên.
- Bấm **Mở USB** để hoàn nguyên đúng giá trị gốc trước khi khóa (agent sao lưu trước khi sửa). Nếu trường vốn đã có chính sách cấm USB sẵn (`Deny_Read`/`Deny_Write = 1` từ trước), mở khóa sẽ trả về chính sách gốc đó nên USB vẫn bị cấm theo chính sách của trường — chương trình báo rõ trường hợp này.
- Giới hạn thật: lớp chính sách theo tài khoản học sinh có thể bị học sinh biết sửa registry của chính mình gỡ bỏ; lớp `USBSTOR` áp dụng mọi tài khoản nhưng cần quyền quản trị trên máy học sinh, thiếu quyền sẽ có cảnh báo trong nhật ký. Đây là khóa USB lưu trữ (ổ đĩa tháo rời), không khóa chuột/phím USB.
- Gỡ cài đặt QLPM-AI cũng hoàn nguyên khóa USB theo bản sao lưu. Nên **mở khóa USB trước khi gỡ** hoặc gỡ khi học sinh đang đăng nhập, vì hồ sơ học sinh chưa đăng nhập (hive chưa nạp) bộ cài không xử lý được phần chính sách theo tài khoản.

**Thu bài kiểm tra (thu xong tự xóa bài trên máy học sinh):**
1. Chỉ bật **Chế độ kiểm tra** khi thật sự muốn xóa bài trong `Desktop\NopBai` sau khi thu.
2. Quy trình hai pha: máy học sinh gửi bài → máy giáo viên lưu và **kiểm chứng số tệp + dung lượng đã ghi khớp** với xác nhận thu → chỉ khi khớp hoàn toàn, máy giáo viên mới gửi lệnh xóa **đúng các tệp đã thu đó** trong `Desktop\NopBai`. Tệp khác, thư mục con không liên quan không bị đụng tới.
3. Thu rỗng, thu lỗi, thiếu tệp, lệch dung lượng hoặc lưu trên máy giáo viên lỗi thì **tuyệt đối không xóa** và nhật ký ghi rõ lý do.
4. Nhật ký lớp học/nhật ký tiết ghi rõ từng máy: đã thu, đã gửi lệnh xóa, máy học sinh xác nhận đã xóa bao nhiêu tệp hoặc lỗi gì.
5. Lần đầu hãy thử với **một máy** và một tệp mẫu trước khi dùng cho cả phòng trong tiết kiểm tra thật.


### 3.11. Lịch phòng máy, chiếu màn hình và điều khiển bằng điện thoại

**Lịch phòng máy (Mốc 3):**
1. Bấm nút **Lịch phòng** trên thanh tiêu đề. Bảng hiện **thứ 2 đến thứ 7**, mỗi ngày **sáng 5 tiết** và **chiều 5 tiết** của tuần đang xem.
2. Chọn **Phòng** ở bộ lọc để xem lịch từng phòng, hoặc **Tất cả các phòng**. Bấm **Tuần trước/Tuần sau** hoặc chọn ngày bất kỳ trong ô **Tuần** (chương trình tự quy về thứ 2).
3. Xếp lịch mới: bấm dấu **+** ở ô trống, hoặc điền biểu mẫu **Xếp lịch lặp theo học kỳ** (phòng, thứ, buổi, tiết, lớp, môn, giáo viên, ghi chú, ngày bắt đầu/kết thúc học kỳ) rồi bấm **Xếp lịch**. Lịch tự lặp hằng tuần trong khoảng học kỳ đã chọn.
4. **Chặn trùng lịch:** cùng phòng + thứ + buổi + tiết còn buổi học thật chung trong học kỳ sẽ bị chặn, thông báo ghi rõ lớp đang giữ chỗ và ngày trùng đầu tiên.
5. Nghỉ một tuần: trong ô lịch bấm **Xóa buổi này** — chỉ buổi ngày đó bị xóa, các tuần còn lại giữ nguyên, và tiết đó của đúng ngày đó có thể xếp lịch khác. Bấm **Xóa cả chuỗi** khi muốn xóa toàn bộ lịch lặp của lớp trong học kỳ (đều có hộp xác nhận).
6. Lịch lưu bền vững tại `server_data\LichPhong\lich_phong.tsv` cạnh chương trình giáo viên; sao lưu thư mục `server_data` là giữ được lịch. Điện thoại điều khiển chỉ **xem** lịch, xếp/xóa lịch thực hiện trên máy giáo viên.

**Chiếu màn hình giáo viên / chiếu bài bạn:**
- Bấm **Chiếu GV** để chiếu màn hình giáo viên, hoặc chọn một máy học sinh rồi bấm **Chiếu bài bạn** để cả lớp xem bài mẫu. Hai chế độ hiển thị: toàn màn hình khóa phím/chuột hoặc cửa sổ thu phóng. Ba hồ sơ chiếu: **Slide / tiết kiệm băng thông** (mặc định) chạy 8/10/12 fps; **Video mượt (JPEG)** chạy 15/18/20 fps; **H.264 mượt 24–30 fps** nén video thật bằng Media Foundation có sẵn trong Windows nên nhẹ mạng hơn nhiều ở cùng độ mượt (chỉ chiếu màn hình giáo viên; chiếu bài mẫu học sinh vẫn chuyển tiếp JPEG gốc và báo rõ là JPEG dự phòng). Video JPEG và H.264 đều tự hạ nhịp, chất lượng/bitrate và độ phân giải theo bậc khi nhiều máy rớt khung, ghi chậm hoặc máy giáo viên quá tải CPU, rồi tự tăng lại thận trọng khi ổn định. Khung tối đa 1280×720. Thanh đang chiếu và hộp thoại chiếu hiện hồ sơ/codec thực tế, fps, bitrate H.264, số máy nhận H.264/JPEG dự phòng, băng thông hình ước lượng, tổng khung rớt và máy rớt nhiều nhất để biết máy nào yếu.
- **H.264 và máy không hỗ trợ:** phải cập nhật cả máy giáo viên và máy học sinh cùng bản mới. Máy học sinh chỉ nhận H.264 khi Windows của máy đó có bộ giải mã H.264 Media Foundation; Windows bản N có thể cần cài Media Feature Pack. Máy cũ, máy thiếu bộ giải mã hoặc máy báo lỗi giải mã giữa phiên tự nhận **JPEG dự phòng của cùng khung hình** trong cùng phiên, không bị ngắt kết nối và không kéo máy khác xuống JPEG. Nếu máy giáo viên không tạo được bộ mã hóa H.264 (ví dụ Windows bản N chưa có Media Feature Pack) thì cả phiên tự chuyển sang JPEG dự phòng, thanh đang chiếu hiện “H.264 → JPEG dự phòng” kèm lý do trong hộp thoại. Máy H.264 lỡ khung hình sẽ giữ khung tốt cuối cùng và chờ khung khóa kế tiếp (chương trình tự ép khung khóa khi máy mới vào/lỡ khung, tối đa 1 lần/giây) thay vì hiện hình vỡ.
- **Âm thanh kèm hình chiếu** (mặc định tắt): khi chiếu màn hình giáo viên, tích ô **Âm thanh kèm hình chiếu** trong hộp thoại chiếu để phát tiếng đầu ra của máy giáo viên (tiếng video/bài giảng đang phát trên máy GV) tới máy học sinh đồng bộ với hình. Tiếng được thu từ thiết bị phát mặc định của Windows, chuyển về mono 22050 Hz, thêm khoảng **0,35 Mbps mỗi máy** (30 máy khoảng 11 Mbps, 50 máy khoảng 18 Mbps). Chỉ chiếu màn hình giáo viên mới có tiếng; chiếu bài mẫu học sinh không kèm tiếng. Máy học sinh chạy Agent bản cũ chưa hỗ trợ tiếng vẫn nhận hình như thường. Nếu máy giáo viên không có thiết bị phát tiếng hoặc thiết bị lỗi, hình vẫn chiếu và thanh đang chiếu/hộp thoại báo rõ lỗi tiếng để kiểm tra loa/tai nghe, thiết bị đầu ra mặc định của Windows. Máy mạng chậm tự bỏ gói tiếng để không kéo chậm hình; trạng thái tiếng và số gói tiếng đã gửi/bỏ hiện trong hộp thoại chiếu.
- Màn hình đứng yên (slide không đổi) chỉ gửi nhịp giữ khoảng 1 lần/giây, nên giờ dạy slide tốn rất ít băng thông. Máy ghi chậm bị bỏ qua tạm thời để không kéo cả lớp chậm theo, máy đó tự nhận khung mới nhất sau đó.
- Băng thông H.264 ở bậc cao nhất: khoảng **2,4 Mbps/máy ở 24 fps** và **3,0 Mbps/máy ở 30 fps**, tức 30 máy khoảng 72/90 Mbps, 40 máy khoảng 96/120 Mbps; bật tiếng cộng thêm khoảng 0,35 Mbps/máy. Khi quá tải chương trình tự hạ xuống tối thiểu 12 fps, 854×480, 0,6 Mbps/máy. Máy nhận JPEG dự phòng tốn băng thông cao hơn H.264, nên tổng thực tế tăng theo số máy dự phòng hiện trên thanh đang chiếu. Vẫn khuyến nghị **mạng dây Gigabit** cho 30–40 máy; không coi switch/cổng 100 Mbps là đủ cho cả phòng khi bật tiếng hoặc có nhiều máy JPEG dự phòng. Để so sánh, JPEG khi hình thay đổi liên tục (khung khoảng 100 KB ở 10 fps) tốn khoảng 240 Mbps cho 30 máy, 320 Mbps cho 40 máy; Video JPEG 18–20 fps có thể cần khoảng 400–700 Mbps cho 30–40 máy trước khi tự điều tiết. Máy giáo viên nối Wi-Fi không phù hợp để chiếu cả phòng; khi mạng yếu hãy chọn H.264 24 fps, Slide 8 fps hoặc chiếu cho nhóm máy đã chọn. Đo thực tế theo `docs/PHIEU_DO_H264.md`.

**Điều khiển bằng điện thoại (QR + PIN):**
- Bấm **Cài đặt > Kết nối Điện thoại** trên máy giáo viên để bật (mặc định tắt), quét mã QR hiện trên máy giáo viên và nhập mã PIN 6 số. Mã QR/PIN chỉ hiện trên máy giáo viên.
- Điện thoại điều khiển được các lệnh lớp học thường dùng và xem lịch phòng; các thao tác quản trị nhạy cảm (bật/tắt kết nối điện thoại, đổi PIN, sửa tường lửa, hồ sơ phòng, thư mục gửi/thu bài, xếp/xóa lịch) chỉ làm trên máy giáo viên.
- Dùng xong bấm tắt kết nối điện thoại. Chỉ bật khi thầy cần điều khiển và điện thoại cùng mạng Wi-Fi/LAN với phòng máy.

---

## 4. Xử lý sự cố thường gặp

| Hiện tượng | Nguyên nhân thường gặp | Cách khắc phục |
|---|---|---|
| Giao diện hiện `Xem thử Demo · 40 máy mẫu` dù đã bật server | Mở trực tiếp `index.html` thay vì mở chương trình QLPM-AI | Nhấp đúp `QLPM_AI_Server.exe` để mở cửa sổ chương trình (kỹ thuật viên: `--serve --open` rồi vào `http://127.0.0.1:8787`); hoặc đổi `--http-port 8788` |
| Máy học sinh không tự dò thấy máy giáo viên | Chọn sai tên phòng, nhập sai mã phòng 4 ký tự, khác VLAN, hoặc Firewall chặn UDP `45451` | Chọn lại đúng tên phòng + mã phòng 4 ký tự thầy đã đặt; kiểm tra UDP `45451` từ mạng con cục bộ; hoặc cài với `server=<IP_GV>` trong file tham số |
| Báo *`TamperAttempt` / `watchdog_restart`* màu đỏ | Học sinh đã tắt `MayTram.exe` bằng Task Manager | Watchdog đã tự bật lại sau 1 giây; kiểm tra nhật ký CSV để nhắc nhở học sinh |
| Mất mạng khi máy đang bị khóa mà cần mở ngay | Máy GV mất kết nối | Nhấn **`Ctrl+Alt+Shift+U`** trên máy HS rồi nhập mật khẩu giáo viên |
| Không thấy tệp khi Thu bài | Học sinh chưa lưu vào `Desktop\NopBai` | Nhắc học sinh lưu bài vào đúng **`Desktop\NopBai`** |
| Không gỡ được phần mềm trên máy HS | Sai/thiếu mật khẩu GV (gỡ không mật khẩu bị chặn theo thiết kế) | Chạy `CaiDat_QLPM_AI.exe --uninstall` và nhập đúng mật khẩu đã đặt lúc cài; quản trị viên dùng cờ tường minh `QLPM_ADMIN_FORCE_UNINSTALL=1` khi thật cần |


## Kiểm tra máy học sinh đã cài QLPM-AI bằng nhấp chuột

- Nhìn **khay hệ thống** góc dưới phải màn hình: biểu tượng QLPM-AI hiện trạng thái đã kết nối/chưa kết nối máy giáo viên. Chỉ **Ctrl + Shift + nhấp chuột** vào biểu tượng mới mở xem trạng thái/menu; nhấp chuột thường không mở gì. Menu gồm Trạng thái kết nối, Kiểm tra kết nối, Mở nhật ký, Gỡ cài đặt (cần mật khẩu giáo viên). Học sinh không tự tắt/gỡ được nếu không có mật khẩu.
- Mở **Start Menu** hoặc **Desktop**, nhấp lối tắt **QLPM-AI Máy học sinh** để xem trạng thái.
- Mở **Settings > Apps > Installed apps** (Apps & Features), tìm **QLPM-AI Student Agent** để kiểm tra bản cài bằng MSI hoặc gỡ cài đặt bằng chuột. Cài bằng `CaiDat_QLPM_AI.exe` không tạo mục này; kiểm tra bằng biểu tượng khay/lối tắt ở trên.

## 5. Mã phòng 4 ký tự, tự vào, xóa máy thu hồi

- Mã phòng mới gồm **đúng 4 ký tự** chữ/số (ví dụ `A1B2`). Phòng cũ mã dài vẫn chạy; khi sửa/tạo phòng mới phải đặt mã 4 ký tự.
- Cài máy học sinh: chọn đúng tên phòng trong danh sách quét (phòng trùng tên phân biệt bằng tên máy giáo viên + địa chỉ IP), nhập mã phòng 4 ký tự, bấm Cài đặt. Đúng phòng, đúng mã là tự kết nối, không cần thầy phê duyệt, không nhập mã ghép nối, không gõ mật khẩu giáo viên tại máy học sinh.
- Máy học sinh chỉ nhận **bản băm** mật khẩu giáo viên đã niêm phong để kiểm tra khi gỡ cài đặt/mở khóa khẩn cấp; mật khẩu gốc không rời máy giáo viên. Đổi mật khẩu chỉ ghi nhật ký thời điểm/số máy đã cập nhật, không ghi mật khẩu cũ hay mới.
- Sai mã phòng nhiều lần từ một máy sẽ bị tạm khóa gia nhập 5 phút (chống dò mã).
- Mỗi lần cài máy học sinh tạo một khóa thiết bị riêng. Thầy chuột phải vào máy > **Xóa máy này khỏi phòng (thu hồi)**: máy bị ngắt ngay, khóa cũ bị chặn kể cả đổi tên/IP/khởi động lại; muốn vào lại phải cài lại và nhập đúng mã phòng. Xóa không gỡ cài đặt trên máy học sinh.
- Mã ghép nối 6 số cũ vẫn dùng được như cách dự phòng, không còn bắt buộc.

## 6. Cập nhật máy học sinh từ máy giáo viên (chữ ký Ed25519)

Từ bản này, thầy không phải đi từng máy cài lại khi có bản mới:

1. **Một lần cài thủ công cuối cùng để ghim khóa:** cập nhật máy giáo viên lên v1.12.10 trước, mở chương trình giáo viên, rồi cài v1.12.10 lên máy học sinh bằng bộ cài như bình thường (chọn đúng phòng, nhập mã phòng 4 ký tự; hoặc mã ghép nối 6 số). Bộ cài đăng ký bộ cập nhật quyền hệ thống `QLPM_MayTram_Update` chạy mỗi phút và ghim khóa công khai ký cập nhật của máy giáo viên vào `update_public_key.conf` trên máy học sinh (học sinh chỉ đọc). Máy còn v1.3.0/bản cũ chưa tự cập nhật được, giao diện báo rõ từng máy cần cài thủ công ghim khóa. Không dùng v1.3.0 để tự cập nhật: bản đó ký gói bằng khóa phòng mà học sinh tự ký giả được.
2. Khi có bản mới, thầy cài bản mới trên **máy giáo viên** và mở chương trình giáo viên. Nếu giải nén vào thư mục khác, chương trình tự nhận lại `server_data`/cấu hình phòng cũ đã ghi nhớ nếu thư mục mới chưa có cấu hình riêng; thầy vẫn nên sao lưu `server_data` trước khi đổi bản.
3. Bấm **Máy > Cập nhật máy HS** (ngay dưới **Cài máy HS**), bấm **Chọn file cập nhật…** rồi chọn `MayTram.exe` hoặc gói ZIP QLPM-AI **cùng phiên bản máy giáo viên** ở thư mục bất kỳ. Chương trình kiểm tra phiên bản, dung lượng, SHA-256 và chữ ký, hiện nguồn gói rồi nhớ lựa chọn cho lần sau. Không chọn riêng thì mặc định dùng `MayTram.exe` cạnh máy giáo viên; nút **Dùng file cạnh máy giáo viên** quay về cách mặc định. Chưa chọn máy nào là cập nhật cả phòng; chọn một số máy trên lưới là chỉ cập nhật các máy đó.
4. Chọn **Ngay khi tải xong**, **Sau giờ học** (hẹn số phút) hoặc **Khi máy khởi động lại**, rồi bấm **Bắt đầu cập nhật** và xác nhận.
5. Gói phát theo đợt 5 máy trong mạng phòng học, kiểm tra SHA-256 và chữ ký Ed25519 bằng khóa công khai đã ghim (agent kiểm tra khi tải, bộ cập nhật SYSTEM kiểm tra lại trước khi thay file), chống cài bản cũ hơn. Gói ký bằng khóa khác/khóa phòng, gói bị sửa và máy chưa ghim khóa đều bị từ chối rõ ràng. Cấu hình phòng, số máy, khóa thiết bị, khóa ghim và mật khẩu gỡ cài đặt được giữ nguyên, không nhập lại mã phòng.
6. Máy ngoại tuyến vào hàng chờ và tự cập nhật khi kết nối lại. Có nút **Tạm dừng / Tiếp tục / Thử lại máy lỗi / Hủy đợt**.
7. Không cập nhật khi đang trình chiếu, thu bài/kiểm tra hoặc điểm danh; chương trình chặn và báo rõ. Riêng ca kiểm tra chưa thu đủ bài: bảng cập nhật hiện khung vàng nêu đúng lớp/trạng thái/số chưa thu kèm nút **Mở đúng ca lớp ...**, nút **Bắt đầu cập nhật/Thử lại máy lỗi** tạm khóa; thu/kết thúc ca xong đợt đang chờ tự chạy lại. Đang cập nhật cũng không bắt đầu chiếu/thu bài được.
8. Bản mới không kết nối khỏe trong 4 phút thì máy tự quay về bản cũ và báo trạng thái trên máy giáo viên.

Lưu ý: gói chưa có chữ ký số Windows của nhà phát hành; chữ ký Ed25519 chứng minh gói do đúng máy giáo viên đã ghim khóa phát hành. Khóa riêng chỉ nằm trong `server_data\update_signing_key.conf` trên máy giáo viên — thầy sao lưu cả thư mục `server_data`, không gửi file khóa riêng cho máy học sinh/chat/ảnh chụp. Mất khóa riêng thì máy giáo viên sinh khóa mới và từng máy học sinh phải cài thủ công một lần để ghim lại khóa. Học sinh có quyền quản trị Windows vẫn can thiệp được như các giới hạn đã nêu.
