# QLPM-AI v1.12.9

Đợt sửa tiếp các điểm rà soát Demo còn sót (chỉ máy giáo viên; máy học sinh không đổi giao thức, vẫn nên cập nhật cùng bản khi thử):

- **Mất kết nối không còn giữ dữ liệu thật dưới nhãn Demo**: đang Live mà Server LAN mất liên lạc, giao diện ẩn lưới/panel dữ liệu thật gần nhất, nạp phòng Demo 40 máy mẫu, ghi nhật ký mất kết nối và tự kết nối lại mỗi 3 giây; kết nối lại thành công thì khôi phục Live và tải lại mọi panel.
- **Phiên thật ở nền được cảnh báo rõ**: vào Demo khi Trình chiếu hoặc Kết nối Điện thoại LAN thật đang chạy, dòng chi tiết và nhật ký ghi rõ phiên thật vẫn chạy ở nền, quay lại Live để dừng/tắt; không còn trông như phiên thật đã tắt.
- **Ô nhạy cảm và drawer điện thoại an toàn hơn**: vào Demo tự xóa và khóa ô tên/mã phòng, mật khẩu giáo viên; drawer điện thoại chỉ hiện hai phòng mẫu bị khóa, phạm vi ghi rõ Demo · dữ liệu giả, không lộ tên phòng thật.
- **Nút Demo không còn chết im lặng**: nút nhanh Khóa máy này/Mở khóa/Hạ tay trong Điều khiển HD cập nhật máy mẫu tại chỗ; Làm mới ảnh, Gửi Esc, chuột/phím/văn bản hiện phản hồi mô phỏng. Khởi động lại máy mẫu tự trực tuyến lại sau khoảng 3 giây. Che màn Demo đặt cùng trạng thái cho cả phạm vi như Live.
- **Panel mẫu giữ thay đổi trong phiên xem**: sửa điểm danh Demo cập nhật thẻ máy và không mất khi làm mới; nhật ký tiết mẫu đủ loại mở/tắt app, tab, khóa, điểm danh, thu bài, kết nối, Internet/USB, quy tắc. Lịch Demo giữ xếp/xóa khi chuyển tuần/làm mới trong phiên xem. Thẻ máy Demo có nhãn Demo nhỏ; thêm máy mẫu có MAC/IP mẫu, mã không trùng và khóa mặc định đúng phòng thật.
- Đồng bộ README, hướng dẫn cài đặt/sử dụng, giới thiệu chức năng, Thi trong 7 bước, kiểm tra lý thuyết/thực hành, ngân hàng đề, phiếu thử cập nhật và phiếu thử 1 máy (Phần T bổ sung T10–T14), phiên bản code/giao diện nhúng/bộ cài MSI/tên gói v1.12.9. Ghi chú phát hành cũ giữ nguyên làm lịch sử; gói phát hành chỉ kèm ghi chú của bản hiện tại và không kèm thư mục giao diện rời.

Gói tải của bản này: `QLPM-AI-v1.12.9-windows-x64` (Chrome chặn file chưa ký số thì tải bằng Microsoft Edge rồi chọn **Keep**). Giải nén vào thư mục mới, sao lưu `server_data` cũ trước khi mở bản mới, tiêu đề hiện v1.12.9 là đúng bản. Chưa kiểm chứng trên Windows/màn hình thật 1366×768: thử Phần T (đặc biệt T10–T14) trên máy giáo viên và Phần P/Q/R/S trên một máy cô lập trước khi dùng cả phòng, chưa dùng lấy điểm thật.
