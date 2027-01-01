# Thi trong 7 bước (QLPM-AI v1.12.10 trở lên)

Trang này là luồng ngắn để tổ chức một ca kiểm tra trên phòng máy. Chi
tiết từng dạng câu, thi thực hành hỗn hợp và ngân hàng đề xem
[KIEM_TRA_LY_THUYET.md](KIEM_TRA_LY_THUYET.md),
[KIEM_TRA_THUC_HANH_HON_HOP.md](KIEM_TRA_THUC_HANH_HON_HOP.md) và
[NGAN_HANG_DE.md](NGAN_HANG_DE.md). Trước lần dùng lấy điểm thật, thử
trọn luồng trên **1 máy cô lập**, rồi 5–10 máy, rồi cả phòng bằng bài
không lấy điểm/điểm thấp theo
[PHIEU_THU_KIEM_TRA_1_MAY.md](PHIEU_THU_KIEM_TRA_1_MAY.md). Che mã
phòng/mật khẩu khi chụp màn hình.

Chuẩn bị chung: mở đúng phòng ở **Máy > Hồ sơ phòng**, máy học sinh đã hiện trong
lưới và cùng bản với máy giáo viên; không cập nhật máy học sinh ngay
trước/trong ca thi.

## 1. Chuẩn bị đề và danh sách lớp

- Bấm **Kiểm tra** → tab **1 · Ra đề & Ngân hàng**: chọn file đề
  `.docx`/`.txt` hoặc dán nội dung, bấm **Xem trước**, sửa chỗ báo lỗi
  rồi **Lưu bộ đề mới** (sửa đề cũ thì **Cập nhật bộ đề đang sửa**).
  Chọn đúng đề ở **Bộ đề đã lưu**.
- Sang tab **2 · Ca thi**: nhập **Lớp**, **Thời gian làm bài (phút)**,
  chọn **Hiện điểm cho học sinh sau khi nộp** và **Khóa Internet trong
  lúc kiểm tra** theo nhu cầu. Nạp **File danh sách lớp
  (.csv, .txt, .xlsx)** hoặc dán danh sách (mỗi dòng: Mã, Họ tên, Máy
  nếu có) rồi bấm **Đọc danh sách đã dán**.
- Đánh dấu đúng học sinh **Vắng**/**Miễn thi**; hai trạng thái này giữ
  dòng trong bảng điểm, để trống điểm và không chặn bắt đầu ca.
- Thi hỗn hợp: bật **Bật phần thực hành cùng ca lý thuyết** ngay ở tab
  **Ca thi** và điền điểm quy đổi, ứng dụng được phép, file dữ liệu,
  file bắt buộc, tiêu chí chấm trước khi tạo ca.

## 2. Tạo ca

- Bấm **Tạo ca chờ mở** ở tab **Ca thi**: ca được lưu riêng, **chưa
  tính giờ, chưa phát đề**. Đây là cách nên dùng khi học sinh tự chọn
  máy ở phòng chờ.
- Chỉ bấm **Phát đề** khi đã gán sẵn máy cho học sinh có mặt và muốn
  bắt đầu ngay, bỏ qua phòng chờ.
- Mở lại ca đã lưu: chọn ca trong **Ca đã lưu và trạng thái ca**.
  **Chọn ca để xem/chấm** không tính giờ; **Mở ca chờ đã chọn** phát
  đề và tính giờ ngay, nên không bấm nút này nếu còn muốn mở phòng chờ.

## 3. Mở phòng chờ (kiểu B)

- Tab **3 · Tổ chức & Thu bài** → **Mở phòng chờ**. Học sinh ngồi máy
  tốt bất kỳ, tự tìm mã/tên trong danh sách lớp (có gợi ý từ điểm danh
  đầu tiết), kiểm tra họ tên + lớp + số máy rồi bấm **Đúng là em**.
  Tên đã chọn bị khóa trùng; **Vắng**/**Miễn thi** hiện mờ, không chọn
  được; lúc này chưa có đề và chưa tính giờ.
- Giáo viên xử lí ngay ở bảng ca: gán máy trước, chuyển máy, **Mở khóa
  chọn nhầm** khi học sinh chọn sai tên, hoặc đổi **Vắng**/**Miễn thi**.
  Máy đã gán/chuyển phải xác nhận lại trên đúng máy đó.

## 4. Kiểm tra sẵn sàng

- Bấm **Dò sẵn sàng chi tiết** ở tab **Tổ chức & Thu bài** (trước khi
  tạo/phát ca ngay thì dùng **Kiểm tra sẵn sàng** ở tab **Ca thi**).
- Đọc từng mục ✓ đạt / ! lưu ý / ✗ chưa đạt: kết nối, phiên bản,
  WebView2, nhận đề/ảnh, khóa, danh tính máy và đồng hồ. Còn mục ✗,
  máy ngoại tuyến hoặc học sinh có mặt chưa xác nhận danh tính thì xử
  lí xong mới bắt đầu; vắng/miễn thi không chặn ca.

## 5. Bắt đầu ca

- Đủ xác nhận thì bấm **Bắt đầu ca đồng loạt**: mọi máy nhận đề đảo
  riêng cùng lúc và đồng hồ tính từ lệnh này. Dải trạng thái ca hiện
  ngoài panel **Kiểm tra** kèm **Mở đúng ca**; lệnh nguy hiểm tới máy
  đang thi (tắt/khởi động máy, mở Internet/USB lệch trạng thái ca,
  điều khiển, chiếu, khóa màn hình, điểm danh, gửi/thu bài thường) bị
  khóa hoặc bị bỏ qua kèm thông báo.
- Trong ca dùng **Gia hạn**, **Tạm dừng ca**/**Tiếp tục ca** khi cần.
  **Nhật ký vi phạm** chỉ ghi nhận để giáo viên xử lí, không tự hủy
  bài hay trừ điểm. Mất mạng học sinh vẫn làm tiếp, bài tự lưu/niêm
  phong và nộp lại khi nối mạng; máy hỏng thì dùng **Chuyển máy**,
  nộp nhầm thì **Mở lại bài** ở dòng học sinh.

## 6. Thu bài và kết thúc ca

- Học sinh bấm **Nộp bài**; giáo viên bấm **Thu cả lớp** ở tab
  **Tổ chức & Thu bài**. Hết giờ hệ thống tự chốt/thu từ bản lưu mới
  nhất, kể cả máy đang rớt mạng.
- Kiểm tra số bài chưa thu và máy báo thiếu file thực hành: chưa thu
  đủ/kiểm chứng chưa đạt thì bản trên máy học sinh được giữ, không xóa.
  Thu đủ rồi mới bấm **Kết thúc ca**; ca thực hành còn đang thu sẽ ở
  trạng thái **Đang thu và kiểm chứng bài** và giữ khóa tới khi thu đủ.

## 7. Chấm và xuất điểm

- Tab **4 · Chấm bài**: **Tải bài tự luận**, nhập điểm rồi **Lưu tất cả
  điểm tự luận**; thi hỗn hợp thì **Tải bài thực hành** và chấm theo
  tiêu chí (điểm tự động chỉ là gợi ý). Hoặc **Tải gói bài làm (.zip)**
  / **Tải phiếu chấm Excel** chấm ở nhà, rồi **Chọn phiếu đã chấm**,
  xem bảng đối chiếu và **Tải phiếu lên tổng hợp** (để trống là giữ
  điểm cũ, nhập `-` là xóa điểm và phải tích xác nhận riêng).
- Tab **5 · Tổng hợp & Phúc khảo**: kiểm tra phổ điểm/bảng điểm đúng
  thứ tự lớp, bấm **Xuất bảng điểm Excel** hoặc **Xuất bảng điểm
  CSV**; cần hồ sơ phúc khảo thì **Tải gói phúc khảo cả lớp (.zip)**.
  Bài chờ chấm hiện điểm tạm tính; vắng/miễn thi để trống điểm.

## Ba việc cuối tiết

1. **Mở khóa tạm thời** cho máy còn bị khóa cần xử lí/trả máy cho tiết
   sau từ **bảng trạng thái khóa**, và ghi nhận máy nào đang mở tạm
   thời để không để quên trạng thái này.
2. **Kiểm tra máy còn khóa** trên **bảng trạng thái khóa**: còn máy
   nào khóa màn hình, Internet, USB hoặc phần mềm thì đối chiếu với
   nhu cầu tiết sau và xử lí từng máy; khóa phần mềm cấm mặc định vẫn
   giữ, chỉ mở khi bài học bị chặn nhầm.
3. **Sao lưu `server_data`**: chép cả thư mục `server_data` cạnh
   chương trình giáo viên sang USB/ổ khác sau khi đã thu bài xong.
   Thư mục này giữ đề, ca thi, bài làm, điểm và khóa ký cập nhật máy
   học sinh; mất khóa ký là phải cài thủ công ghim lại từng máy.
- Dọn Desktop cuối tiết không dời thư mục `ThiThucHanh_*`: bài thực hành chưa thu đủ vẫn nằm nguyên trên Desktop học sinh để thu lại, kể cả khi ca đã kết thúc.
