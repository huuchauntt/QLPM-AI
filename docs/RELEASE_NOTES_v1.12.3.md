# QLPM-AI v1.12.3

- Bảng quy tắc máy chủ theo trạng thái ca thi chặn lệnh nguy hiểm tới máy đang thi: tắt/khởi động máy, Dọn Desktop, tắt ứng dụng, mở Internet/USB lệch trạng thái ca, điều khiển từ xa, gửi/thu bài thường, chiếu, khóa màn hình và điểm danh. Lệnh cả phòng tự bỏ qua máy thuộc ca và báo rõ số máy bị bỏ qua.
- Dải trạng thái ca luôn hiện ngoài panel Kiểm tra; lệnh cấm bị khóa khi chọn riêng máy thi và làm mờ kèm giải thích khi gửi cả phòng. Cập nhật máy học sinh bị chặn hiện lớp/phòng/trạng thái/số bài chưa thu và nút mở đúng ca.
- Công cụ hệ thống máy giáo viên (`netsh`, `cmd`, PowerShell, Explorer, `ipconfig`) được neo tuyệt đối dưới `%SystemRoot%`, thư mục làm việc System32, không tìm theo PATH/thư mục hiện tại.
- Thanh công cụ gọn thành Giám sát, Khóa/Chặn, Gửi/Thu, Kiểm tra, Máy; bỏ trùng Khóa, tách rõ Điều khiển HD, đưa Cập nhật máy HS cạnh Cài máy HS.
- Hướng dẫn cài đặt đồng bộ mã phòng 4 ký tự và phiên bản hiện tại; secret dài chỉ là đường tương thích cũ.
- Sửa nút tải lẻ file thực hành và các handler inline khác khi tên file/mã dữ liệu chứa dấu nháy đơn: tham số được mã hóa thêm dấu nháy đơn trước khi nội suy, khoảng trắng và Unicode vẫn khôi phục đúng khi bấm.

Chưa kiểm chứng trên Windows/máy thật: lệnh nguy hiểm trong ca thi thật, dải ca/làm mờ lệnh, mở đúng ca phòng khác, file giả tên công cụ hệ thống cạnh chương trình, cập nhật trọn vòng và cả phòng 30–40 máy. Thử một máy cô lập, rồi 5–10 máy, rồi cả phòng không lấy điểm thật trước khi gộp/gắn thẻ.
