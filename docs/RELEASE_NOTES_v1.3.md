# QLPM-AI v1.3.0 — Ghi chú phát hành

## Cập nhật máy học sinh từ máy giáo viên
- Thầy chỉ cập nhật gói mới trên máy giáo viên, vào **Cài đặt > Cập nhật máy HS** để phát bản mới xuống một máy, nhóm máy đã chọn hoặc cả phòng; không đi từng máy cài lại.
- Phát theo đợt 5 máy trong LAN, gói chia đoạn, kiểm SHA-256 và chữ ký khóa phòng, chống hạ cấp; giữ nguyên cấu hình, số máy, khóa thiết bị và mật khẩu gỡ cài đặt.
- Chọn áp dụng ngay, sau giờ học (hẹn phút) hoặc khi máy khởi động lại; tạm dừng/tiếp tục/hủy/thử lại máy lỗi; máy ngoại tuyến tự cập nhật khi kết nối lại.
- Chặn cập nhật khi đang trình chiếu/thu bài/kiểm tra/điểm danh; đang cập nhật không bắt đầu chiếu/thu bài.
- Bộ cập nhật quyền hệ thống được bộ cài đăng ký một lần; bản mới không kết nối khỏe trong 4 phút tự quay về bản cũ.

## Lưu ý
- Máy học sinh cần cài thủ công bản v1.3.0 **một lần cuối** để có bộ tự cập nhật; máy bản cũ được báo rõ trong bảng cập nhật.
- Giữ `MayTram.exe` nằm cạnh `QLPM_AI_Server.exe` trong thư mục gói máy giáo viên.
- Thử một máy cô lập trước, rồi 5–10 máy, sau đó cả phòng 30–40 máy. Phiếu thử: `docs/PHIEU_THU_CAP_NHAT_MAY_HS.md`.
- Gói chưa ký số Windows; xác thực dựa trên phiên đã xác thực + chữ ký khóa phòng.
