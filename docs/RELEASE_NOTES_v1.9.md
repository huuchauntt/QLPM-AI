# QLPM-AI v1.9.0 — Đợt 2: phòng chờ học sinh tự chọn tên kiểu B

- Tạo ca chờ mở ở mục 3 (gán máy trước không bắt buộc), khi lớp vào
  phòng bấm **Mở phòng chờ** ở mục 4A. Học sinh ngồi máy tốt bất kỳ,
  tự tìm/chọn mã và họ tên trong danh sách lớp, xác nhận họ tên +
  lớp + số máy rồi ngồi chờ; đề chưa phát, đồng hồ chưa tính.
- Tên đã chọn bị khóa cho đúng một máy: hai máy chọn cùng tên chỉ
  máy tới trước được nhận, máy sau báo rõ tên đã chọn ở máy số nào.
  Một máy cũng chỉ giữ một tên. Vắng/miễn thi hiện rõ trong danh
  sách và không chọn được.
- Gợi ý từ điểm danh đầu tiết: tên điểm danh khớp duy nhất một học
  sinh có mặt (gấp dấu) được tô xanh để em kiểm tra rồi bấm; hệ
  thống không tự xác nhận thay học sinh.
- Giáo viên song song ở bảng ca: gán máy trước, chuyển máy (học sinh
  xác nhận lại trên máy mới), **Mở khóa chọn nhầm**, đổi
  Có mặt/Vắng/Miễn thi, và **Xác nhận thay** cho máy cũ/hỏng không tự
  xác nhận được. Mọi biến cố ghi **Nhật ký danh tính** trong ca.
- **Bắt đầu ca đồng loạt** chỉ chạy khi mọi học sinh có mặt đã xác
  nhận danh tính trên máy đang trực tuyến đủ khả năng nhận đề; thiếu
  ai/máy nào bị nêu rõ. Phát đề và tính giờ cùng một lệnh cho cả lớp.
- Máy học sinh cần v1.9.0 để hiện phòng chờ (cờ khả năng riêng, máy
  cũ không bị ngắt phiên và được báo rõ ở máy giáo viên). Máy mất
  mạng/kết nối lại trong phòng chờ nhận lại đúng màn chọn/xác nhận;
  đóng/mở lại chương trình giáo viên vẫn giữ phòng chờ và nhật ký.
- Chưa kiểm chứng trên Windows/máy thật. Thử một máy cô lập theo
  Phần I phiếu thử, rồi 5–10 máy (gồm hai máy bấm cùng tên), rồi cả
  phòng không lấy điểm thật trước khi gộp PR #3/gắn thẻ. Đợt 3 tiếp
  theo: tải bài + phiếu chấm cho học sinh.
