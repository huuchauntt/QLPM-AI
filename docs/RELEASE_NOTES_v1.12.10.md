# QLPM-AI v1.12.10

Ba sửa lần lượt, mỗi việc một commit:

- **Dọn Desktop không sập với tên tiếng Việt:** `is_practical_exam_folder_name` không còn cắt tên theo byte (tên như `Đề thi học kì.docx`, `Bảng điểm lớp.xlsx` từng làm chương trình máy học sinh sập), chuyển sang so khớp lát byte an toàn không phân biệt hoa/thường; thư mục `ThiThucHanh_7A_x` và `thithuchanh_7a` vẫn luôn được giữ nguyên. Rà thêm chỗ cắt chuỗi tương tự ở mã ghép nối. Thêm kiểm thử tên tiếng Việt.
- **Mất kết nối khi đang Live không tự sang Demo:** giữ nguyên lưới máy thật gần nhất, làm mờ, hiện băng đỏ “Mất kết nối, dữ liệu lúc HH:MM”, khóa các nút lệnh, tự kết nối lại mỗi 3 giây; nối lại thành công tự gỡ băng đỏ và mở khóa nút lệnh. Demo chỉ mở khi giáo viên tự bấm **Xem thử Demo** trên băng cảnh báo, và server quay lại cũng không tự kéo ra khỏi Demo đã tự chọn. Thêm kiểm thử giao diện mất kết nối.
- **Ô máy gọn:** bỏ nhãn Demo trên từng ô (chỉ giữ ở đầu trang), mỗi ô tối đa 2 biểu tượng trạng thái thường trực theo ưu tiên vi phạm/giơ tay/khóa, phần còn lại hiện khi rê chuột, đưa tiêu điểm vào ô hoặc chọn máy; chữ trạng thái và nhãn ứng dụng không chồng nhau; phòng 32 máy **Vừa cả phòng** xếp 8×4 ở 1366×768.

- Đồng bộ README, hướng dẫn cài đặt/sử dụng, giới thiệu chức năng, Thi trong 7 bước, kiểm tra lý thuyết/thực hành, ngân hàng đề, phiếu thử cập nhật và phiếu thử 1 máy (thêm Phần U), phiên bản code/giao diện nhúng/bộ cài MSI/tên gói v1.12.10. Ghi chú phát hành cũ giữ nguyên làm lịch sử; gói phát hành chỉ kèm ghi chú của bản hiện tại và không kèm thư mục giao diện rời.

Gói tải của bản này: `QLPM-AI-v1.12.10-windows-x64` (Chrome chặn file chưa ký số thì tải bằng Microsoft Edge rồi chọn **Keep**). Giải nén vào thư mục mới, sao lưu `server_data` cũ trước khi mở bản mới, tiêu đề hiện v1.12.10 là đúng bản. Chưa kiểm chứng trên Windows/màn hình thật: thử Phần U trên một máy cô lập (Dọn Desktop tên tiếng Việt, ngắt/mở lại Server LAN, ô máy và lưới 32 máy 8×4) trước khi dùng cả phòng, chưa dùng lấy điểm thật.
