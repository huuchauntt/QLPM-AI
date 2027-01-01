# Thi thực hành hỗn hợp lý thuyết + thực hành (QLPM-AI v1.12.10)

## 1. Chuẩn bị

1. Cập nhật cả máy giáo viên và máy học sinh lên v1.12.10. Tiêu đề máy giáo viên hiện **QLPM-AI v1.12.10**.
2. Soạn/lưu bộ đề lý thuyết như trước.
3. Trong panel **Kiểm tra**, tab **Ca thi**, mục **Thi thực hành hỗn hợp**, bật phần thực hành.
4. Nhập điểm lý thuyết quy đổi và điểm thực hành. Ví dụ 5 + 5.
5. Chọn ứng dụng học sinh được mở. Chỉ chọn ứng dụng thật sự cần cho đề.
6. Chọn khóa Internet, khóa USB lưu trữ, đóng ứng dụng ngoài danh sách và chu kỳ tự sao lưu.
7. Chọn file dữ liệu ban đầu nếu có. Tổng tối đa 8 MB. File được gửi vào thư mục riêng của ca thi, không gửi vào NopBai.
8. Nhập hướng dẫn thực hành, file bài làm bắt buộc đúng tên, tiêu chí chấm và kiểm tra tự động gợi ý.
9. Bấm **Kiểm tra sẵn sàng**. Máy học sinh chưa hỗ trợ thi thực hành, máy ngoại tuyến hoặc cấu hình sai sẽ báo ✗ và không phát ca hỗn hợp.
10. Bấm **Phát đề**.

## 2. Học sinh làm bài

- Cửa sổ làm bài có panel **Phần thực hành**: hướng dẫn, thư mục `Desktop\ThiThucHanh_<Lớp>_<mã ca>`, file dữ liệu, file bắt buộc, điểm và nút mở thư mục/ứng dụng được phép.
- Học sinh thu nhỏ cửa sổ lý thuyết hoặc bấm mở ứng dụng được phép để làm thực hành. Chuyển sang ứng dụng được phép không tính vi phạm chuyển cửa sổ.
- Ứng dụng ngoài danh sách có cửa sổ sẽ bị đóng và ghi vi phạm để giáo viên xử lí. Explorer shell được giữ để mở thư mục; tiến trình hệ thống/được bảo vệ và MayTram không bị đóng.
- File đang làm được tự sao lưu về máy giáo viên theo chu kỳ. Tự sao lưu không xóa file học sinh.
- Học sinh lưu đúng tên file bắt buộc trong thư mục ca thi. Có thể có thêm file phụ; khi thu, cả thư mục được gửi về.

## 3. Nộp, thu và xóa hai pha

- Học sinh bấm **Nộp bài** một lần cho cả lý thuyết và thực hành.
- Giáo viên bấm **Thu bài/Thu cả lớp**, hoặc hết giờ: hệ thống thu cả hai phần.
- Máy giáo viên lưu file thực hành vào thư mục dữ liệu riêng của ca/học sinh, đọc lại kiểm chứng dung lượng và SHA-256, kiểm tra đủ file bắt buộc đúng tên và không rỗng/quá nhỏ.
- Chỉ khi mọi kiểm chứng đạt, máy giáo viên mới gửi lệnh xóa đúng các file đã thu trên máy học sinh. Trước khi xóa, máy học sinh kiểm lại dung lượng và SHA-256; file đã sửa sau thu được giữ lại.
- Thiếu file, lỗi đọc/ghi, lệch SHA-256 hoặc chưa nhận đủ đoạn: không xóa bản học sinh, trạng thái báo **Chưa đủ file — giữ bản học sinh** hoặc lỗi kèm lí do.

## 4. Kiểm tra tự động và chấm tiêu chí

Kiểm tra tự động chỉ kiểm tra yêu cầu chắc chắn và cho điểm gợi ý:

- File: đủ file đúng tên, dung lượng tối thiểu, nội dung text.
- Excel/LibreOffice Calc: trang tính, giá trị ô, công thức chứa chuỗi, định dạng số cơ bản.
- Word/LibreOffice Writer: nội dung, tiêu đề, số bảng, số hình, số danh sách.
- PowerPoint/LibreOffice Impress: số slide, nội dung slide.
- Scratch `.sb3`: nội dung trong `project.json`.

Ở mục **6A · Chấm thực hành theo tiêu chí**, giáo viên xem file đã lưu, thiếu file, từng kiểm tra tự động, điểm gợi ý, rồi nhập điểm và nhận xét từng tiêu chí. Điểm giáo viên nhập mới là điểm thực hành cuối. Nút **Chấp nhận điểm tự động cho tiêu chí chưa chấm** chỉ điền gợi ý vào tiêu chí chưa chấm; thầy vẫn sửa được.

Chưa chấm đủ tiêu chí thì tổng là **tạm tính**: tiêu chí đã chấm dùng điểm giáo viên, tiêu chí chưa chấm dùng điểm tự động gợi ý. Bảng lớp, mục chấm và file xuất đều ghi rõ chờ chấm.

## 5. Cộng điểm và xuất điểm

- Điểm lý thuyết gốc được quy đổi theo điểm lý thuyết đã chọn.
- Điểm thực hành cuối bằng tổng điểm tiêu chí giáo viên đã chấm.
- Tổng ca bằng lý thuyết quy đổi + thực hành, thang 10 tính theo tổng điểm tối đa của ca.
- Xuất Excel/CSV có cột lý thuyết quy đổi, thực hành tự động gợi ý, thực hành giáo viên chấm, thực hành tính vào tổng, trạng thái thực hành và ghi chú thiếu file/chờ chấm.
- Phiếu phúc khảo có phần thực hành: thư mục, trạng thái, file đã lưu, SHA-256, thiếu file, kiểm tra tự động, tiêu chí và nhận xét.

## 6. Khôi phục sự cố

- Mất mạng/kết nối lại: máy học sinh nhận lại đề, bài lý thuyết đã lưu, cấu hình thực hành và file dữ liệu/bản sao lưu mới nhất. File đang làm khác bản khôi phục không bị ghi đè lặng lẽ.
- Chuyển máy: máy mới nhận đề đã đảo, bài lý thuyết và bản sao lưu thực hành mới nhất trên máy giáo viên; chưa có bản sao lưu thì nhận file dữ liệu ban đầu. Máy cũ được thu/kết thúc phần thực hành.
- Mở lại bài: học sinh sửa cả lý thuyết và thực hành rồi nộp lại. Nếu bản học sinh đã xóa sau thu đủ, bản đã lưu trên máy giáo viên được khôi phục xuống.
- Tạm dừng/tiếp tục: đồng hồ lý thuyết đóng băng; tự sao lưu và chặn ứng dụng thực hành tạm dừng/tiếp tục theo ca.
- Máy giáo viên tắt/mở lại: cấu hình ca, file đã lưu, trạng thái thực hành và điểm tiêu chí được khôi phục; file đã lưu mất/hỏng thì báo lỗi và không tự xóa bản học sinh.

## 7. Giới hạn

- Không tuyên bố khóa/chấm tuyệt đối. Khóa Internet/USB phụ thuộc Windows, quyền tài khoản, firewall/policy và cần thử trên máy thật.
- Chặn ứng dụng ngoài danh sách không đóng tiến trình hệ thống/được bảo vệ, MayTram, Explorer shell và ứng dụng không có cửa sổ. Đây là lựa chọn an toàn để không làm hỏng Windows/phiên đăng nhập.
- Kiểm tra tự động không đánh giá chất lượng nội dung/trình bày. Giáo viên quyết định điểm cuối theo tiêu chí.
- File dữ liệu ban đầu tối đa 8 MB; bài thực hành thu về tối đa 64 MB/file và 128 MB/học sinh/ca.


## An toàn thu bài và chuyển máy

- Bấm kết thúc ca khi còn bài chưa thu đủ: ca ở trạng thái **Đang thu và kiểm chứng bài**, máy học sinh vẫn giữ khóa. Chỉ máy đã niêm phong lý thuyết và thực hành kiểm chứng đủ mới được mở khóa. Ép kết thúc dành cho máy hỏng/mất kết nối; bản chưa thu vẫn nằm trên máy học sinh.
- Tạm dừng đóng băng ứng dụng thực hành đang mở; tiếp tục ca sẽ chạy tiếp đúng ứng dụng đó. Không tắt máy/đóng ứng dụng trong lúc tạm dừng nếu chưa lưu bài.
- Mở lại bài xóa điểm chấm tay cũ. Điểm tự động chỉ chấp nhận khi đã thu đủ file bắt buộc và file đã lưu còn khớp kiểm chứng.
- Chuyển máy thu/kiểm chứng máy cũ trước rồi mới chốt sang máy đích. Nếu chưa thu đủ, hệ thống hủy chuyển và mở lại máy cũ; chuyển cưỡng bức có thể mất phần sửa sau lần tự sao lưu cuối.

- Kiểm tra tự động có ba trạng thái **Đạt / Chưa đạt / Không kết luận được**. File quá lớn để nạp kiểm tra chắc chắn (trên 32 MB) hoặc file không đọc chắc chắn được là *không kết luận được*: hàng đợi chấm và phiếu phúc khảo hiện riêng kèm số mục cần giáo viên mở file chấm tay, không coi là chưa đạt.
- Cảnh báo ứng dụng còn mở/file khóa hiện cho giáo viên cả khi lượt tự sao lưu/thu bài trọn vẹn, tách khỏi lỗi thu bài và không làm lượt thu thành chưa trọn. Hộp xác nhận **Nộp bài** nhắc học sinh lưu file và đóng Word/Excel/PowerPoint/LibreOffice trước khi nộp.
- Thu bài thường từ `Desktop\NopBai` cũng không thu/xóa file khóa `~$...`/`.~lock...#`; file chính còn file khóa đi kèm được giữ lại trên máy học sinh kèm cảnh báo, đóng ứng dụng rồi thu/xóa lại mới xử lí tiếp.
- **Clear Desktop** luôn giữ nguyên thư mục `Desktop\ThiThucHanh_<Lớp>_<mã ca>` và mọi thư mục bắt đầu bằng `ThiThucHanh_`, kể cả sau khi ca đã kết thúc mà bài chưa thu đủ; chỉ khi giáo viên tự xóa/tự dời thư mục đó bài mới rời khỏi Desktop.
