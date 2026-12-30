# QLPM-AI v1.2.0 — Ghi chú phát hành

## Điểm mới

### Lịch phòng máy (Mốc 3)
- Bảng lịch **thứ 2 đến thứ 7**, mỗi ngày **sáng 5 tiết** và **chiều 5 tiết**, xem theo tuần (tuần trước/tuần sau hoặc chọn ngày bất kỳ).
- **Lọc theo phòng** hoặc xem tất cả các phòng; xếp lịch cho từng hồ sơ phòng.
- **Lặp theo học kỳ:** chọn ngày bắt đầu/kết thúc, lịch tự lặp hằng tuần.
- **Chặn trùng lịch:** cùng phòng + thứ + buổi + tiết còn buổi học thật chung sẽ bị chặn, báo rõ lớp đang giữ chỗ và ngày trùng đầu tiên.
- **Xóa một buổi trong chuỗi lặp:** chỉ buổi ngày đó bị xóa, các tuần còn lại giữ nguyên; tiết của đúng ngày đó xếp lịch khác được. Xóa cả chuỗi là thao tác riêng, có xác nhận.
- Lưu bền vững tại `server_data\LichPhong\lich_phong.tsv` (ghi nguyên tử). Điện thoại chỉ xem lịch; xếp/xóa lịch trên máy giáo viên.

### Chiếu màn hình giáo viên / chiếu bài bạn
- Khung tối đa 1280×720, mã hóa một lần rồi phát cho các máy tương thích; máy cũ không hỗ trợ chiếu vẫn kết nối bình thường.
- **Ba hồ sơ chiếu:** Slide / tiết kiệm băng thông (mặc định, 8/10/12 fps), **Video mượt (JPEG)** (15/18/20 fps) và **H.264 mượt 24–30 fps** nén video thật bằng Media Foundation của Windows (Baseline, không khung B, độ trễ thấp, khung khóa khoảng 2 giây và ép khung khóa khi máy mới vào/lỡ khung). H.264 chỉ áp dụng khi chiếu màn hình giáo viên; chiếu bài mẫu học sinh vẫn chuyển tiếp JPEG gốc. Video JPEG và H.264 tự hạ nhịp, chất lượng/bitrate và độ phân giải theo bậc khi rớt khung/máy ghi chậm/CPU quá tải, tăng lại thận trọng sau các cửa sổ ổn định; thống kê khung gửi/rớt/codec theo từng máy, trạng thái hiện số máy H.264/JPEG dự phòng, bitrate và băng thông hình ước lượng.
- **Dự phòng JPEG rõ ràng:** máy học sinh cũ, thiếu bộ giải mã H.264 (Windows bản N có thể cần Media Feature Pack) hoặc báo lỗi giải mã giữa phiên tự nhận JPEG dự phòng của cùng khung hình; máy giáo viên không tạo được bộ mã hóa H.264 thì cả phiên chuyển sang JPEG và trạng thái hiện “H.264 → JPEG dự phòng” kèm lý do. Không đóng gói codec H.264 bên thứ ba: mã hóa/giải mã do thành phần Media Foundation của chính Windows có bản quyền thực hiện.
- **Bỏ khung tĩnh:** màn hình không đổi chỉ gửi nhịp giữ khoảng 1 lần/giây thay vì gửi lại JPEG đầy đủ mỗi nhịp, tiết kiệm phần lớn băng thông giờ dạy slide.
- **Âm thanh kèm hình chiếu** (mặc định tắt): tích ô trong hộp thoại chiếu màn hình giáo viên để phát tiếng đầu ra của máy GV tới máy học sinh đồng bộ với hình (mono 22050 Hz, khoảng **0,35 Mbps/máy**). Chỉ nguồn màn hình giáo viên mới có tiếng; chiếu bài mẫu học sinh không kèm tiếng. Máy Agent bản cũ vẫn nhận hình, không nhận tiếng. Không có thiết bị phát tiếng/thiết bị lỗi thì hình vẫn chiếu và trạng thái báo rõ lỗi tiếng; máy chậm tự bỏ gói tiếng, không kéo chậm hình.
- **Máy chậm không kéo cả lớp:** máy ghi chậm hơn hai nhịp khung bị bỏ qua tạm thời 1 giây rồi tự nhận khung mới nhất; đổi nguồn chiếu giữa chừng không còn làm máy đứng hình vì khung cũ lọt sau gói bắt đầu mới.

### Mật khẩu giáo viên & mã ghép nối cài máy học sinh
- Đặt mật khẩu giáo viên **một lần trên máy giáo viên** (**Cài đặt > Mật khẩu GV & ghép nối**, nhập hai lần + xác nhận); chỉ lưu hash PBKDF2 trong `server_data`, không lưu/xem lại được mật khẩu gốc. Điện thoại LAN không đặt lại mật khẩu/tạo mã được.
- Cài máy học sinh bằng **mã ghép nối 6 số dùng một lần** (khoảng 10 phút, sai quá 5 lần tự hủy, mỗi mã một máy): không gõ mật khẩu giáo viên tại máy học sinh, bộ cài chỉ nhận hash đã niêm phong AEAD (khóa dẫn xuất PBKDF2 600.000 vòng từ khóa phòng + mã ghép nối + nonce hai phía). Cách nhập mật khẩu thủ công vẫn còn làm dự phòng; gỡ cài đặt vẫn cần mật khẩu hiện tại của máy.
- Đặt lại mật khẩu: máy đang kết nối (agent mới) nhận mật khẩu mới ngay cho mở khóa khẩn cấp; máy tắt/agent cũ/gỡ cài đặt/khởi động lại vẫn mật khẩu cũ tới khi ghép nối/cài lại bằng mã mới.
- Làm mới giao diện bộ cài máy học sinh và hộp thoại thiết lập phòng máy giáo viên (dải tiêu đề xanh dầu, vạch nhấn vàng, nút chính nổi bật, nhãn bước rõ ràng).

### Điều khiển bằng điện thoại
- Bật thủ công trên máy giáo viên (mặc định tắt), quét QR và nhập PIN 6 số hiện trên máy giáo viên, điện thoại cùng mạng Wi-Fi/LAN.
- Thao tác quản trị nhạy cảm vẫn chỉ làm trên máy giáo viên.

## Băng thông chiếu nhiều máy (ước lượng)

Khung JPEG khoảng 100 KB ở 10 fps khi hình thay đổi liên tục, chưa gồm khoảng 4% chi phí TCP:

| Số máy | Băng thông đường xuống máy giáo viên |
|---|---|
| 30 | khoảng 240 Mbps |
| 40 | khoảng 320 Mbps |
| 50 | khoảng 400 Mbps |

Hồ sơ H.264 bậc cao nhất khoảng 2,4 Mbps/máy ở 24 fps và 3,0 Mbps/máy ở 30 fps (30 máy khoảng 72/90 Mbps; 40 máy khoảng 96/120 Mbps), tự hạ tối thiểu 0,6 Mbps/máy khi quá tải; máy JPEG dự phòng tốn cao hơn nên tổng tăng theo số máy dự phòng. Slide đứng yên tốn ít hơn nhiều nhờ bỏ khung tĩnh. Bật âm thanh kèm hình chiếu cộng thêm khoảng 0,35 Mbps mỗi máy (30 máy khoảng 11 Mbps, 50 máy khoảng 18 Mbps). Hình động/video JPEG (khung khoảng 150 KB) ở 50 máy có thể tới khoảng 600 Mbps. Khuyến nghị mạng dây Gigabit cho cả phòng 30–40 máy; không coi switch/cổng 100 Mbps là đủ cho cả phòng khi bật tiếng/có máy dự phòng; máy giáo viên nối Wi-Fi không phù hợp để chiếu cả phòng. Mạng yếu: chọn H.264 24 fps, hạ Slide 8 fps hoặc chiếu cho nhóm máy đã chọn. Phiếu đo máy thật: `docs/PHIEU_DO_H264.md`.

## Lưu ý khi cập nhật
- Cập nhật cả máy giáo viên và máy học sinh cùng một bản để dùng chiếu màn hình và lịch phòng đầy đủ.
- Thử trọn vòng trên **một máy học sinh cô lập** trước khi cài cả phòng: cài/nâng cấp, kết nối, khóa/mở, gửi/thu bài, chiếu, lịch phòng, gỡ đúng/sai mật khẩu, cài lại.
- Gói tải: `QLPM-AI-v1.2.0-windows-x64` trong mục Artifacts của lần build Windows trên GitHub Actions. File chưa ký số có thể bị Chrome chặn; tải bằng Edge và chọn Keep/Keep anyway cho đúng gói đã đối chiếu.

## Bổ sung sau thử máy thật 29/12/2026 (khóa/nhật ký/giám sát)

- Khóa Internet chặn mọi chương trình ra ngoài LAN (IPv4 + IPv6 toàn cầu), kiểm chứng rule tồn tại và Windows Firewall đang bật; lỗi quyền/tường lửa tắt được báo rõ.
- Nhật ký chỉ lưu hoạt động quan trọng, bỏ nhấp chuột/gõ phím/xác nhận thường; thêm mở/tắt ứng dụng, mở/đổi tab; lọc theo máy/loại/từ khóa, xuất CSV đã lọc.
- Giám sát bổ sung danh sách ứng dụng đang mở theo từng máy.

## Bổ sung sau thử máy thật 29/12/2026 (9 mục giao diện/cài đặt)

- Giao diện giám sát nhúng thẳng trong chương trình máy giáo viên: giải nén bản mới đè thư mục cũ không còn hiện giao diện cũ; nút **Cài máy HS** trên thanh trên mở thẳng panel đặt mật khẩu giáo viên và tạo mã ghép nối 6 số, phân biệt rõ mã phòng / mật khẩu GV / mã ghép nối, mã dùng xong tự tạo mã cho máy tiếp theo.
- Menu chuột phải của app hiện trên lưới (khoảng trống và thẻ máy), không còn menu Back/Refresh/Save as/Print của trình duyệt; thanh Đang chiếu chỉ hiện khi đang chiếu thật, kể cả sau khi xem Demo; chưa chọn máy thì nút Điều khiển HD bị khóa thật, không còn vào máy đã xem trước đó.
- Trình chiếu gom một menu cả desktop và điện thoại; Giám sát > App đang mở liệt kê phần mềm từng máy đang mở; ô sửa số máy bỏ nhãn thừa, hiện rõ số.
- Tắt hết App đóng thêm cửa sổ thư mục/ổ đĩa File Explorer bằng lệnh đóng cửa sổ, không tắt thanh tác vụ/màn hình nền.
- Bộ cài và hộp thoại thiết lập phòng dùng giao diện Windows hiện đại, nét theo tỉ lệ màn hình; ô mã ghép nối dán được dạng `123 456`.

## Cập nhật 30/12/2026 — Mã phòng 4 ký tự, tự vào, xóa máy thu hồi

- Mã phòng mới gồm **đúng 4 ký tự** chữ/số (ví dụ `A1B2`). Phòng cũ mã dài vẫn chạy; khi sửa/tạo phòng mới phải đặt mã 4 ký tự.
- Cài máy học sinh: chọn đúng tên phòng trong danh sách quét (phòng trùng tên phân biệt bằng tên máy giáo viên + địa chỉ IP), nhập mã phòng 4 ký tự, bấm Cài đặt. Đúng phòng, đúng mã là tự kết nối, không cần thầy phê duyệt, không nhập mã ghép nối, không gõ mật khẩu giáo viên tại máy học sinh.
- Máy học sinh chỉ nhận **bản băm** mật khẩu giáo viên đã niêm phong để kiểm tra khi gỡ cài đặt/mở khóa khẩn cấp; mật khẩu gốc không rời máy giáo viên. Đổi mật khẩu chỉ ghi nhật ký thời điểm/số máy đã cập nhật, không ghi mật khẩu cũ hay mới.
- Sai mã phòng nhiều lần từ một máy sẽ bị tạm khóa gia nhập 5 phút (chống dò mã).
- Mỗi lần cài máy học sinh tạo một khóa thiết bị riêng. Thầy chuột phải vào máy > **Xóa máy này khỏi phòng (thu hồi)**: máy bị ngắt ngay, khóa cũ bị chặn kể cả đổi tên/IP/khởi động lại; muốn vào lại phải cài lại và nhập đúng mã phòng. Xóa không gỡ cài đặt trên máy học sinh.
- Mã ghép nối 6 số cũ vẫn dùng được như cách dự phòng, không còn bắt buộc.
