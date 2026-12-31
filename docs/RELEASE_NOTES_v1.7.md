# QLPM-AI v1.7.0 — Ngân hàng đề đợt 4

## Điểm mới (chỉ máy giáo viên, máy học sinh không cần cập nhật)

- **Mức độ + nhãn cho bộ đề**: Nhận biết/Thông hiểu/Vận dụng/Vận dụng
  cao/Hỗn hợp và nhãn tự do; lưu ở file phụ `.meta`, không sửa định
  dạng file đề nên đề cũ và bản cũ vẫn đọc được bộ đề.
- **Tìm kiếm/lọc ngân hàng đề** không dấu theo tên/môn/khối/mức độ/
  nhãn/nội dung câu hỏi/phương án, lọc theo môn, khối, mức độ, nhãn,
  loại câu; câu khớp được liệt kê để đối chiếu.
- **Nhân bản đề** sang tên/môn/khối/mức độ/nhãn khác, giữ câu hỏi,
  nhóm, ảnh, đáp án, ghi nguồn gốc nhân bản. Đưa đề vào ô soạn (kèm
  hoặc không kèm đáp án) để sửa/bổ sung đáp án rồi lưu thành đề mới.
- **Chia sẻ bộ đề giữa các máy giáo viên** bằng gói `.qlpmde` có kiểm
  tra trước khi nhập (liệt kê đề, đánh dấu trùng, kiểm tra toàn vẹn).
  Gói kèm đáp án bắt buộc mật khẩu từ 8 ký tự và được mã hóa
  ChaCha20-Poly1305/PBKDF2-HMAC-SHA256; sai mật khẩu hoặc gói bị sửa
  đều bị từ chối. Gói không kèm đáp án gỡ đáp án thật, nhập thành bản
  nháp chưa phát thi được cho tới khi bổ sung đáp án.
- **Lịch sử sử dụng** từng bộ đề/ca thi/lớp, thống kê từng câu gộp
  nhiều ca, sống qua khởi động lại chương trình.
- **Cảnh báo chất lượng câu hỏi**: quá dễ, quá khó/khó, nhiều bài bỏ
  trống, dấu hiệu đáp án có thể sai (phương án sai được chọn nhiều hơn
  đáp án đúng, độ phân biệt âm), phương án nhiễu không ai chọn, đáp án
  đúng dài bất thường. Chỉ kết luận khi câu có từ 10 bài làm.
- **Sao lưu/khôi phục toàn bộ** `.qlpmbk`: ngân hàng đề + nhãn, lịch
  sử, ca thi, bảng điểm CSV/XLSX, file thực hành đã thu. Khôi phục
  nhập thêm hoặc thay thế toàn bộ; thay thế tự giữ bản sao lưu trạng
  thái hiện tại trong `server_data` trước khi thay; đang có ca chưa
  kết thúc thì khôi phục ca/thay toàn bộ bị từ chối.
- Đề nháp thiếu đáp án bị chặn ở bước phát đề với lí do rõ ràng.

## Tương thích

- Đề đợt 1 (QLPM-EXAM 1), đợt 2/3 (QLPM-EXAM 2) và ca thi cũ đọc/dùng
  tiếp như cũ. Máy học sinh v1.4.0–v1.6.x không cần cập nhật cho đợt 4.
- Gói `.qlpmde`/`.qlpmbk` chỉ nhập được bằng v1.7.0 trở lên.

## Giới hạn cần hiểu đúng

- Gói tối đa 36 MB nội dung; bài thực hành đã thu quá lớn sẽ được báo
  rõ khi sao lưu, không cắt cụt lặng lẽ.
- Quên mật khẩu gói thì không mở/khôi phục được; gửi mật khẩu qua kênh
  riêng, không gửi cùng file gói.
- Cảnh báo câu hỏi là gợi ý rà soát dựa trên số liệu lớp đã làm, không
  tự sửa đáp án và không thay giáo viên đánh giá nội dung.
- Chưa kiểm chứng trên Windows/máy thật: xuất/nhập gói qua hộp thoại
  tải file của WebView2, khôi phục thay thế trên dữ liệu thật. Chỉ thử
  theo Phần E của `docs/PHIEU_THU_KIEM_TRA_1_MAY.md` trước, sao lưu
  `server_data` trước khi khôi phục thay thế lần đầu.

## Sửa lỗi ưu tiên sau rà soát đợt 1–4 (chưa gộp main, chưa gắn tag)

- Câu ghép nối trên máy học sinh có ô chọn cột phải; chỉ còn một nút
  Nộp bài. Nộp trùng khi mất biên nhận được xác nhận lại, không kẹt
  niêm phong; gói bài lý thuyết chờ hàng đợi ghi thay vì bị rớt.
- Gói không kèm đáp án gỡ mọi đáp án còn sót (kể cả đề đánh dấu một
  phần), xáo trộn phương án/cột phải để không lộ thứ tự gốc; gói chia
  sẻ chứa lịch sử/bảng điểm XLSX bị từ chối. Sao lưu lớn nhập lại
  được (giới hạn giao diện/HTTP đồng bộ), file rỗng báo rõ; khôi phục
  thay thế chuẩn bị ở thư mục tạm, bản an toàn bắt buộc ghi thành
  công và lỗi giữa chừng hoàn nguyên dữ liệu cũ.
- Không cập nhật máy học sinh trong ca thi; cập nhật cả lớp đưa máy
  ngoại tuyến vào hàng chờ. Ép kết thúc mở khóa mọi máy khi kết nối
  lại; mở lại/tiếp tục ca lúc ngoại tuyến áp dụng khi máy nối lại;
  hủy chuyển máy không mở lại bài đã nộp từ trước.
- Điểm chấm tay tự luận bị xóa khi học sinh sửa câu đó; chấp nhận
  điểm tự động bị chặn khi có kiểm tra không kết luận được; thống kê
  và phiếu phúc khảo tách bài tự luận chờ chấm khỏi điểm 0.
- Nhập Word: số tự động, gạch chân đáp án, bảng đáp án cuối đề, ảnh
  theo quan hệ chuẩn hóa và chống zip-bomb. Danh sách lớp: tiêu đề
  không ở dòng đầu, cột mã/tên không lẫn, đúng trang tính đầu tiên.
  CSV bảng điểm chống công thức độc; giao diện giữ lựa chọn chuyển
  máy và nháp điểm/nhận xét qua các lần vẽ lại.
- Chưa kiểm chứng trên Windows/máy thật toàn bộ các sửa trên; chỉ thử
  một máy cô lập theo phiếu thử trước khi dùng cả phòng.


## v1.7.1 — Sửa lỗi còn lại sau rà soát đợt 1–4

- Khóa đặt tay trước ca thi không bị mở oan khi máy kết nối lại; trạng thái khóa được nhớ bền vững theo máy.
- Tự lưu bài ghi tăng dần theo từng học sinh, khôi phục đúng sau khởi động lại; lượt thu thực hành chưa trọn không ghi đè file cũ.
- Cập nhật máy học sinh bị dừng vì ca thi tự chạy lại khi ca kết thúc.
- Mã phương án gửi xuống học sinh là token mờ theo từng học sinh; đáp án gốc không còn suy ra từ mã.
- Đồng hồ đo lệch tại thời điểm nhận gói dò; nhập Word trích ảnh đầu trang/chân trang/hộp văn bản hoặc cảnh báo rõ.

## v1.7.2 — Sửa 4 mục trước khi gộp PR #3

- Cách ly đa phòng: ca thi gắn tên phòng, lease hoàn nguyên khóa
  theo (phòng, máy); chuyển phòng khi còn ca chưa kết thúc bị chặn.
  Máy phòng khác trùng mã không nhận nhầm đề/khóa/lease.
- Hết giờ không mất lệnh thu bài: luồng nền máy giáo viên tự phát
  lệnh thu kể cả khi đóng panel Kiểm tra hoặc một máy nộp đúng giây
  hết giờ, kèm cờ bền vững dự phòng.
- Chiếu màn hình/khóa màn hình tới máy đang thi lý thuyết bị chặn
  để không ghi vi phạm chuyển cửa sổ oan; kiosk thi có mở khóa khẩn
  cấp cục bộ Ctrl+Alt+Shift+U bằng mật khẩu giáo viên (bản băm đã
  lưu, giới hạn lần thử, ghi nhật ký, bài được niêm phong trước khi
  thoát).
- Dọn cảnh báo biên dịch MSVC và chú thích tài liệu lệch phiên bản.
- Chưa kiểm chứng trên Windows/máy thật; thử một máy cô lập trước
  khi gộp và dùng cả phòng.

## v1.7.3 — Sửa 4 điểm giao thoa chức năng

- Điều khiển HD không làm tụt chất lượng máy nguồn Chiếu bài bạn:
  máy chủ và giao diện đều né máy nguồn khi đổi chế độ truyền hình.
- Điểm danh và nhật ký hoạt động mặc định lọc phòng hiện tại, có
  bộ lọc Tất cả, cột Phòng và CSV theo đúng phạm vi đang xem.
- Chat với giáo viên trong giờ thi lý thuyết không ghi vi phạm oan;
  bong bóng hạ xuống dưới kiosk thi/chiếu khóa; điểm danh bỏ qua
  máy đang thi và báo số máy bị bỏ qua.
- Nhập gói sao lưu gắn phòng hiện tại cho ca thiếu phòng; ca phòng
  lạ cảnh báo và chờ giáo viên chọn, không tự đổi lặng lẽ.
- Chưa kiểm chứng trên Windows/máy thật; thử một máy cô lập trước
  khi gộp và dùng cả phòng.

## v1.7.4 — Sửa 2 lưu ý biên trước khi gộp

- Phiếu điểm danh mở sẵn (chưa nộp, đã nhập dở) khi giáo viên bật
  Chiếu khóa Chế độ 1 hoặc bắt đầu kiosk thi lý thuyết: phiếu ẩn
  xuống dưới màn hình chiếu/kiosk, giữ nguyên họ tên/lớp đã nhập,
  không còn nổi giữa màn hình và không giật focus khỏi hộp mật
  khẩu khẩn cấp Ctrl+Alt+Shift+U theo nhịp timer. Panel đang mở ẩn
  khi chiếu khóa (trong giờ thi chat vẫn hiện như cũ), bong bóng hạ
  như trước. Hết chiếu/thi phiếu và panel tự hiện lại, focus vào ô
  chưa nhập để nhập tiếp. Lệnh điểm danh gửi giữa chiếu khóa được
  xếp hàng và báo rõ sẽ hiện sau chiếu.
- Hạn chờ socket đồng bộ một nguồn chung (`qlpm_common::timeouts`)
  cho máy giáo viên, máy trạm và bộ cài: mở TCP 5 giây, tổng hạn
  bắt tay xác thực 30 giây (trước đây máy trạm chờ 10 giây, bộ cài
  kiểm tra 5 giây, ghép nối 10 giây trong khi máy giáo viên chờ 30
  giây), ghi socket 10 giây, phiên im lặng 30 giây. Hạn 30 giây
  tính tổng cả bắt tay và cắt cả đối tác gửi nhỏ giọt; quá hạn báo
  rõ giai đoạn chờ và mã ghép nối đã bị dùng hay chưa, không kết
  luận oan sai mã phòng khi máy giáo viên bận.
- Chưa kiểm chứng trên Windows/máy thật; thử một máy cô lập theo
  Phần G phiếu thử trước khi gộp PR #3 và gắn thẻ.

## v1.7.5 — Cài máy học sinh chỉ cần mã phòng

- Giao diện Cài máy HS, bộ cài và hướng dẫn đồng bộ quy tắc: chọn đúng
  tên phòng, nhập mã phòng 4 ký tự, để trống ô mã ghép nối là máy tự
  vào. Mã ghép nối 6 số chỉ còn là tùy chọn dự phòng, không bắt buộc.

- Cài máy học sinh v1.7.5: chọn tên phòng, nhập mã phòng 4 ký tự, để trống mã ghép nối.

## v1.7.6 — Sửa nút Kiểm tra không mở panel

- Nút **Kiểm tra** trên thanh trên mở được panel Kiểm tra trên phòng
  máy. Trước đây panel vừa mở đã bị trình xử lý nhấp chuột toàn cục
  đóng ngay trong cùng cú nhấp nên nút trông như không hoạt động.
- Chỉ sửa giao diện máy giáo viên; máy học sinh không cần cập nhật
  vì lỗi này, nhưng cập nhật đồng bộ vẫn được khuyến nghị khi thử.
