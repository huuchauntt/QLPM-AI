# QLPM-AI v1.12.0 — Chọn file cập nhật học sinh và giữ nguyên cấu hình

- Panel **Cài đặt > Cập nhật máy HS** có nút **Chọn file cập nhật…**:
  thầy chọn `MayTram.exe` hoặc gói ZIP QLPM-AI ở thư mục bất kỳ bằng
  hộp thoại Windows. Chương trình trích đúng một `MayTram.exe` trong
  ZIP, kiểm tra cấu trúc chương trình, phiên bản phải khớp máy giáo
  viên, SHA-256 và chữ ký Ed25519 trước khi cho phát gói. Nguồn,
  phiên bản, dung lượng, SHA-256 và thư mục `server_data` đang dùng
  hiện rõ trên panel; lựa chọn được nhớ trong
  `server_data/update_package.conf` cho lần sau.
- Nút **Dùng file cạnh máy giáo viên** bỏ lựa chọn riêng và quay về
  `MayTram.exe` cạnh `QLPM_AI_Server.exe`. Gói sai file, ZIP thiếu
  hoặc có nhiều `MayTram.exe`, gói cũ/khác phiên bản đều bị chặn và
  không ghi đè lựa chọn đang đúng.
- Cập nhật chỉ thay chương trình `MayTram.exe` trên máy học sinh; giữ
  nguyên phòng, số máy, khóa thiết bị, cấu hình máy giáo viên/học
  sinh, khóa ghim và mật khẩu gỡ cài đặt. Không phải nhập lại mã
  phòng.
- Khi mở bản giáo viên mới ở thư mục khác mà thư mục mới chưa có cấu
  hình phòng/`server_data`, chương trình tự nhận lại đúng
  `server_data` cũ đã ghi nhớ (gồm phòng, cấu hình, khóa ký cập nhật
  và lựa chọn file cập nhật) và chép hai file cấu hình phòng còn
  thiếu sang thư mục mới; không ghi đè cấu hình đã có ở thư mục mới.
  Thầy vẫn nên sao lưu `server_data` trước khi đổi bản.
- `MayTram.exe` từ bản này mang dấu phiên bản nhúng để máy giáo viên
  nhận diện đúng bản kể cả khi file đã đổi tên thư mục lưu.
- Gói Windows của bản này là `QLPM-AI-v1.12.0-windows-x64`; tiêu đề
  chương trình máy giáo viên phải hiện v1.12.0. Cập nhật cả máy giáo
  viên và máy học sinh thử.
- Chưa kiểm chứng trên Windows/máy thật hộp thoại chọn file, tự nhận
  `server_data` cũ và cập nhật trọn vòng. Thử một máy cô lập theo
  Phần L phiếu thử, rồi 5–10 máy, rồi cả phòng không lấy điểm thật
  trước khi gộp PR #3/gắn thẻ.

