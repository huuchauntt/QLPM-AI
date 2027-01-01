# QLPM-AI v1.12.6

Đợt giao diện màn hình giáo viên 1366×768 (chỉ máy giáo viên; máy học sinh không đổi giao thức, vẫn nên cập nhật cùng bản khi thử):

- Hàng trên gọn: chỉ giữ tên **QLPM-AI**, phòng, trạng thái kết nối/tường lửa, **Kết nối/Giơ tay/Cảnh báo** và **Cài đặt** — tên phần mềm không còn bị che thành "QLP". **Cài máy HS**, **Cập nhật máy HS**, **Hồ sơ phòng** chuyển vào đầu menu **Máy**; **Kết nối Điện thoại**, **Chế độ đơn giản**, **Cỡ chữ lớn** chuyển vào **Cài đặt**.
- **Vừa cả phòng** là mặc định: tự chọn số cột theo số máy, số dãy và chiều cao màn hình để 32–40 máy hiện trọn một khung hình không cuộn ở 1366×768 (Demo đo thật: 12 máy 6 cột, 32 máy 8 cột, 40 máy 10 cột, không cuộn). Kéo thanh trượt/nhập số cột hoặc bấm **40 máy (4×10)** là chỉnh tay; bấm **Vừa cả phòng** để tự động lại; đổi kích thước cửa sổ tự tính lại. Lựa chọn được ghi nhớ.
- Nhãn trạng thái bằng chữ trên thẻ khi bất thường: **Giơ tay/Đang khóa/Đang che màn** cam, **Vi phạm** đỏ (kèm số lần), **Mất kết nối** xám, kèm viền màu cùng loại; máy bình thường không thêm chữ. Chú thích màu ở thanh dưới.
- Số lượng viết rõ: **Kết nối 11/12 máy**, **Đang hiện 32/32 máy**, **Đang chọn 3 máy** / **Cả phòng · n máy trực tuyến**. Lọc **Giơ tay/Cảnh báo** hiện nút sáng, dòng "Đang lọc …: hiện x/y máy" và nút **Bỏ lọc**.
- Chọn máy hiện thanh lệnh **Đang chọn n máy** kèm **Khóa**, **Trình chiếu**, **Gửi/Thu**, **Kiểm tra**, **Bỏ chọn**. Nhấp chọn/hủy, kéo khoanh chọn và Ctrl+A giữ nguyên.
- **Chế độ đơn giản** cho giáo viên mới: chỉ hiện Khóa/Chặn, Gửi/Thu, Kiểm tra, Trình chiếu (**Cài đặt > Hiện đầy đủ** để quay lại). **Cỡ chữ lớn** cho máy chiếu: chữ/nút/số máy to hơn, lưới tự giảm cột không tràn. Cả hai được ghi nhớ.
- Một màu xanh chủ đạo: thông tin nền xanh nhạt không viền nút, lệnh thường trắng viền xanh, lệnh chính (Kiểm tra, Trình chiếu) xanh đậm chữ trắng; cam chỉ giơ tay/khóa/cảnh báo, đỏ chỉ vi phạm/đang chiếu/lệnh nguy hiểm.
- Đồng bộ README, hướng dẫn cài đặt/sử dụng, giới thiệu chức năng, Thi trong 7 bước, phiếu thử cập nhật và phiếu thử 1 máy (thêm **Phần R**), phiên bản code/giao diện nhúng/bộ cài/tên gói v1.12.6. Không xóa file lịch sử nào khỏi kho; ghi chú phát hành cũ giữ nguyên làm lịch sử. Phần dọn gói phát hành bằng workflow vẫn chờ thầy sửa hai dòng trên GitHub như hướng dẫn trước, nên gói tải vẫn có thể còn thư mục giao diện rời và ghi chú phát hành cũ.

Gói tải của bản này: `QLPM-AI-v1.12.6-windows-x64` (Chrome chặn file chưa ký số thì tải bằng Microsoft Edge rồi chọn Keep). Giải nén vào thư mục mới, sao lưu `server_data` cũ trước khi mở bản mới, tiêu đề hiện v1.12.6 là đúng bản. Chưa kiểm chứng trên Windows/màn hình thật 1366×768: thử Phần R trên một máy cô lập trước khi dùng cả phòng.
