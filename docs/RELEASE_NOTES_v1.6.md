# QLPM-AI v1.6.0 — Thi thực hành hỗn hợp lý thuyết + thực hành

## Điểm mới

- Một ca thi gồm phần lý thuyết hiện có và phần thực hành trong cùng đồng hồ, cùng danh sách lớp, cùng lần nộp/thu bài.
- Giáo viên chọn điểm lý thuyết quy đổi, điểm thực hành, hướng dẫn, ứng dụng được phép (Word, Excel, PowerPoint, Scratch, LibreOffice Writer/Calc/Impress), khóa Internet, khóa USB lưu trữ, chặn ứng dụng ngoài danh sách và chu kỳ tự sao lưu.
- File dữ liệu ban đầu (tổng tối đa 8 MB) được gửi vào thư mục riêng `Desktop\ThiThucHanh_<Lớp>_<mã ca>` trên từng máy học sinh.
- Học sinh mở thư mục/ứng dụng được phép ngay từ panel thực hành trong cửa sổ làm bài; chuyển sang ứng dụng được phép không bị tính là vi phạm chuyển cửa sổ.
- Tự sao lưu toàn bộ thư mục ca thi về máy giáo viên theo chu kỳ; tự sao lưu không xóa file học sinh.
- Hết giờ, học sinh nộp hoặc giáo viên thu bài: thu cả lý thuyết và nhiều file/cả thư mục thực hành theo từng đoạn 1 MB.
- Quy chế hai pha: máy giáo viên lưu file, đọc lại kiểm chứng dung lượng và SHA-256, kiểm tra đủ file bắt buộc đúng tên rồi mới gửi lệnh xóa đúng các file đã kiểm chứng. Thiếu file, file rỗng/quá nhỏ, lỗi lưu, lệch SHA-256 hoặc file đã sửa sau thu thì giữ nguyên bản học sinh và báo rõ.
- Kiểm tra tự động gợi ý cho Word/Excel/PowerPoint/Scratch/LibreOffice/text: đủ file đúng tên, trang tính, giá trị ô, công thức, định dạng cơ bản, nội dung/tiêu đề/bảng/hình/danh sách, số slide, nội dung Scratch.
- Giáo viên chấm từng tiêu chí và nhập nhận xét; đó mới là điểm thực hành cuối. Chưa chấm đủ tiêu chí thì tổng là tạm tính và được ghi rõ chờ chấm.
- Cộng điểm lý thuyết quy đổi + thực hành; xuất CSV/XLSX có cột riêng; phiếu phúc khảo có file đã lưu, SHA-256, kiểm tra tự động, tiêu chí và trạng thái giữ/xóa bản học sinh.
- Khôi phục sự cố: kết nối lại/chuyển máy nhận lại đề, bài lý thuyết và bản sao lưu thực hành mới nhất trên máy giáo viên; chưa có bản sao lưu thì nhận lại file dữ liệu ban đầu. Mở lại bài giữ/khôi phục phần thực hành để sửa và nộp lại.

## Giới hạn cần hiểu đúng

- Không tuyên bố khóa hoặc chấm tuyệt đối. Khóa Internet/USB dùng cơ chế hiện có của QLPM-AI và phụ thuộc quyền/policy/firewall trên Windows thật.
- Chặn ứng dụng ngoài danh sách đóng ứng dụng có cửa sổ không thuộc danh sách, nhưng giữ tiến trình hệ thống/được bảo vệ, MayTram và Explorer shell thật để mở thư mục ca thi. Ứng dụng đổi tên giả Word/Excel/Scratch/LibreOffice ở Desktop/Downloads/Temp không được coi là bản cài đặt thật.
- Kiểm tra tự động đọc cấu trúc file Office/Scratch ở mức chắc chắn, không thay giáo viên đánh giá nội dung, trình bày hay cách làm. File hỏng, file đang bị ứng dụng khóa hoặc định dạng lạ có thể báo chưa đạt/lỗi để giáo viên xem lại.
- Máy học sinh tham gia ca hỗn hợp cần v1.6.0. Máy v1.5.0 vẫn thi lý thuyết đợt 1/2, nhưng bị chặn ở bước sẵn sàng nếu ca bật thực hành.

## Kiểm chứng

- Test tự động và build Windows được ghi trong báo cáo phát hành kèm artifact.
- Cần thử trên 1 máy Windows thật theo `docs/PHIEU_THU_KIEM_TRA_1_MAY.md` trước khi dùng cho cả lớp: mở ứng dụng được phép/ngoài danh sách, Internet/USB, tự sao lưu, mất mạng/khởi động lại, hết giờ thu, thiếu file không xóa, đủ file mới xóa, chấm tiêu chí và xuất Excel.

## v1.6.1 — Rà soát trước khi thử máy thật
- Không gửi tiêu chí/kiểm tra tự động (đáp án kỳ vọng) xuống máy học sinh.
- Autosave đến muộn sau khi đã thu/xóa không ghi đè bản đã thu; lượt thu chưa trọn hợp nhất theo từng file.
- Thu bằng lệnh giáo viên đặt trạng thái đã nộp, không tự sao lưu tiếp; mã lượt thu duy nhất, tuần tự hóa transfer.
- File khóa Office/LibreOffice ở mọi thư mục con chặn nộp/thu và không bị thu/xóa.
- Lệnh thực hành kiểm đúng ca; manifest trùng đường dẫn/loại thu sai bị từ chối; giới hạn lượt thu chưa hoàn tất.
- Ghi file phía giáo viên đồng bộ đĩa trước khi cho xóa bản học sinh.
- Máy nối lại sau khi nộp lý thuyết/hết giờ được phát lại thực hành và thu lại.
