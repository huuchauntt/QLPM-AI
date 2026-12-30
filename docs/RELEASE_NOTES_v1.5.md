# QLPM-AI v1.5.0 — Kiểm tra lý thuyết đợt 2

## Mới

1. **Câu nhiều đáp án `[MULTI]`**: chấm một phần (đúng cộng, sai
   trừ), đáp án không gửi xuống máy học sinh.
2. **Ghép nối `[MATCH]`**: đảo cột phải riêng từng học sinh, mã cột
   phải mờ hóa, chấm từng cặp.
3. **Nhóm câu `[GROUP]...[/GROUP]`**: dùng chung đoạn văn/hình ảnh/
   dữ kiện, đảo theo nhóm không tách nhóm.
4. **Ảnh từ Word `.docx`**: trích ảnh nhúng đúng vị trí, hiện ở xem
   trước và trình làm bài; giới hạn 20 ảnh, 512 KB/ảnh, tổng 1 MB,
   chỉ PNG/JPEG/GIF/WebP; ảnh bị bỏ báo rõ tên file.
5. **Sẵn sàng chi tiết từng máy**: dò thật kết nối, phiên bản,
   WebView2, nhận đề/ảnh, khóa, danh tính, đồng hồ; từng mục
   đạt/lưu ý/chưa đạt kèm lí do, mục chưa đạt chặn phát đề.
6. **Tạm dừng/tiếp tục ca, chuyển bài sang máy khác** (giữ đề đã
   đảo, câu đã làm, thời gian), **mở lại bài** mở khóa nộp thật trên
   máy học sinh.
7. **Nhật ký vi phạm**: thời điểm, loại, mức độ, ứng dụng/cửa sổ;
   giáo viên xem/xử lí kèm ghi chú; không tự hủy bài hay trừ điểm.
8. **Sửa đáp án sau thi + chấm lại toàn lớp**, giữ lịch sử điểm
   cũ/mới từng học sinh, lí do, thời điểm.
9. **Phiếu phúc khảo** từng học sinh, in/lưu PDF được.
10. **Thống kê câu hỏi**: độ khó, sai nhiều, phân bố lựa chọn, đáp
    án gây nhiễu, đáp án điền khuyết sai hay gặp.

## Tương thích

- Đề và ca thi đợt 1 (v1.4.0) vẫn đọc/dùng tiếp; định dạng đề mới
  là phiên bản 2, bản cũ vẫn mở được.
- Máy học sinh v1.4.0 làm được đề đợt 1; đề dùng tính năng đợt 2 bị
  chặn ở bước sẵn sàng với lí do cần cập nhật v1.5.0, không hiển thị
  sai loại câu.
- Xuất Excel/CSV thêm cột vi phạm chưa xử lí/tổng.

## Chưa kiểm chứng

Chưa thử trên Windows/máy thật: WebView2, Alt+Tab/khóa thật, ảnh
trong trình làm bài, chuyển máy và tạm dừng trên máy học sinh thật.
Thử 1 máy cô lập theo `docs/PHIEU_THU_KIEM_TRA_1_MAY.md` trước, đạt
mới mở rộng 5-10 máy rồi cả phòng.
