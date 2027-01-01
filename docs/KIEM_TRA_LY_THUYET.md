# Kiểm tra lý thuyết & chấm bài tự động (QLPM-AI v1.12.10)

Chức năng **Kiểm tra** trên thanh công cụ máy giáo viên (nhóm **Giám sát · Khóa/Chặn · Gửi/Thu · Kiểm tra · Máy**, tách riêng **Điều khiển HD**). Khi ca chưa thu đủ bài, dải trạng thái ca luôn hiện dưới thanh công cụ kèm nút **Mở đúng ca**, lệnh cấm tới máy thuộc ca bị làm mờ/khóa và cập nhật máy HS bị chặn kèm nút mở đúng ca: ngân hàng đề,
phát đề đảo riêng từng học sinh, trình làm bài toàn màn hình trên máy
học sinh, tự động lưu hai phía, chấm tự động + chấm tay tự luận,
xuất bảng điểm Excel/CSV. Đáp án **không bao giờ gửi xuống máy học
sinh**; chấm hoàn toàn trên máy giáo viên.

Chức năng hiện có gồm: câu nhiều đáp án, ghép nối, nhóm câu dùng chung
đoạn văn/hình ảnh, nhập ảnh từ Word, kiểm tra sẵn sàng chi tiết từng
máy, tạm dừng/tiếp tục ca, chuyển bài sang máy khác, nhật ký vi phạm,
sửa đáp án + chấm lại giữ lịch sử, phiếu phúc khảo và thống kê câu
hỏi. Đề/ca thi cũ vẫn đọc và dùng tiếp được; máy học sinh bản cũ chỉ làm được đề dùng tính năng tương thích, đề dùng tính năng mới bị chặn rõ lí do ở bước sẵn sàng.

## Soạn đề

Bấm **Kiểm tra**, chọn file đề (.docx/.txt) hoặc dán nội dung vào ô
soạn đề, rồi **Xem trước** để kiểm tra từng câu (câu lỗi hiện rõ),
sửa ngay trong ô soạn rồi xem trước lại, đạt mới **Lưu bộ đề**.
Bộ đề lưu trong `server_data/exams/`, dùng lại nhiều lớp.

Cú pháp mỗi câu (điểm tùy chọn `|diem=0.5`, không ghi thì chia đều
thang 10):

```text
[MCQ] Câu 1: Giao thức nào truyền trang web an toàn?
A. HTTP  B. FTP  *C. HTTPS  D. SMTP

[MULTI|diem=2] Câu 2: Bộ nhớ trong gồm những thành phần nào?
*A. RAM  B. Ổ cứng  *C. ROM  D. Chuột

[MATCH|diem=2] Câu 3: Ghép thiết bị với chức năng.
1. CPU = Bộ xử lý trung tâm
2. RAM = Bộ nhớ tạm
3. Chuột = Thiết bị nhập

[DS] Câu 4: Nhận định về địa chỉ IPv4:
*a) Gồm 4 octet 8 bit.  b) Dùng hệ cơ số 16.
*c) Mỗi octet 0-255.    d) Dài 128 bit.

[GROUP] Đọc đoạn văn sau rồi trả lời Câu 5-6.
Máy tính gồm phần cứng và phần mềm... (đoạn văn/hình dùng chung)
[MCQ] Câu 5: ...?
A. ...  *B. ...
[MCQ] Câu 6: ...?
*A. ...  B. ...
[/GROUP]

[DIEN] Câu 7: Bộ nhớ chỉ đọc viết tắt là [[ROM|Read Only Memory]].

[TL|diem=2] Câu 8: Trình bày nguyên tắc đặt mật khẩu mạnh.
Gợi ý: dài, trộn ký tự, không dùng lại, bật xác thực hai lớp.
```

- `[MCQ]` trắc nghiệm 1 đáp án, dấu `*` trước phương án đúng (hoặc
  dòng `Đáp án: C`).
- `[MULTI]` nhiều đáp án: đánh dấu `*` mọi đáp án đúng (hoặc
  `Đáp án: B, D`). Chấm một phần: điểm = điểm câu × max(0, chọn
  đúng − chọn sai) / tổng đáp án đúng, nên chọn hết mọi phương án
  không lợi hơn chọn đúng.
- `[MATCH]` ghép nối: mỗi cặp một dòng `1. Trái = Phải`, hoặc viết
  hai cột riêng rồi `Đáp án: 1-b, 2-a`. Cột phải đảo thứ tự riêng
  từng học sinh và mã cột phải được thay bằng mã mờ, học sinh không
  suy ra đáp án từ dữ liệu nhận được. Chấm theo từng cặp đúng.
- `[DS]` đúng/sai nhiều ý, dấu `*` trước ý đúng; điểm chia đều từng ý.
- `[GROUP]...[/GROUP]` nhóm câu dùng chung đoạn văn/hình ảnh/dữ
  kiện: khi đảo đề cả nhóm di chuyển như một khối, thứ tự câu trong
  nhóm giữ nguyên, không tách nhóm.
- `[DIEN]` điền khuyết, nhiều đáp án đúng ngăn bằng `|`; chấm bỏ qua
  hoa/thường, khoảng trắng thừa, dấu phẩy/dấu chấm thập phân.
- `[TL]` tự luận, giáo viên chấm tay theo hàng đợi, hệ thống cộng điểm.
- Không ghi thẻ: có A-D và một dấu `*` là trắc nghiệm, nhiều dấu `*`
  là nhiều đáp án, a-d là đúng/sai, có `[[ ]]` là điền khuyết, còn
  lại là tự luận.

### Ảnh từ Word

File `.docx` có ảnh nhúng: ảnh được trích tự động, chèn mốc
`[[IMG:img1]]` đúng vị trí trong ô soạn đề và hiển thị ở xem trước
giáo viên lẫn trình làm bài học sinh (kể cả trong đoạn văn dùng
chung và phương án). Giới hạn an toàn: tối đa 20 ảnh/đề, 512 KB/ảnh,
tổng 1 MB, chỉ PNG/JPEG/GIF/WebP thật. Ảnh vượt giới hạn hoặc sai
định dạng bị bỏ và báo rõ tên file để giảm kích thước rồi nhập lại,
không lặng lẽ mất ảnh. File Word đánh số tự động có thể mất chữ
"Câu n" khi nhập: kiểm tra ở xem trước và sửa trước khi lưu.

## Danh sách lớp, sẵn sàng chi tiết & phát đề

1. Nạp danh sách lớp từ file CSV/TXT/XLSX hoặc dán trực tiếp.
2. Gán máy cho từng học sinh (gán theo thứ tự máy online, sửa từng
   dòng được). Danh sách bị khóa khi phát đề.
3. Chọn bộ đề, thời gian, hiện điểm ngay hay ẩn điểm, khóa Internet.
4. **Kiểm tra sẵn sàng**: máy giáo viên dò thật từng máy và hiện từng
   mục đạt ✓ / lưu ý ! / chưa đạt ✗ kèm lí do: kết nối, phiên bản và
   khả năng theo tính năng đề sử dụng, WebView2, nhận đề/ảnh (số ảnh
   và dung lượng gói đề), khóa Internet/USB/màn hình, danh tính máy
   (tài khoản Windows/tên máy), đồng hồ lệch so với máy giáo viên
   (lệch quá 120 giây là chưa đạt). Máy còn mục ✗ thì chưa phát đề
   được; mục ! vẫn phát được nhưng hiện rõ.
5. Mỗi học sinh nhận đề đảo riêng (nhóm câu đảo theo khối, ghép nối
   đảo cột phải), cố định theo học sinh: rớt mạng/khởi động lại vẫn
   đúng đề đó, bài đã làm và thời gian còn lại theo máy giáo viên.

## Trong giờ kiểm tra

- Máy học sinh: cửa sổ toàn màn hình trên cùng, lưới số câu, đánh
  dấu phân vân, đồng hồ đếm ngược, trạng thái lưu. Chuyển cửa sổ,
  sao chép/dán, chuột phải, phím bị chặn, thử mở DevTools... được
  ghi vào **nhật ký vi phạm** kèm thời điểm, mức độ và ứng dụng/cửa
  sổ đang mở (nếu lấy được). Hệ thống chỉ ghi nhận để giáo viên xử
  lí, **không tự hủy bài, không tự trừ điểm**.
- Tự động lưu mỗi thay đổi về máy giáo viên và niêm phong mã hóa
  trên máy học sinh. Mất mạng vẫn làm tiếp; hết giờ bài được niêm
  phong, kết nối lại tự nộp. Nộp thành công có biên nhận (hiện điểm
  tự động nếu giáo viên bật hiện điểm).
- Giáo viên: xem trạng thái từng máy kèm sẵn sàng chi tiết, số lần
  mất tập trung và vi phạm chưa xử lí; **Gia hạn**, **Tạm dừng ca /
  Tiếp tục ca** (đóng băng đồng hồ, khóa nhập liệu), **Thu bài** một
  máy hoặc cả lớp, **Kết thúc ca**, **Mở lại bài**, **Chuyển máy**
  (bài sang máy trống, giữ đề đã đảo, câu đã làm và thời gian; máy
  cũ đóng cửa sổ bài), **Dò sẵn sàng chi tiết** lại giữa ca.
- Hết giờ: máy giáo viên tự chốt từ bản lưu mới nhất, kể cả máy
  đang rớt mạng.

## Vi phạm, sửa đáp án, phúc khảo, thống kê

- **Nhật ký vi phạm** (tab Tổ chức & Thu bài): xem từng sự kiện, đặt trạng thái Đã
  xem/nhắc nhở, Xác nhận vi phạm hoặc Bỏ qua, kèm ghi chú xử lí.
  Lặp cùng loại nhiều lần mức độ tự nâng.
- **Sửa đáp án và chấm lại** (tab Tổng hợp & Phúc khảo): chọn câu, nhập đáp án mới theo
  hướng dẫn từng loại câu và lí do bắt buộc; hệ thống chấm lại toàn
  lớp, giữ lịch sử điểm cũ/mới từng học sinh, lí do và thời điểm.
- **Phiếu phúc khảo** từng học sinh (nút ở dòng học sinh): phiếu HTML
  in được gồm đề kèm đoạn văn/ảnh, bài làm, đáp án đúng, điểm từng
  câu và thang 10, lịch sử sửa đáp án, chuyển máy/mở lại, nhật ký vi
  phạm và trạng thái xử lí, dòng giáo viên ký.
- **Thống kê câu hỏi** (tab Tổng hợp & Phúc khảo): mỗi câu có đúng hết/một phần/sai/bỏ
  trống, điểm trung bình %, độ khó (Dễ/Trung bình/Khó/Rất khó — cần
  xem lại đề), phân bố lựa chọn, cảnh báo đáp án gây nhiễu mạnh và
  đáp án điền khuyết sai hay gặp.

## Chấm & xuất điểm

- Câu tự động chấm ngay khi nộp; tự luận vào hàng đợi chấm tay.
- **Xuất Excel** (.xlsx thật) hoặc CSV: đúng thứ tự danh sách lớp,
  thang 10, phân biệt vắng/chưa nộp/chờ chấm, thêm cột vi phạm chưa
  xử lí/tổng.
- Ca thi, bài làm, vi phạm, lịch sử sửa đáp án lưu bền vững trong
  `server_data/exam_sessions/` theo từng ca; tắt/mở lại chương trình giáo viên khôi phục đúng ca (kể cả đang tạm dừng), ca lớp trước không bị ca lớp sau ghi đè.

## Giới hạn

- Thi thực hành hỗn hợp xem [Thi thực hành hỗn hợp](KIEM_TRA_THUC_HANH_HON_HOP.md).
- Máy giáo viên và máy học sinh nên cùng v1.12.10; máy cũ chỉ làm được đề dùng tính năng tương thích và hiện rõ lí do khi đề dùng tính năng mới.
- Không cập nhật phần mềm ngay trước/trong giờ kiểm tra.
- Nhật ký vi phạm là bằng chứng hỗ trợ giáo viên xử lí, không phải
  chống gian lận tuyệt đối.
