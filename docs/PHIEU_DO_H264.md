# Phiếu đo H.264 chiếu màn hình QLPM-AI trên máy thật

Dùng phiếu này khi thử hồ sơ **H.264 mượt 24–30 fps** trước khi cài cả
phòng. Thử trọn vòng trên **một máy học sinh cô lập** trước, đạt mới
thử nhóm nhỏ, rồi mới thử 30–40 máy. Che mã phòng/mật khẩu trong mọi
ảnh chụp màn hình gửi lại.

## 1. Thông tin lần đo

| Mục | Ghi tại đây |
|---|---|
| Ngày/giờ đo | |
| Phiên bản / commit / số build Windows | |
| Tên gói artifact đã tải | |
| Số máy học sinh tham gia | |
| Switch / cổng mạng máy giáo viên (100 Mbps hay Gigabit) | |
| Máy giáo viên: CPU / RAM / Windows (bản thường hay bản N) | |
| Máy học sinh yếu nhất: CPU / RAM / Windows (bản thường hay bản N) | |
| Đã cập nhật cả máy giáo viên và máy học sinh cùng bản? | Có / Chưa |

## 2. Kết quả từng lượt chiếu

Điền một dòng cho mỗi lượt. Số máy H.264/JPEG dự phòng, fps, bitrate,
bậc tự hạ và băng thông hình ước lượng đọc trên thanh đang chiếu/hộp
thoại **Trình chiếu**; CPU/RAM đọc trong Task Manager; Mbps có thể đối
chiếu thêm ở Task Manager (tab Performance > Ethernet) hoặc switch.

| Lượt | Hồ sơ/fps chọn | Tiếng | Nội dung chiếu | Máy H.264 | Máy JPEG dự phòng (lý do) | fps/bitrate/bậc thực tế | Mbps toàn phòng | CPU GV | CPU máy yếu nhất | Khung rớt nhiều nhất | Nhận xét hình/tiếng |
|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 máy cô lập | H.264 24 fps | Tắt | Slide tĩnh | | | | | | | | |
| 1 máy cô lập | H.264 24 fps | Bật | Video có tiếng | | | | | | | | |
| Nhóm nhỏ | H.264 24 fps | | Cuộn văn bản/đổi cửa sổ | | | | | | | | |
| Cả phòng | H.264 24 fps | | Video chuyển động | | | | | | | | |
| Cả phòng | H.264 30 fps | | Video chuyển động | | | | | | | | |
| So sánh | Video JPEG 18 fps | | Video chuyển động | — | — | | | | | | |
| So sánh | Slide 10 fps | | Slide/văn bản | — | — | | | | | | |

Ước lượng tham chiếu bậc cao nhất: H.264 khoảng 2,4 Mbps/máy ở 24 fps,
3,0 Mbps/máy ở 30 fps; tiếng cộng khoảng 0,35 Mbps/máy; máy JPEG dự
phòng tốn cao hơn H.264. Khi quá tải chương trình tự hạ tối thiểu
12 fps, 854×480, 0,6 Mbps/máy.

## 3. Kiểm tra tình huống

Đánh dấu Đạt/Không đạt và ghi hiện tượng nếu không đạt.

| Tình huống | Đạt? | Ghi chú |
|---|---|---|
| Thanh đang chiếu hiện “H.264”, đúng số máy H.264/JPEG dự phòng | | |
| Slide tĩnh: hình rõ, băng thông giảm mạnh sau vài giây | | |
| Cuộn văn bản, gõ chữ, di chuột: chữ đọc được, con trỏ không giật bất thường | | |
| Video chuyển động 24 fps và 30 fps: mượt, không vỡ hình/mất màu | | |
| Bật tiếng: tiếng đồng bộ hình, ước lượng lệch tiếng/hình (ms hoặc “không nhận thấy”) | | |
| Tắt tiếng/dừng chiếu: tiếng dừng cùng hình | | |
| Máy mới vào giữa phiên: nhận hình trong vài giây, không đứng hình | | |
| Máy chậm/rút mạng ngắn rồi nối lại: giữ khung tốt cuối, hồi phục từ khung khóa, không vỡ hình kéo dài | | |
| Máy cũ/chưa cập nhật hoặc thiếu bộ giải mã: nhận JPEG dự phòng, không mất kết nối | | |
| Chiếu bài mẫu học sinh với hồ sơ H.264: báo JPEG dự phòng rõ ràng, hình vẫn chiếu | | |
| Dừng chiếu rồi chiếu lại/đổi nguồn: không đứng hình, không còn tiếng cũ | | |
| Toàn màn hình khóa và cửa sổ thu phóng đều hiện đúng | | |

## 4. Kết luận lần đo

- Kết luận: Đạt / Đạt một phần / Không đạt
- Máy/lượt còn lỗi:
- Ảnh trạng thái đã che mã phòng/mật khẩu: Có / Chưa
- Đề xuất tiếp theo: giữ mặc định Slide / dùng H.264 24 fps cho video /
  tinh chỉnh bitrate, độ phân giải, GOP / kiểm tra Media Feature Pack
  cho Windows bản N / nâng cấp switch Gigabit

## Ghi chú kỹ thuật và giấy phép

- H.264 Baseline, không khung B, độ trễ thấp, khung khóa khoảng 2 giây;
  máy mới vào hoặc lỡ khung được ép khung khóa tối đa 1 lần/giây.
- QLPM-AI không đóng gói codec H.264 bên thứ ba. Mã hóa/giải mã do
  thành phần Media Foundation của chính Windows có bản quyền thực
  hiện; ghi chú này không tuyên bố miễn trừ mọi nghĩa vụ cấp phép
  H.264 ngoài phạm vi đó.
- Windows bản N có thể thiếu Media Foundation/Media Feature Pack; khi
  đó máy giáo viên chuyển cả phiên sang JPEG dự phòng, máy học sinh
  nhận JPEG dự phòng, trạng thái đều báo rõ.
