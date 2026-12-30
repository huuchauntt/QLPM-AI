# QLPM-AI v1.3.1 — Ghi chú phát hành

## Bản sửa bảo mật chữ ký gói cập nhật (v1.3.1)
- **Không dùng bản v1.3.0 để tự cập nhật nữa.** Bản đầu tiên ký gói bằng HMAC khóa phòng; học sinh đọc được khóa phòng trên máy của mình và ghi được thư mục chờ cập nhật nên tự ký được `MayTram.exe` giả cho bộ cập nhật quyền hệ thống cài — leo quyền SYSTEM.
- Từ v1.3.1, máy giáo viên tự sinh một cặp khóa Ed25519 một lần. **Khóa riêng chỉ nằm trong `server_data\update_signing_key.conf` trên máy giáo viên**, không gửi qua mạng, không ghi nhật ký. Khóa công khai được gửi kèm dữ liệu ghép nối niêm phong và **bộ cài quyền quản trị ghim** vào `update_public_key.conf` ở thư mục cài đặt máy học sinh (học sinh chỉ đọc, không sửa/xóa được).
- Agent khi nhận gói và bộ cập nhật SYSTEM khi áp dụng đều kiểm tra: chữ ký Ed25519 bằng khóa đã ghim trên phiên bản + dung lượng + SHA-256 + tên file `MayTram.exe`, SHA-256 khớp dữ liệu thật, phiên bản mới hơn bản đã cài, cấu trúc PE hợp lệ. Chữ ký khóa phòng kiểu cũ, gói ký bằng khóa khác, gói sửa 1 byte, hạ cấp và máy chưa ghim khóa đều bị từ chối rõ ràng.
- **Lần cài thủ công cuối để ghim khóa:** cập nhật máy giáo viên lên v1.3.1 trước, mở chương trình giáo viên, rồi cài v1.3.1 thủ công một lần trên từng máy học sinh bằng bộ cài như bình thường (chọn đúng phòng, nhập mã phòng 4 ký tự; hoặc mã ghép nối 6 số). Máy còn v1.3.0/bản cũ được báo rõ trong bảng **Cài đặt > Cập nhật máy HS** là cần cài thủ công ghim khóa, không tự cập nhật được.
- Cài thủ công bằng mật khẩu khi máy giáo viên đang mở cũng tự nhận khóa công khai để ghim; cài khi chưa liên lạc được máy giáo viên thì máy vẫn học bình thường nhưng cập nhật tự động bị từ chối cho tới lần cài lại ghim được khóa (nhật ký cài đặt ghi cảnh báo này).
- **Sao lưu hồ sơ máy giáo viên:** sao lưu cả thư mục `server_data` (gồm `update_signing_key.conf`). Mất khóa riêng (mất `server_data`, đổi máy giáo viên không mang theo `server_data`) thì máy giáo viên sinh khóa mới và **từng máy học sinh phải cài thủ công một lần để ghim lại khóa công khai mới**. Không gửi file khóa riêng cho máy học sinh, không dán vào chat/ảnh chụp.
- Bảng cập nhật trên máy giáo viên hiện dấu vân tay khóa công khai (8 ký tự) và nhật ký cài đặt trên máy học sinh ghi cùng dấu vân tay khi ghim khóa, để thầy đối chiếu hai phía đang cùng một khóa.

## Cập nhật máy học sinh từ máy giáo viên
- Thầy chỉ cập nhật gói mới trên máy giáo viên, vào **Cài đặt > Cập nhật máy HS** để phát bản mới xuống một máy, nhóm máy đã chọn hoặc cả phòng; không đi từng máy cài lại.
- Phát theo đợt 5 máy trong LAN, gói chia đoạn, kiểm SHA-256 và chữ ký Ed25519 khóa đã ghim, chống hạ cấp; giữ nguyên cấu hình, số máy, khóa thiết bị, khóa ghim và mật khẩu gỡ cài đặt.
- Chọn áp dụng ngay, sau giờ học (hẹn phút) hoặc khi máy khởi động lại; tạm dừng/tiếp tục/hủy/thử lại máy lỗi; máy ngoại tuyến tự cập nhật khi kết nối lại.
- Chặn cập nhật khi đang trình chiếu/thu bài/kiểm tra/điểm danh; đang cập nhật không bắt đầu chiếu/thu bài.
- Bộ cập nhật quyền hệ thống được bộ cài đăng ký một lần; bản mới không kết nối khỏe trong 4 phút tự quay về bản cũ.

## Lưu ý
- Giữ `MayTram.exe` nằm cạnh `QLPM_AI_Server.exe` trong thư mục gói máy giáo viên.
- Thử một máy cô lập trước, rồi 5–10 máy, sau đó cả phòng 30–40 máy. Phiếu thử: `docs/PHIEU_THU_CAP_NHAT_MAY_HS.md`.
- Gói chưa ký số Windows của nhà phát hành; chữ ký Ed25519 ở đây chứng minh gói do đúng máy giáo viên đã ghim khóa phát hành trong phòng học LAN, không thay chữ ký số Windows.
