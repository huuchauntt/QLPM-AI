# QLPM-AI v1.8.0 — Đợt 1: nhiều ca thi, vắng/miễn thi, điểm từng phần

- Mỗi ca thi lưu riêng trong `server_data/exam_sessions/<mã ca>.session`,
  gắn tên phòng. Ca cũ trong `exam_session.txt` được di trú tự động,
  file cũ giữ nguyên. Chỉ một ca đang chạy/tạm dừng/đang thu trong một
  phòng; ca đã thu còn nguyên để chấm sau khi lớp nối tiết đã phát đề.
  Tạo ca chờ mở trước, mở ca ở mục 4 khi lớp vào phòng.
- Danh sách lớp có trạng thái Có mặt/Vắng/Miễn thi. Vắng/miễn thi giữ
  dòng và thứ tự bảng điểm, không cần gán máy, không chặn phát/thu/kết
  thúc ca; bảng điểm ghi Vắng/Miễn thi và để trống điểm.
- Chia đề thành phần bằng `[PHAN|diem=6] Phần I. Trắc nghiệm`: câu ghi
  điểm riêng giữ nguyên, câu chưa ghi chia đều phần điểm còn lại của
  phần; tổng các phần lệch 10 điểm bị báo rõ và chặn lưu. Đảo đề chỉ
  trong từng phần; tự luận luôn ở cuối đề.
- Đưa bộ đề vào ô soạn rồi **Cập nhật bộ đề đang sửa** giữ nguyên mã đề,
  không sinh bản trùng; **Lưu bộ đề mới** chỉ khi muốn tạo bản riêng.
- Nút **Tải file Word mẫu chuẩn (.docx)** ở mục 1.
- Sao lưu/khôi phục gói `.qlpmbk` gồm mọi ca đã lưu; khôi phục thay
  toàn bộ hoán đổi thư mục ca thi cùng cơ chế hoàn nguyên khi lỗi.
- Chưa kiểm chứng trên Windows/máy thật. Thử một máy cô lập theo Phần H
  phiếu thử, rồi 5–10 máy, rồi cả phòng không lấy điểm thật trước khi
  gộp PR #3/gắn thẻ. Đợt 2 tiếp theo: phòng chờ học sinh tự chọn tên
  kiểu B song song giáo viên gán máy.
