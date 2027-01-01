# Ngân hàng đề (QLPM-AI v1.12.10): nhãn, nhân bản, chia sẻ, lịch sử, sao lưu

Mục **Ngân hàng đề** và **Lịch sử sử dụng** trong tab **Ra đề & Ngân hàng** của panel **Kiểm tra** (chỉ máy giáo viên; điện thoại LAN không truy cập được).
Ngân hàng đề nằm phía máy giáo viên; đề cũ vẫn đọc, phát và chấm như cũ.

## Mức độ, nhãn, tìm kiếm/lọc

- Khi lưu đề ở tab Ra đề & Ngân hàng, thầy chọn **Mức độ** (Nhận biết / Thông hiểu /
  Vận dụng / Vận dụng cao / Hỗn hợp) và ghi **Nhãn** cách nhau dấu phẩy
  (ví dụ `giữa kì, bộ nhớ, 15 phút`).
- Đề đã lưu: chọn đề đã lưu, sửa mức độ/nhãn ở mục Ngân hàng đề rồi bấm
  **Lưu mức độ + nhãn cho đề đang chọn**.
- **Tìm / Lọc ngân hàng đề**: từ khóa không cần gõ dấu (`bo nho` khớp
  “bộ nhớ”), tìm trong tên đề, môn, khối, mức độ, nhãn, nội dung câu
  hỏi và phương án; lọc thêm theo môn/khối/mức độ/nhãn/loại câu.
  Danh sách đề đã lưu chỉ còn đề khớp, câu khớp được liệt kê ngay dưới.
  Bấm **Bỏ lọc** để hiện lại tất cả.
- Nhãn/mức độ lưu ở file phụ `server_data/exams/<mã đề>.meta`, không
  sửa file đề `.exam`: bản QLPM-AI cũ vẫn đọc được bộ đề (chỉ không
  thấy nhãn), đề cũ chưa có nhãn vẫn dùng bình thường.

## Nhân bản đề theo khối/môn/mức độ

Chọn đề đã lưu, sửa **Tên đề nhân bản / Môn / Khối-Lớp / Mức độ /
Nhãn** ở mục Ngân hàng đề rồi bấm **Nhân bản đề đang chọn**. Câu hỏi, nhóm, ảnh,
điểm và đáp án giữ nguyên; bản mới có mã riêng và ghi nguồn gốc
“Nhân bản từ …”. Đề gốc không bị sửa.

**Đưa vào ô soạn** đưa nội dung đề về ô soạn để sửa rồi lưu thành bộ đề
mới: bản *không đáp án* để bổ sung đáp án cho đề nháp, bản *kèm đáp án*
chỉ dùng trên máy giáo viên.

## Chia sẻ bộ đề giữa các máy giáo viên (.qlpmde)

1. Chọn đề (hoặc xuất tất cả), đặt **Mật khẩu gói** từ 8 ký tự.
2. Bấm **Xuất gói chia sẻ đề đang chọn** / **Xuất gói chia sẻ tất cả đề**,
   nhận file `.qlpmde`.
3. Gửi file cho đồng nghiệp; **mật khẩu gửi qua kênh riêng** (không gửi
   cùng file).
4. Máy nhận: mục Ngân hàng đề → chọn file gói → nhập mật khẩu →
   **Kiểm tra gói trước khi nhập** (hiện từng bộ đề, kèm/không kèm đáp
   án, đề trùng) → **Nhập / Khôi phục gói** với cách *Nhập thêm*.

Bảo mật đáp án:

- Gói **kèm đáp án bắt buộc có mật khẩu** và toàn bộ nội dung được mã
  hóa ChaCha20-Poly1305 (khóa dẫn xuất PBKDF2-HMAC-SHA256 210.000 vòng,
  muối/nonce ngẫu nhiên). Sai mật khẩu hoặc file bị sửa đều bị từ chối,
  không nhập một phần.
- Bỏ chọn **Gói chia sẻ kèm đáp án** thì đáp án bị **gỡ thật** khỏi gói
  (đáp án trắc nghiệm/Đúng-Sai/ghép nối/điền khuyết và gợi ý chấm tự
  luận). Máy nhận nhập thành **bản nháp gắn nhãn “chưa có đáp án”**,
  chưa phát thi được; đồng nghiệp bấm **Đưa vào ô soạn (không đáp án)**,
  bổ sung đáp án rồi lưu thành bộ đề mới.
- Đề trùng (cùng mã hoặc cùng nội dung câu hỏi/đáp án) mặc định bị bỏ
  qua khi nhập; muốn giữ cả hai thì chọn **Nhập cả đề trùng thành bản sao**.
- Gói tối đa 36 MB nội dung; vượt quá chương trình báo rõ, không cắt cụt.

## Lịch sử sử dụng và cảnh báo chất lượng câu hỏi

Mỗi ca thi được ghi vào lịch sử (`server_data/exam_usage.txt`): lớp,
thời điểm, số học sinh vào bài và thống kê từng câu, cập nhật khi ca
thay đổi/kết thúc/sửa đáp án. Mục 8 hiện lịch sử theo đề đang chọn
hoặc toàn bộ ngân hàng, gộp nhiều ca theo từng câu.

Cảnh báo (chỉ kết luận khi câu đã có từ 10 bài làm):

- **Câu quá dễ**: điểm trung bình ≥ 95% và ≥ 90% làm đúng trọn.
- **Câu quá khó / khó**: điểm trung bình ≤ 20% (nguy hiểm) hoặc < 35%.
- **Dấu hiệu đáp án có thể sai**: phương án sai được chọn nhiều hơn đáp
  án đúng và chiếm ≥ 35% bài, hoặc nhóm học sinh điểm cao làm đúng ít
  hơn nhóm điểm thấp (độ phân biệt âm). Thầy kiểm tra lại đáp án trước
  khi dùng tiếp; hệ thống không tự sửa đáp án.
- Nhiều bài bỏ trống (≥ 40%), phương án nhiễu không ai chọn, đáp án
  đúng dài bất thường, phương án “tất cả đều đúng”.

Cảnh báo là gợi ý rà soát, không phải kết luận chắc chắn: câu phân loại
học sinh giỏi vốn khó, lớp chưa dạy tới nội dung cũng làm câu trông khó.

## Sao lưu / khôi phục toàn bộ (.qlpmbk)

**Sao lưu toàn bộ ngân hàng + ca thi + bảng điểm** tạo file `.qlpmbk`
gồm: mọi bộ đề + nhãn/mức độ, lịch sử sử dụng, ca thi hiện tại (bài
làm, điểm, vi phạm, lịch sử sửa đáp án), bảng điểm CSV/XLSX và file
thực hành đã thu. Gói chứa đáp án và điểm học sinh nên **đặt mật khẩu**
và cất như tài liệu mật; quên mật khẩu thì không khôi phục được.

Khôi phục: chọn file `.qlpmbk` → nhập mật khẩu → **Kiểm tra gói** →
chọn cách nhập:

- **Nhập thêm vào ngân hàng (an toàn)**: thêm bộ đề mới, hợp nhất lịch
  sử; ca thi trong gói chỉ khôi phục khi hiện không có ca chưa kết thúc.
- **Khôi phục thay thế toàn bộ**: thay ngân hàng đề, lịch sử, ca thi và
  file thực hành bằng dữ liệu trong gói (dùng khi chuyển máy/cài lại).
  Chương trình tự giữ bản sao lưu trạng thái hiện tại trong
  `server_data` (`exam_bank_before_restore_*.qlpmbk` và thư mục
  `exams_before_restore_*`) trước khi thay; kiểm tra xong thầy có thể xóa.
- Đang có ca chưa kết thúc thì khôi phục ca/thay toàn bộ bị từ chối để
  không mất bài học sinh đang làm; nhập thêm bộ đề từ gói chia sẻ vẫn
  làm được giữa ca.

Giới hạn: gói tối đa 36 MB nội dung. Bài thực hành đã thu quá lớn thì
chương trình báo rõ khi sao lưu; thầy xuất bảng điểm và lưu riêng thư
mục `server_data/exam_practical`, hoặc xóa ca cũ rồi sao lưu lại.
