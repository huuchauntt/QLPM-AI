# Kiểm tra lý thuyết & chấm bài tự động (v1.4.0, đợt 1)

Chức năng **Kiểm tra** trên thanh công cụ máy giáo viên: ngân hàng đề,
phát đề đảo riêng từng học sinh, trình làm bài toàn màn hình trên máy
học sinh, tự động lưu hai phía, chấm tự động + chấm tay tự luận,
xuất bảng điểm Excel/CSV. Đáp án **không bao giờ gửi xuống máy học
sinh**; chấm hoàn toàn trên máy giáo viên.

## Soạn đề

Bấm **Kiểm tra > Chọn file đề (.docx/.txt)** hoặc dán nội dung vào ô
soạn đề, rồi **Xem trước** để kiểm tra từng câu (câu lỗi hiện rõ),
sửa ngay trong ô soạn rồi xem trước lại, đạt mới **Lưu bộ đề**.
Bộ đề lưu trong `server_data/exams/`, dùng lại nhiều lớp.

Cú pháp mỗi câu (điểm tùy chọn `|diem=0.5`, không ghi thì chia đều
thang 10):

```text
[MCQ] Câu 1: Giao thức nào truyền trang web an toàn?
A. HTTP  B. FTP  *C. HTTPS  D. SMTP

[DS] Câu 2: Nhận định về địa chỉ IPv4:
*a) Gồm 4 octet 8 bit.  b) Dùng hệ cơ số 16.
*c) Mỗi octet 0-255.    d) Dài 128 bit.

[DIEN] Câu 3: Bộ nhớ chỉ đọc viết tắt là [[ROM|Read Only Memory]].

[TL|diem=2] Câu 4: Trình bày nguyên tắc đặt mật khẩu mạnh.
Gợi ý: dài, trộn ký tự, không dùng lại, bật xác thực hai lớp.
```

- `[MCQ]` trắc nghiệm 1 đáp án, dấu `*` trước phương án đúng.
- `[DS]` đúng/sai nhiều ý, dấu `*` trước ý đúng; điểm chia đều từng ý.
- `[DIEN]` điền khuyết, nhiều đáp án đúng ngăn bằng `|`; chấm bỏ qua
  hoa/thường, khoảng trắng thừa, dấu phẩy/dấu chấm thập phân.
- `[TL]` tự luận, giáo viên chấm tay theo hàng đợi, hệ thống cộng điểm.
- Không ghi thẻ: có A-D là trắc nghiệm, a-d là đúng/sai, có `[[ ]]`
  là điền khuyết, còn lại là tự luận.
- File Word đánh số tự động có thể mất chữ "Câu n" khi nhập: kiểm tra
  ở màn hình xem trước và sửa trước khi lưu. Hình ảnh trong Word chưa
  nhập ở đợt 1.

## Danh sách lớp & phát đề

1. Nạp danh sách lớp từ file CSV/TXT/XLSX (cột: mã học sinh, họ tên,
   lớp) hoặc dán trực tiếp; hoặc thêm dòng thủ công.
2. Gán máy cho từng học sinh (nút gán theo thứ tự máy đang online,
   sửa từng dòng được). Danh sách bị khóa khi phát đề: học sinh chỉ
   xác nhận tên của mình trên máy đã gán, không tự đổi.
3. Chọn bộ đề, thời gian, hiện điểm ngay hay ẩn điểm, khóa Internet.
4. **Kiểm tra sẵn sàng**: máy chưa kết nối hoặc bản cũ chưa hỗ trợ
   kiểm tra hiện rõ lý do. Đạt mới **Phát đề**.
5. Mỗi học sinh nhận đề đảo câu + đảo phương án riêng (cố định theo
   học sinh: rớt mạng/khởi động lại/kết nối lại vẫn đúng đề đó, bài
   đã làm và thời gian còn lại theo đồng hồ máy giáo viên).

## Trong giờ kiểm tra

- Máy học sinh: cửa sổ toàn màn hình trên cùng, lưới số câu, đánh
  dấu phân vân, đồng hồ đếm ngược, trạng thái lưu (đã lưu trên máy
  này / đang gửi / máy giáo viên đã nhận). Chuyển cửa sổ bị đếm
  cảnh báo và báo về máy giáo viên; đây là hạn chế + ghi nhận bất
  thường, không phải chống gian lận tuyệt đối.
- Tự động lưu mỗi thay đổi về máy giáo viên và niêm phong mã hóa
  trên máy học sinh. Mất mạng vẫn làm tiếp; hết giờ bài được niêm
  phong, kết nối lại tự nộp. Nộp thành công có biên nhận.
- Giáo viên: xem trạng thái từng máy (đang làm/đã nộp/cảnh báo/số
  câu đã làm), **Gia hạn**, **Thu bài** một máy hoặc cả lớp,
  **Kết thúc ca**, **Mở lại bài** cho học sinh gặp sự cố.
- Hết giờ: máy giáo viên tự chốt từ bản lưu mới nhất, kể cả máy
  đang rớt mạng.

## Chấm & xuất điểm

- Trắc nghiệm/đúng-sai/điền khuyết chấm tự động ngay khi nộp.
- Tự luận vào **hàng đợi chấm tay**: đọc bài, nhập điểm + nhận xét,
  hệ thống tự cộng. Chưa chấm xong bảng điểm ghi "Chờ chấm".
- **Xuất Excel** (.xlsx thật) hoặc CSV: đúng thứ tự danh sách lớp,
  thang 10, phân biệt vắng/chưa nộp/chờ chấm.
- Ca thi và bài làm lưu bền vững trong `server_data/exam_session.txt`;
  tắt/mở lại chương trình giáo viên khôi phục đúng ca đang chạy.

## Giới hạn đợt 1

- Chưa nhập hình ảnh từ Word, chưa câu nhiều đáp án/ghép nối, chưa
  thi thực hành hỗn hợp (thu bài thực hành vẫn dùng chế độ thu bài
  kiểm tra sẵn có).
- Máy học sinh phải cập nhật bản có chức năng kiểm tra (v1.4.0) ở cả
  hai phía; máy bản cũ hiện "chưa hỗ trợ" ở bước sẵn sàng.
- Không cập nhật phần mềm ngay trước/trong giờ kiểm tra.
