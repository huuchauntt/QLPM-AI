# Phiếu thử cập nhật máy học sinh từ máy giáo viên (QLPM-AI v1.12.10, chữ ký Ed25519)

Thử trên 1 máy học sinh cô lập trước. Che mã phòng/mật khẩu khi chụp ảnh. Không chụp/gửi file `server_data\update_signing_key.conf` của máy giáo viên.

Chuẩn bị: cập nhật máy giáo viên lên v1.12.10 trước, mở chương trình giáo viên, sao lưu thư mục `server_data` cạnh chương trình giáo viên. Bảng **Cập nhật máy HS** (menu **Máy > Cập nhật máy HS**, ngay dưới **Cài máy HS**) hiện dòng gói sẵn sàng kèm dấu vân tay khóa công khai 8 ký tự — ghi lại dấu vân tay này để đối chiếu ở mục 1.

| # | Việc thử | Đạt khi | Kết quả |
|---|---|---|---|
| 1 | Cài thủ công v1.12.10 lên máy HS (chọn đúng phòng, mã phòng 4 ký tự, máy GV đang mở), kết nối máy GV | Máy hiện trong lưới, bảng Cập nhật máy HS hiện phiên bản 1.12.10; nhật ký cài đặt trên máy HS ghi đã ghim khóa với dấu vân tay khớp dấu vân tay trên máy GV | ☐ |
| 2 | Trên máy HS, đăng nhập tài khoản học sinh thường, thử sửa/xóa `C:\ProgramData\QLPM-AI\update_public_key.conf` | Windows từ chối sửa/xóa (chỉ đọc); file vẫn nguyên | ☐ |
| 3 | Máy HS còn bản v1.3.0 hoặc cũ hơn: chọn máy đó trong bảng Cập nhật máy HS, bấm Bắt đầu cập nhật | Máy đó báo rõ cần cài thủ công một lần cuối để ghim khóa, không tải gói, không rớt kết nối | ☐ |
| 4 | Khi có bản mới hơn bản máy HS trên máy GV: chọn đúng 1 máy đã ghim khóa, Cập nhật máy HS > Ngay khi tải xong | Tiến độ chạy, trạng thái Đã tải/chờ áp dụng rồi Xong sau khi máy kết nối lại | ☐ |
| 5 | Kiểm tra sau cập nhật | Số máy, tên phòng giữ nguyên; khóa/mở, chiếu thử, thu bài chạy được | ☐ |
| 6 | Cài lại, hẹn Sau giờ học 1 phút (bản mới hơn) | Chưa áp dụng ngay; sau hẹn máy tự cập nhật và kết nối lại | ☐ |
| 7 | Tắt máy HS, bắt đầu cập nhật cả phòng, bật lại máy | Máy tự cập nhật khi kết nối lại, không nhập mã phòng | ☐ |
| 8 | Đang chiếu màn hình, thử bắt đầu cập nhật | Bị chặn, báo đang trình chiếu | ☐ |
| 9 | Tạm dừng rồi Tiếp tục; Hủy đợt | Trạng thái đổi đúng, máy không hỏng kết nối | ☐ |
| 10 | Gỡ cài đặt bằng mật khẩu giáo viên | Gỡ được bằng mật khẩu hiện tại của máy | ☐ |
| 11 | Thử 5–10 máy | Cả đợt xong, máy lỗi hiện rõ để Thử lại | ☐ |

Lưu ý khi thử: máy GV và máy HS cùng phiên bản thì bảng cập nhật báo máy đã ở phiên bản đích, không phát gói — mục 4, 6, 7 chỉ thử trọn được khi máy GV có bản mới hơn máy HS. Gói giả ký bằng khóa khác/khóa phòng, gói sửa 1 byte, hạ cấp và máy chưa ghim khóa đã có kiểm thử tự động ở agent và bộ cập nhật SYSTEM; phiếu này không yêu cầu thầy tự chế gói giả trên máy thật.

Kết luận: đạt mục 1–3 và 5, 8–10 mới thử cả phòng 30–40 máy; mục 4, 6, 7, 11 đạt khi có bản mới hơn để phát. Chưa đạt mục nào, gửi số mục kèm ảnh đã che mã phòng/mật khẩu (không gửi file khóa riêng của máy giáo viên).

Mất khóa riêng: nếu mất thư mục `server_data` của máy giáo viên, chương trình sinh khóa mới và từng máy HS phải cài thủ công một lần để ghim lại khóa — sao lưu `server_data` sau khi cài xong phòng máy.
