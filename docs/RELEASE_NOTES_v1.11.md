# QLPM-AI v1.11.0 — Đợt 4: giao diện Kiểm tra 5 tab, phổ điểm, phúc khảo cả lớp

- Panel **Kiểm tra** chia 5 tab theo đúng quy trình: **1 Ra đề &
  Ngân hàng**, **2 Ca thi**, **3 Tổ chức & Thu bài**, **4 Chấm bài**,
  **5 Tổng hợp & Phúc khảo**. Các mục cũ được dời vào tab, giữ nguyên
  mã xử lí, kiosk và chấm tự động; thanh trạng thái ca đang chọn luôn
  hiện phía trên các tab. Tạo/phát/mở ca tự chuyển sang tab Tổ chức &
  Thu bài; chọn ca đã thu tự chuyển sang tab Chấm bài.
- Tab **Tổng hợp & Phúc khảo** có **phổ điểm** Giỏi (từ 8,0), Khá
  (từ 6,5), Đạt (từ 5,0), Chưa đạt (dưới 5,0), điểm trung bình chỉ
  tính bài đã có điểm, cùng số chờ chấm/chưa nộp/vắng/miễn thi.
  Bảng điểm tổng hợp giữ đúng thứ tự danh sách lớp; vắng/miễn thi để
  trống điểm, bài chờ chấm hiện điểm tạm tính.
- Nút **Xuất bảng điểm Excel/CSV** chuyển về tab Tổng hợp (không còn
  trùng ở tab Tổ chức). Nút **Tải gói phúc khảo cả lớp (.zip)** tải
  mục lục HTML, phổ điểm, bảng điểm Excel/CSV và phiếu phúc khảo HTML
  từng học sinh theo thư mục `STT_MaHS_HoTen`; vắng/miễn thi vẫn có
  phiếu trạng thái.
- Chỉ máy giáo viên cần cập nhật cho đợt này; máy học sinh không đổi
  giao thức. Gói Windows của bản này là
  `QLPM-AI-v1.11.0-windows-x64`; tiêu đề chương trình máy giáo viên
  phải hiện v1.11.0.
- Chưa kiểm chứng trên Windows/máy thật (bấm chuyển 5 tab trên màn
  hình thật, mở gói phúc khảo/in phiếu). Thử một máy cô lập theo
  Phần K phiếu thử, rồi 5–10 máy, rồi cả phòng không lấy điểm thật
  trước khi gộp PR #3/gắn thẻ. Sau đợt này mới bàn biểu mẫu soạn câu
  bằng chuột, bốc câu ngẫu nhiên và đính kèm file vào câu tự luận.
