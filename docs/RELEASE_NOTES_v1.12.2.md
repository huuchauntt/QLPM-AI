# QLPM-AI v1.12.2

Hoàn thiện mục 11 và 12 của báo cáo rà soát v1.12.0. Phiếu chấm Excel ghi rõ quy tắc cột Điểm chấm: để trống giữ nguyên điểm/nhận xét cũ, nhập số đặt điểm mới, nhập `-` xóa điểm đã chấm để mục trở lại chờ chấm. Bảng xem trước đối chiếu đếm riêng mục đặt điểm/xóa điểm/giữ nguyên, hiện hành động từng dòng; phiếu có xóa điểm chỉ tổng hợp sau khi giáo viên tích xác nhận riêng, máy chủ cũng chặn nếu chưa xác nhận. Lịch sử cũ/mới và xóa điểm được giữ trong nhật ký bài làm. Bộ đọc Excel lọc thẻ phiên âm `<rPh>` trong chuỗi dùng chung và chuỗi nội tuyến để không làm sai mã học sinh hay chuỗi kiểm tra.

Tab Chấm bài có nút **Tải / xem file này** cạnh từng file thực hành đã thu của từng học sinh. Máy chủ chỉ tra đúng học sinh và đúng đường dẫn tương đối đã ghi trong ca, chặn đường dẫn thoát thư mục dữ liệu, kiểm chứng dung lượng/SHA-256 trước khi tải và không hiện đường dẫn nội bộ trên giao diện.

Chưa kiểm chứng trên Windows/máy thật: sửa/lưu phiếu bằng Microsoft Excel thật, xác nhận xóa điểm trên màn hình thật, mở file thực hành tải lẻ và thu bài cả phòng. Thử 1 máy cô lập theo Phần N phiếu thử, rồi 5–10 máy, rồi cả phòng không lấy điểm thật trước khi gộp/gắn thẻ.
