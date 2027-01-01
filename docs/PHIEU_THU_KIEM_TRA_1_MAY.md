# Phiếu thử kiểm tra lý thuyết + thực hành hỗn hợp + ngân hàng đề trên 1 máy cô lập (QLPM-AI v1.12.10)

Chuẩn bị: cập nhật máy giáo viên và 1 máy học sinh cô lập lên cùng bản v1.12.10 (giải nén thư mục mới, Chrome chặn thì Edge > Keep). Các phần ghi phiên bản cũ là mốc lịch sử của tính năng đó; khi thử bản hiện tại, tiêu đề phải hiện **QLPM-AI v1.12.10** và làm Phần P, Phần Q, Phần R, Phần S, Phần T, Phần U sau các phần liên quan. Che mã
phòng/mật khẩu khi chụp ảnh gửi lại.

Đề mẫu đợt 2 nên có đủ: 1 câu `[MULTI]`, 1 câu `[MATCH]`, 1 nhóm
`[GROUP]...[/GROUP]` 2 câu, 1 ảnh trong Word, 1 câu `[DIEN]`,
1 câu `[TL]`.

| # | Việc thử | Đạt khi | ☐ |
|---|----------|---------|---|
| 1 | Nhập file Word có ảnh, Xem trước | Ảnh hiện đúng vị trí trong câu/đoạn văn; multi hiện nhiều đáp án ✓; matching hiện cặp đúng; nhóm hiện hộp đoạn văn dùng chung | ☐ |
| 2 | Nhập Word có ảnh quá 512 KB hoặc ảnh EMF/WMF | Báo rõ ảnh bị bỏ + tên file, không lặng lẽ mất ảnh | ☐ |
| 3 | Lưu bộ đề, nạp danh sách 1 học sinh, gán máy online | Bộ đề hiện trong danh sách; dòng học sinh gắn đúng máy | ☐ |
| 4 | Kiểm tra sẵn sàng | Hiện từng mục ✓/!/✗ kèm lí do: kết nối, phiên bản, WebView2, nhận đề/ảnh, khóa, danh tính, đồng hồ | ☐ |
| 5 | (Nếu có máy v1.4.0) gán đề đợt 2 cho máy cũ, kiểm tra sẵn sàng | Máy cũ báo ✗ cần v1.5.0, không phát đề được; đổi sang đề đợt 1 thì máy cũ vẫn sẵn sàng | ☐ |
| 6 | Phát đề 10 phút, khóa Internet bật | Máy HS mở toàn màn hình đúng tên/lớp, ảnh hiện rõ, nhóm câu liền nhau, cột phải ghép nối đã đảo, không vào được Internet | ☐ |
| 7 | Làm multi chọn thiếu/thừa, matching ghép sai 1 cặp | Trạng thái lưu hiện máy GV đã nhận; điểm một phần đúng công thức khi nộp | ☐ |
| 8 | Tạm dừng ca từ máy GV, chờ 1 phút, Tiếp tục ca | Máy HS khóa nhập liệu + hiện tạm dừng, đồng hồ đóng băng; tiếp tục chạy từ thời gian còn lại | ☐ |
| 9 | Thử Alt+Tab, Ctrl+C/Ctrl+V, chuột phải, F12 | Nhật ký vi phạm (mục 5) có từng sự kiện kèm thời điểm/mức độ/ứng dụng; bài không bị hủy | ☐ |
| 10 | Xử lí 1 vi phạm: Đã xem + ghi chú, Lưu xử lí | Trạng thái/ghi chú giữ nguyên sau khi tải lại; số vi phạm chưa xử lí giảm | ☐ |
| 11 | Chuyển bài sang 1 máy trống đang online (nếu có máy thứ 2) | Máy mới hiện đúng đề đã đảo + câu đã làm + thời gian; máy cũ đóng cửa sổ bài | ☐ |
| 12 | Rút mạng máy HS, làm tiếp, cắm lại; khởi động lại máy HS | Bài tự gửi khi có mạng; khởi động lại nhận đúng đề/bài/thời gian | ☐ |
| 13 | Nộp bài, Mở lại bài, sửa 1 câu, nộp lại | Mở lại sửa được, nộp lại có biên nhận, điểm cập nhật | ☐ |
| 14 | Sửa đáp án 1 câu (mục 7) kèm lí do, chấm lại | Hiện số học sinh thay đổi điểm; lịch sử giữ đáp án cũ/mới + lí do + thời điểm | ☐ |
| 15 | Mở Phiếu phúc khảo, bấm In phiếu | Phiếu có đề/ảnh, bài làm, đáp án, điểm từng câu, lịch sử sửa đáp án, vi phạm; in/lưu PDF được | ☐ |
| 16 | Thống kê câu hỏi (mục 7) | Hiện đúng/một phần/sai/trống, % điểm TB, độ khó, phân bố lựa chọn, cảnh báo gây nhiễu nếu có | ☐ |
| 17 | Chấm tự luận, Xuất Excel | Tổng điểm/thang 10 cập nhật; file .xlsx đúng học sinh, có cột vi phạm | ☐ |
| 18 | Khởi động lại chương trình máy GV giữa ca (ca ngắn mới) | Khôi phục đúng ca, bài làm, vi phạm, lịch sử sửa đáp án | ☐ |
| 19 | Sau ca kiểm tra Internet/USB/ứng dụng trên máy HS | Hoàn nguyên theo quy tắc lớp, máy dùng bình thường tiết sau | ☐ |

Đạt các mục trên mới thử 5-10 máy (đảo đề/nhóm khác nhau, nộp đồng
loạt, một máy mất mạng, một máy chuyển chỗ, một máy cũ v1.4.0 với đề
đợt 1), rồi cả phòng bằng bài kiểm tra không lấy điểm/điểm thấp
trước khi dùng lấy điểm thật.


## Phần B — Thi thực hành hỗn hợp v1.6.3

Chuẩn bị mẫu: lý thuyết 5 điểm + thực hành 5 điểm; cho phép Word và Excel;
khóa Internet, khóa USB, đóng ứng dụng ngoài danh sách; tự sao lưu 15 giây;
file bắt buộc `BaiLam.docx`, `BangDiem.xlsx`; tiêu chí Word 2,5 và Excel 2,5;
kiểm tra tự động dùng nút **Điền mẫu Word + Excel** rồi sửa giá trị ô D2 theo
dữ liệu thật của thầy. Che mã phòng/mật khẩu khi chụp màn hình.

| # | Thao tác nhấp chuột | Dấu hiệu đạt | ✓ |
|---|---|---|---|
| B1 | Cập nhật máy giáo viên và 1 máy học sinh lên v1.6.3, mở panel Kiểm tra, bật mục 3A, điền mẫu, chọn file dữ liệu nhỏ, kiểm tra sẵn sàng | Máy báo sẵn sàng; không báo cần cập nhật; cấu hình mẫu không lỗi | ☐ |
| B2 | Phát ca hỗn hợp | Học sinh thấy panel Phần thực hành, thư mục `Desktop\ThiThucHanh_...`, file dữ liệu đã nằm trong thư mục | ☐ |
| B3 | Học sinh bấm mở Word, tạo tiêu đề BÀI LÀM và 1 bảng, lưu `BaiLam.docx`; bấm mở Excel, tạo trang `Diem`, nhập công thức SUM ở D2, lưu `BangDiem.xlsx` | Word/Excel mở được; chuyển cửa sổ không báo vi phạm; file nằm đúng thư mục ca thi | ☐ |
| B4 | Học sinh thử mở trình duyệt/ứng dụng ngoài danh sách, thử Internet và cắm USB lưu trữ | Ứng dụng ngoài danh sách bị đóng/ghi vi phạm; Internet ngoài LAN bị chặn; USB lưu trữ không dùng được theo policy. Ghi rõ nếu mục nào chưa đạt trên Windows thật | ☐ |
| B5 | Chờ qua chu kỳ tự sao lưu hoặc bấm Tự sao lưu thực hành ở máy giáo viên, rồi mở mục 6A | Thấy file đã lưu, trạng thái đã tự sao lưu; file trên máy học sinh vẫn còn | ☐ |
| B6 | Ngắt mạng/khởi động lại agent hoặc máy học sinh, kết nối lại | Nhận lại đề, bài lý thuyết, thư mục/file thực hành; file đang làm không bị ghi đè mất | ☐ |
| B7 | Xóa hoặc đổi tên một file bắt buộc rồi nộp/thu bài | Máy giáo viên báo thiếu file, không xóa bản học sinh; file còn lại vẫn trên máy học sinh | ☐ |
| B8 | Khôi phục đúng tên file, sửa cho đủ yêu cầu rồi giáo viên mở lại/thu lại hoặc nộp lại | Máy giáo viên lưu/kiểm chứng đủ file rồi mới xóa đúng file đã thu; file sửa sau thu được giữ nếu có | ☐ |
| B9 | Mở mục 6A, xem kiểm tra tự động, nhập điểm từng tiêu chí khác điểm gợi ý, lưu | Điểm thực hành cuối theo điểm thầy nhập; tổng = lý thuyết quy đổi + thực hành; hết trạng thái chờ chấm | ☐ |
| B10 | Xuất Excel và mở phiếu phúc khảo | Có cột lý thuyết quy đổi, thực hành tự động/giáo viên/tính vào tổng, trạng thái; phiếu có file, SHA-256, kiểm tra và tiêu chí | ☐ |
| B11 | Thử hết giờ với ca ngắn và thử chuyển máy/mở lại nếu có máy thứ hai | Hết giờ thu cả hai phần; chuyển máy khôi phục bản sao lưu mới nhất; mở lại sửa/nộp lại được | ☐ |

Nếu một mục không đạt, chụp màn hình trạng thái ở panel Kiểm tra và thư mục ca
thi trên máy học sinh, che mã phòng/mật khẩu, ghi số bước B1-B11 và bản v1.6.3
đang thử. Không kết luận khóa Internet/USB/ứng dụng đạt tuyệt đối chỉ từ một
máy; thử tiếp 5-10 máy rồi mới dùng cả lớp.


## Phần C — Kiểm tra sửa lỗi v1.6.3 trên 1 máy cô lập

| Bước | Thao tác | Dấu hiệu đạt | Kết quả |
|---|---|---|---|
| C1 | Đang làm thực hành, chưa nộp, bấm Kết thúc ca | Ca hiện Đang thu và kiểm chứng bài; Internet/USB/ứng dụng vẫn khóa tới khi thu đủ, sau đó mới mở khóa | ☐ |
| C2 | Mở Word/Excel, gõ vài chữ chưa lưu, bấm Tạm dừng; thử gõ tiếp; bấm Tiếp tục | Khi tạm dừng không gõ/sửa được trong ứng dụng thực hành; tiếp tục thì gõ được, nội dung chưa lưu còn nguyên | ☐ |
| C3 | Nộp bài, chấm tay tự luận/thực hành, Mở lại, sửa rồi nộp lại | Điểm chấm tay cũ bị xóa, hiện chờ chấm lại; không dùng điểm cũ cho bản mới | ☐ |
| C4 | Tự sao lưu khi thiếu file bắt buộc, thử Chấp nhận điểm tự động | Bị chặn và báo thiếu/chưa thu đủ; thu đủ file đúng tên mới chấp nhận được | ☐ |
| C5 | Sửa file sau tự sao lưu cuối rồi Chuyển máy sang máy trống | Hệ thống thu bản mới nhất ở máy cũ trước; máy đích mở đúng bản mới, máy cũ đóng/mở khóa sau | ☐ |
| C6 | Ngắt mạng máy cũ hoặc để file đang khóa rồi Chuyển máy | Chưa thu đủ thì không chốt chuyển, máy cũ làm tiếp; chỉ chuyển cưỡng bức khi thầy xác nhận mất phần sửa sau sao lưu cuối | ☐ |
| C7 | Thu file thực hành lớn, kiểm tra máy giáo viên không treo; đổi tên file bắt buộc rồi thu | Thu theo luồng không treo; thiếu/sai tên thì không xóa bản học sinh và báo rõ | ☐ |
| C8 | Word có chữ Heading trong nội dung nhưng không dùng style Heading; Excel SUMIF; Scratch tên nhân vật trùng opcode | Không tính nhầm tiêu đề/hàm SUM/khối lệnh Scratch; điểm tự động chỉ là gợi ý, thầy chấm cuối | ☐ |
| C9 | Sau nộp/kết thúc/chuyển máy, thử Internet, USB và ứng dụng ngoài danh sách | Khóa hoàn nguyên đúng cấu hình: kết thúc/chuyển xong mở khóa, ca đang chạy vẫn khóa | ☐ |


## Phần D — Kiểm tra nối dây cuối v1.6.3 trên 1 máy cô lập

| Bước | Thao tác | Dấu hiệu đạt | Kết quả |
|---|---|---|---|
| D1 | Cập nhật máy giáo viên và 1 máy học sinh lên v1.6.3, mở chương trình máy giáo viên | Tiêu đề hiện **QLPM-AI v1.6.3**; máy học sinh kết nối lại bình thường | ☐ |
| D2 | Ca thực hành: học sinh mở Word/Excel, lưu file bắt buộc nhưng chưa đóng ứng dụng, chờ tự sao lưu hoặc giáo viên thu bài | Máy giáo viên hiện cảnh báo ứng dụng đang mở/còn file khóa ngay cả khi thu đủ file; cảnh báo không biến lượt thu thành lỗi/chưa trọn | ☐ |
| D3 | Học sinh bấm **Nộp bài** khi phần thực hành đang bật, đọc hộp xác nhận rồi bấm **Làm tiếp** | Hộp xác nhận nhắc lưu file bài làm và đóng Word/Excel/PowerPoint/LibreOffice trước khi nộp | ☐ |
| D4 | Đóng ứng dụng, nộp/thu lại; mở mục 6A và phiếu phúc khảo | File chính được thu/xóa hai pha như thường; kiểm tra tự động hiện Đạt/Chưa đạt/Không kết luận được đúng từng mục | ☐ |
| D5 | Nếu có file bài làm lớn hơn 32 MB được kiểm tra tự động, thu bài rồi mở mục 6A/phiếu phúc khảo | Mục kiểm tra của file lớn hiện **Không kết luận được** kèm số mục cần chấm tay, không hiện Chưa đạt; giáo viên mở file chấm tay | ☐ |
| D6 | Thu bài thường: đặt file chính vào `Desktop\NopBai`, mở bằng Word/LibreOffice chưa đóng, giáo viên thu bài rồi (nếu chế độ kiểm tra) xóa bài đã thu | Không thu file khóa `~$...`/`.~lock...#`; ack hiện cảnh báo; file chính và file khóa vẫn còn trên máy học sinh tới khi đóng ứng dụng | ☐ |
| D7 | Đóng ứng dụng ở D6, thu/xóa lại | Thu được file chính; xóa đúng file đã kiểm chứng, không còn cảnh báo file khóa | ☐ |

## Phần E — Ngân hàng đề đợt 4 v1.7.3 (chỉ máy giáo viên)

Chuẩn bị: sao lưu thư mục `server_data` của máy giáo viên trước khi
thử khôi phục thay thế. Máy học sinh không cần cập nhật cho phần này.
Dùng đề mẫu không chứa đáp án thật của kì thi sắp tới khi thử chia sẻ.

| Bước | Thao tác | Dấu hiệu đạt | Kết quả |
|---|---|---|---|
| E1 | Cập nhật máy giáo viên lên v1.7.3, mở panel Kiểm tra | Tiêu đề hiện **QLPM-AI v1.7.3**; bộ đề cũ vẫn hiện đủ ở mục 2; có mục 2A Ngân hàng đề và mục 8 Lịch sử | ☐ |
| E2 | Lưu 1 đề mới có mức độ Thông hiểu + nhãn `giữa kì, bộ nhớ` | Danh sách mục 2 hiện mức độ và nhãn; đóng/mở lại chương trình vẫn còn | ☐ |
| E3 | Mục 2A: tìm `bo nho` (không dấu), lọc mức độ/nhãn/loại câu, rồi Bỏ lọc | Chỉ đề khớp còn trong danh sách, câu khớp được liệt kê; Bỏ lọc hiện lại tất cả | ☐ |
| E4 | Chọn 1 đề, đổi tên/môn/khối/mức độ ở mục 2A, bấm Nhân bản | Có bộ đề mới đúng thông tin đã đổi, đề gốc giữ nguyên | ☐ |
| E5 | Đặt mật khẩu gói từ 8 ký tự, Xuất gói chia sẻ đề đang chọn (kèm đáp án) | Tải được file `.qlpmde`; mở file bằng Notepad không đọc được nội dung đề/đáp án | ☐ |
| E6 | Trên máy giáo viên khác (hoặc thư mục chương trình thử riêng): chọn file gói, nhập sai mật khẩu, Kiểm tra gói | Bị từ chối rõ lí do, không nhập bộ đề nào | ☐ |
| E7 | Nhập đúng mật khẩu, Kiểm tra gói, Nhập thêm; nhập lại cùng gói lần nữa | Lần đầu nhập được đề kèm đáp án/nhãn; lần hai báo bỏ qua đề trùng | ☐ |
| E8 | Xuất gói bỏ chọn kèm đáp án, nhập vào máy thử, thử phát đề nháp đó | Đề nhập gắn nhãn chưa có đáp án; phát đề bị chặn kèm lí do; Đưa vào ô soạn không thấy đáp án cũ | ☐ |
| E9 | Bổ sung đáp án cho đề nháp ở mục 1, Xem trước, Lưu bộ đề | Lưu thành bộ đề mới phát thi được; đề nháp gốc vẫn còn để xóa tay | ☐ |
| E10 | Phát 1 ca ngắn cho lớp/máy thử, thu bài, kết thúc ca, mở mục 8 Lịch sử đề đang chọn | Hiện ca vừa dùng, số học sinh vào bài, thống kê từng câu; câu cả lớp đúng hết hiện cảnh báo quá dễ (khi từ 10 bài) | ☐ |
| E11 | Đặt mật khẩu, Sao lưu toàn bộ; kiểm tra gói trên máy thử rồi Nhập thêm | Gói `.qlpmbk` kiểm tra đạt, hiện số bộ đề/ca thi/bảng điểm; nhập thêm không mất dữ liệu hiện có | ☐ |
| E12 | Trên máy thử riêng (không phải máy đang dạy thật): Khôi phục thay thế toàn bộ từ gói E11 | Ngân hàng/ca thi/bảng điểm đúng như gói; trong `server_data` có file `exam_bank_before_restore_*.qlpmbk` giữ bản trước khôi phục | ☐ |
| E13 | Đang có ca chưa kết thúc, thử khôi phục thay thế hoặc nhập gói có ca thi | Bị từ chối rõ lí do tránh mất bài học sinh; nhập thêm bộ đề từ gói chia sẻ vẫn được | ☐ |

## Phần F — Giao thoa chức năng v1.7.3

| Bước | Thao tác | Dấu hiệu đạt | Kết quả |
|---|---|---|---|
| F1 | Chiếu bài bạn, mở rồi đóng Điều khiển HD trên máy nguồn | Hình chiếu cả lớp giữ rõ và nhịp chiếu, không mờ/giật | ☐ |
| F2 | Dạy 2 phòng cùng ngày, mở Điểm danh và Nhật ký | Mặc định chỉ phòng hiện tại, có cột Phòng; chọn Tất cả mới gộp; CSV khớp bộ lọc | ☐ |
| F3 | Trong ca thi lý thuyết mở chat với giáo viên; giáo viên điểm danh cả lớp | Chat không ghi vi phạm oan; bong bóng không đè đồng hồ; máy đang thi bị bỏ qua và báo số máy | ☐ |
| F4 | Nhập gói sao lưu có ca thiếu phòng hoặc phòng lạ | Ca thiếu phòng gắn phòng hiện tại; ca phòng lạ cảnh báo và chờ chọn, không tự đổi | ☐ |
| F5 | Mở sẵn hộp điểm danh rồi bắt đầu ca thi lý thuyết | Hộp cũ ẩn dưới kiosk, không che bài làm; lệnh điểm danh mới bị hoãn/bỏ qua; hết ca hộp hiện lại giữ nội dung đã nhập | ☐ |

## Phần G — Hai lưu ý biên v1.7.5 (cập nhật cả máy giáo viên và máy học sinh)

| Bước | Thao tác | Dấu hiệu đạt | Kết quả |
|---|---|---|---|
| G1 | Mở điểm danh, nhập họ tên nhưng chưa nhập lớp/chưa Xác nhận; giáo viên bật Chiếu khóa Chế độ 1 | Phiếu điểm danh biến mất khỏi màn hình chiếu, chỉ còn hình chiếu khóa; bong bóng không đè lên | ☐ |
| G2 | Trong lúc chiếu khóa nhấn Ctrl+Alt+Shift+U, gõ mật khẩu giáo viên chậm rãi quá 2 giây, thử sai 1 lần rồi đúng | Hộp mật khẩu khẩn cấp giữ focus liên tục, chữ gõ không bị giật mất; mở khóa khẩn cấp được như cũ | ☐ |
| G3 | Chiếu khóa lại rồi giáo viên tắt chiếu từ máy giáo viên | Phiếu điểm danh tự hiện lại, họ tên đã nhập còn nguyên, con trỏ ở ô Lớp; nhập lớp + Xác nhận gửi thành công | ☐ |
| G4 | Mở panel chat/nhắn dở chưa gửi, bật Chiếu khóa, rồi tắt chiếu | Panel ẩn trong lúc chiếu, hiện lại sau chiếu với nội dung đang nhắn còn nguyên | ☐ |
| G5 | Mở sẵn phiếu điểm danh nhập dở, bắt đầu ca thi lý thuyết ngắn, nộp bài/kết thúc ca | Phiếu ẩn dưới kiosk suốt ca thi, không ghi vi phạm oan; hết ca phiếu hiện lại giữ nội dung | ☐ |
| G6 | Đang chiếu khóa, giáo viên gửi lệnh điểm danh | Máy giáo viên báo phiếu đã xếp hàng ẩn dưới màn hình chiếu; tắt chiếu phiếu hiện để nhập | ☐ |
| G7 | Tắt QLPM_AI_Server, chạy bộ cài máy học sinh bấm Kiểm tra kết nối; mở lại server, kiểm tra lại và cài/ghép nối như thường | Kiểm tra báo rõ bước không nghe thấy/không nối được trong ít giây, không treo lâu; mở lại server thì kiểm tra + ghép nối đạt bình thường | ☐ |
| G8 | (Nếu làm được) Nhiều máy cùng mở QLPM_AI/máy giáo viên đang bận, máy học sinh kết nối lại | Máy trạm chờ tối đa khoảng 30 giây cho bắt tay rồi tự thử lại, nhật ký ghi rõ quá hạn giai đoạn nào; không báo sai mã phòng oan | ☐ |

## Phần H — v1.8.0 đợt 1: nhiều ca, vắng/miễn thi, điểm phần

| Bước | Thao tác | Dấu hiệu đạt | Kết quả |
|---|---|---|---|
| H1 | Cập nhật máy giáo viên + 1 máy học sinh, mở panel Kiểm tra | Tiêu đề QLPM-AI v1.8.0; đề/ca cũ còn đủ; mục 4 có danh sách ca đã lưu | ☐ |
| H2 | Mục 1 bấm Tải file Word mẫu chuẩn, mở bằng Word, sửa 1 câu rồi nhập lại | File mở đúng, Xem trước hiện Phần I 6 điểm + Phần II 4 điểm, tự luận cuối | ☐ |
| H3 | Đưa 1 đề đã lưu vào ô soạn, sửa tên, bấm Cập nhật bộ đề đang sửa | Danh sách không tăng số đề; tên mới hiện đúng | ☐ |
| H4 | Danh sách 3 em: 1 Có mặt gán máy, 1 Vắng, 1 Miễn thi; phát ca ngắn, nộp, kết thúc | Phát/thu/kết thúc không bị chặn; Excel giữ thứ tự, ghi Vắng/Miễn thi, điểm trống | ☐ |
| H5 | Chưa chấm tự luận ca H4, tạo/phát ca lớp khác, thu xong chọn lại ca H4 ở mục 4 | Bài tự luận ca trước còn nguyên để chấm; ca mới không ghi đè | ☐ |
| H6 | Tạo ca chờ mở cho lớp thứ ba, đóng/mở lại chương trình, chọn ca và Mở ca chờ | Ca chờ còn sau khởi động lại; bấm mở mới tính giờ/phát đề | ☐ |
| H7 | Đề chia phần tổng 9 điểm bấm Xem trước/Lưu | Báo lệch tổng phần so với 10 điểm, không lưu lặng lẽ | ☐ |

## Phần I — v1.9.0 đợt 2: phòng chờ tự chọn tên kiểu B (cập nhật cả máy giáo viên và máy học sinh)

| Bước | Thao tác | Dấu hiệu đạt | Kết quả |
|---|---|---|---|
| I1 | Cập nhật máy giáo viên + máy học sinh, mở panel Kiểm tra | Tiêu đề QLPM-AI v1.9.0; mục 4A Phòng chờ; đề/ca cũ còn đủ | ☐ |
| I2 | Danh sách 4 em: 2 Có mặt chưa gán máy, 1 Vắng, 1 Miễn thi; Tạo ca chờ mở rồi Mở phòng chờ | Máy học sinh hiện danh sách lớp + số máy; Vắng/Miễn thi mờ, không bấm được; chưa có đề, chưa tính giờ | ☐ |
| I3 | Điểm danh đầu tiết đúng họ tên + lớp một em trước khi mở phòng chờ, rồi mở phòng chờ trên máy đó | Tên em được tô xanh kèm dòng gợi ý điểm danh; vẫn phải tự bấm chọn + xác nhận | ☐ |
| I4 | Học sinh tìm mã/tên, bấm chọn, đọc màn xác nhận rồi bấm Đúng là em | Màn chờ hiện họ tên + mã + lớp + số máy; bảng giáo viên hiện Đã xác nhận danh tính | ☐ |
| I5 | Hai máy cùng bấm chọn một tên gần như đồng thời | Chỉ một máy được xác nhận; máy còn lại báo tên đã chọn ở máy số nào, không vào được màn chờ của tên đó | ☐ |
| I6 | Giáo viên bấm Mở khóa chọn nhầm cho em ở I4, em chọn lại tên trên máy khác | Máy cũ về màn chọn tên kèm thông báo mở khóa; tên chọn lại được; nhật ký danh tính ghi đủ hai lượt | ☐ |
| I7 | Gán trước một em vào một máy trước khi mở phòng chờ; mở phòng chờ, thử chọn tên em đó ở máy khác | Máy khác báo tên đã gán máy số đó; đúng máy gán hiện banner giáo viên đã gán, bấm xác nhận mới khóa tên | ☐ |
| I8 | Trong phòng chờ, giáo viên chuyển một em đã xác nhận sang máy trống khác | Máy cũ về màn chọn tên; máy mới hiện banner gán/chuyển và phải xác nhận lại; chưa xác nhận thì Bắt đầu ca bị chặn nêu tên | ☐ |
| I9 | Đổi một em Có mặt thành Vắng trong phòng chờ, thử chọn tên em đó; đổi lại Có mặt | Vắng: gắn máy bị gỡ, tên không chọn được; Có mặt lại: chọn/xác nhận như thường | ☐ |
| I10 | Còn một em chưa xác nhận, bấm Bắt đầu ca đồng loạt | Bị chặn, nêu rõ em/máy chưa đủ; ca chưa tính giờ, chưa phát đề | ☐ |
| I11 | Đủ xác nhận, tắt mạng/rút dây một máy đã xác nhận rồi Bắt đầu ca; nối lại máy | Lần đầu bị chặn nêu máy ngoại tuyến; nối lại máy tự hiện lại màn chờ đã xác nhận, bắt đầu được | ☐ |
| I12 | Bắt đầu ca đồng loạt khi đủ xác nhận | Mọi máy đã xác nhận nhận đề cùng lúc, đồng hồ cùng mốc; vắng/miễn thi không chặn; nhật ký danh tính có dòng bắt đầu | ☐ |
| I13 | Máy học sinh bản cũ chưa cập nhật trong lúc mở phòng chờ | Máy giáo viên báo rõ máy bản cũ; máy cũ không bị ngắt kết nối; gán + Xác nhận thay dùng được | ☐ |
| I14 | Đóng/mở lại chương trình giáo viên giữa phòng chờ | Phòng chờ, xác nhận và nhật ký danh tính còn nguyên; máy học sinh nhận lại đúng màn của mình | ☐ |

## Phần J — v1.10.0 đợt 3: tải bài, phiếu chấm và tổng hợp điểm (chỉ cập nhật máy giáo viên)

| Bước | Thao tác | Dấu hiệu đạt | Kết quả |
|---|---|---|---|
| J1 | Cập nhật máy giáo viên, mở panel Kiểm tra, chọn ca đã thu có tự luận + 1 Vắng | Tiêu đề QLPM-AI v1.10.0; mục 6 có Tải gói bài làm, Tải phiếu chấm Excel; ca/điểm cũ còn đủ | ☐ |
| J2 | Bấm Tải gói bài làm (.zip), mở gói | Có Phieu_Cham.xlsx + thư mục STT_MaHS_HoTen từng em; bài tự luận và file thực hành đúng em; em Vắng có TongHop ghi Vắng | ☐ |
| J3 | Mở Phieu_Cham.xlsx bằng Excel thật, chấm cột Điểm chấm + Nhận xét, lưu lại | Phiếu có danh sách đúng thứ tự, điểm tự động, bài làm, hướng dẫn chấm; sửa điểm không vỡ file | ☐ |
| J4 | Chọn phiếu đã chấm ở mục 6 | Hiện bảng đối chiếu điểm cũ/mới + thang 10 sau tổng hợp; chưa áp dụng thì bảng điểm chưa đổi | ☐ |
| J5 | Bấm Tải phiếu lên tổng hợp, xuất Excel bảng điểm | Điểm tự luận/thực hành cộng đúng thang 10; dòng Vắng giữ nguyên, điểm trống | ☐ |
| J6 | Sửa một điểm vượt tối đa trong phiếu, chọn lại phiếu | Bị chặn nêu dòng/học sinh/mức tối đa; điểm trong app không đổi dòng nào | ☐ |
| J7 | Chọn phiếu chấm của ca/lớp khác | Bị chặn tải nhầm ca/lớp, nêu ca của phiếu và ca đang mở | ☐ |
| J8 | Tải bài tự luận, lọc Câu của cả lớp, nhập điểm nhiều em, bấm Lưu tất cả | Hướng dẫn chấm hiện dưới câu; lưu một lượt; thang 10 cập nhật | ☐ |

## Phần K — v1.11.0 đợt 4: giao diện 5 tab, phổ điểm, phúc khảo cả lớp (chỉ cập nhật máy giáo viên)

| Bước | Thao tác | Dấu hiệu đạt | Kết quả |
|---|---|---|---|
| K1 | Cập nhật máy giáo viên, mở panel Kiểm tra | Tiêu đề QLPM-AI v1.11.0; có đúng 5 tab Ra đề & Ngân hàng, Ca thi, Tổ chức & Thu bài, Chấm bài, Tổng hợp & Phúc khảo; thanh ca đang chọn hiện trên các tab | ☐ |
| K2 | Bấm lần lượt 5 tab; dùng phím mũi tên trái/phải khi đang ở nút tab | Mỗi lần chỉ hiện nội dung một tab; không nút chết, không mục cũ bị mất; phím mũi tên chuyển tab đúng | ☐ |
| K3 | Tạo ca chờ mở từ tab Ca thi | Tự chuyển sang tab Tổ chức & Thu bài; thanh trạng thái hiện đúng lớp, Chờ mở ca/phòng chờ | ☐ |
| K4 | Chọn ca đã thu có bài chờ chấm ở tab Ca thi | Tự chuyển sang tab Chấm bài; thanh trạng thái hiện số mục chờ chấm | ☐ |
| K5 | Sang tab Tổng hợp & Phúc khảo với ca có Giỏi/Khá/Đạt/Chưa đạt, 1 chờ chấm, 1 Vắng, 1 Miễn thi | Phổ điểm và trung bình chỉ tính bài đã có điểm; chờ chấm hiện tạm tính; bảng đúng thứ tự lớp, Vắng/Miễn thi trống điểm | ☐ |
| K6 | Bấm Xuất bảng điểm Excel và CSV ở tab Tổng hợp | File đúng thứ tự lớp, có Vắng/Miễn thi, điểm thang 10 khớp bảng trên màn hình; tab Tổ chức không còn nút Xuất trùng | ☐ |
| K7 | Bấm Tải gói phúc khảo cả lớp (.zip), giải nén, mở 00_MucLucPhucKhao.html | Mục lục bấm mở được phiếu từng em đúng thứ tự; có phổ điểm, bảng điểm Excel/CSV; em Vắng có phiếu trạng thái | ☐ |
| K8 | Mở một phiếu phúc khảo trong gói, bấm In phiếu | Phiếu hiện đề, bài làm, đáp án, điểm, lịch sử sửa đáp án/vi phạm; in/lưu PDF được | ☐ |


## Phần L — v1.12.0 chọn file cập nhật học sinh, giữ cấu hình (cập nhật cả máy giáo viên và máy học sinh)

| Bước | Thao tác | Dấu hiệu đạt | Kết quả |
|---|---|---|---|
| L1 | Sao lưu server_data, mở bản giáo viên v1.12.0 ở thư mục mới chưa chép server_data/cấu hình phòng | Tiêu đề v1.12.0; phòng/cấu hình cũ còn nguyên; panel Cập nhật hiện đúng server_data cũ đang dùng | ☐ |
| L2 | Máy > Cập nhật máy HS (ngay dưới Cài máy HS) > Chọn file cập nhật, chọn gói ZIP v1.12.0 ở thư mục khác | Hiện nguồn ZIP, phiên bản 1.12.0, dung lượng, SHA-256; nút Bắt đầu mở được | ☐ |
| L3 | Đóng/mở lại chương trình giáo viên, mở lại panel Cập nhật | Nguồn gói ZIP đã chọn còn được nhớ, không phải chọn lại | ☐ |
| L4 | Chọn MayTram.exe/ZIP bản cũ hoặc file chương trình giáo viên | Bị chặn nêu rõ sai phiên bản/sai file; nguồn gói đúng trước đó không bị ghi đè | ☐ |
| L5 | Bấm Dùng file cạnh máy giáo viên | Nguồn chuyển về MayTram.exe cạnh chương trình giáo viên, phiên bản/dung lượng/SHA cập nhật đúng | ☐ |
| L6 | Chọn lại gói ZIP đúng, cập nhật 1 máy học sinh cô lập | Máy tự kết nối lại đúng phòng/số máy, cấu hình và mật khẩu gỡ cài đặt giữ nguyên, không nhập lại mã phòng | ☐ |
| L7 | Khởi động lại máy học sinh sau cập nhật | Tự kết nối lại, hiện phiên bản 1.12.0, số máy/cấu hình không đổi | ☐ |

## Phần M — v1.12.1 vá Nhóm A+B+mục 10 (cập nhật máy giáo viên; máy học sinh cập nhật đồng bộ khi thử phòng chờ/thu bài)

| Mục | Thao tác | Dấu hiệu đạt | ☐ |
|---|---|---|---|
| M1 | Mở bản v1.12.1 ở thư mục mới, chưa chép server_data | Phòng/cấu hình/khóa ký còn nguyên; server_data đã sao chép sang thư mục mới, xóa thư mục cũ không mất dữ liệu | ☐ |
| M2 | Nhập đề có dòng bắt đầu Phần mềm/Phần cứng/Phần trăm | Đề nhập được, không tách phần giả | ☐ |
| M3 | Chấm nháp lớp A, chuyển ca lớp B cùng tên máy | Điểm nháp lớp A không hiện sang lớp B; lưu tất cả gồm nháp bị ẩn bởi bộ lọc câu | ☐ |
| M4 | Mở ca chờ thuộc phòng khác | Bị chặn rõ phòng, đồng hồ không chạy | ☐ |
| M5 | Tạo ca chờ chưa mở phòng chờ rồi cập nhật máy học sinh | Cập nhật không bị chặn; mở phòng chờ/đang thi thì chặn | ☐ |
| M6 | Mở phòng chờ, máy chưa chọn tên, thử chiếu/khóa/điểm danh | Lệnh bị chặn/bỏ qua máy phòng chờ | ☐ |
| M7 | Đang thi tạo ca chờ nối tiết cùng phòng; xóa ca chờ/đã kết thúc | Ca đang thi giữ nguyên; ca chờ lưu riêng; xóa được, ca đang chạy không xóa được | ☐ |


## Phần N — v1.12.2 mục 11 và 12 (chỉ máy giáo viên cần cập nhật)

| Mục | Thao tác | Dấu hiệu đạt | ☐ |
|---|---|---|---|
| N1 | Chấm một mục tự luận/thực hành, tải phiếu Excel, để trống Điểm chấm rồi tải lên | Bảng xem trước ghi Giữ nguyên; điểm và nhận xét cũ không đổi | ☐ |
| N2 | Nhập `-` vào Điểm chấm của mục đã chấm, chọn phiếu | Bảng xem trước ghi Xóa điểm; chưa tích xác nhận thì nút tổng hợp bị khóa | ☐ |
| N3 | Tích xác nhận xóa điểm rồi tải phiếu lên | Mục trở lại chờ chấm, thang 10/bảng điểm cập nhật, lịch sử ghi xóa điểm | ☐ |
| N4 | Lưu phiếu bằng Microsoft Excel thật rồi tải lên lại | Mã học sinh/mục chấm vẫn khớp, không lỗi do thẻ phiên âm | ☐ |
| N5 | Ở Chấm thực hành, bấm Tải / xem file này của một học sinh | Tải đúng một file của học sinh đó, mở được, không cần giải nén gói cả lớp | ☐ |


## Phần O — v1.12.3 chặn lệnh nguy hiểm khi thi (cập nhật cả hai phía)

1. Mở ca thi trên 1 máy cô lập, kiểm tra dải trạng thái ca hiện ngoài panel Kiểm tra.
2. Chọn riêng máy đang thi: tắt/khởi động máy, Dọn Desktop, tắt hết ứng dụng, mở Internet/USB, Điều khiển HD, chiếu, khóa màn hình, điểm danh, gửi/thu bài thường phải bị khóa hoặc bị máy chủ chặn kèm thông báo rõ.
3. Gửi lệnh cả phòng: máy đang thi tự bị bỏ qua và báo số máy bị bỏ qua, máy ngoài ca vẫn nhận lệnh.
4. Ca hết giờ chưa kết thúc: bấm Cập nhật máy HS phải thấy lớp/trạng thái/số chưa thu và nút mở đúng ca.
5. Đặt file giả tên công cụ hệ thống cạnh chương trình giáo viên trong thư mục thử cô lập, bấm sửa tường lửa/mở thư mục: chương trình chỉ dùng công cụ thật trong System32.
6. Kiểm tra thanh công cụ 5 nhóm, không trùng Khóa, Cập nhật máy HS trong menu Máy, ngay dưới Cài máy HS.
7. Thu một file thực hành tên chứa dấu nháy đơn, khoảng trắng và tiếng Việt (ví dụ `Bài làm của O'Brien.docx`), bấm **Tải / xem file này**: tải đúng file đó, không báo lỗi cú pháp và không tải nhầm file khác.


## Phần P — v1.12.4: rút mạng khi khóa màn hình, trạng thái khóa cuối tiết, mở khóa tạm thời, Khởi động lại/Tắt máy

Chuẩn bị: cập nhật máy giáo viên và **chỉ 1 máy học sinh cô lập** lên
cùng bản đang thử, máy không chứa dữ liệu thật, dây mạng tháo/cắm lại
được bằng tay. Ghi giờ bắt đầu từng bước rút/cắm mạng để đối chiếu
nhật ký. Giáo viên tự nhớ mật khẩu giáo viên, **không ghi mật khẩu vào
phiếu**; che mã phòng/mật khẩu khi chụp màn hình gửi lại. Đạt trọn
Phần P trên 1 máy mới thử 5–10 máy, rồi cả phòng.

| Bước | Thao tác | Dấu hiệu đạt | Kết quả |
|---|---|---|---|
| P1 | Chưa chọn máy nào trên lưới, mở nhóm **Máy** và xem **bảng trạng thái khóa** của máy thử | **Khởi động lại** và **Tắt máy** mờ, không bấm được khi chưa chọn máy; bảng trạng thái khóa hiện đúng từng mục màn hình/Internet/USB/phần mềm so với máy thật (khóa phần mềm cấm mặc định hiện đang khóa) | ☐ |
| P2 | Chọn đúng máy thử, bấm **Khóa/Chặn** → **Khóa màn hình**, chờ màn hình khóa hiện hẳn | Máy học sinh bị khóa màn hình/phím/chuột; bảng trạng thái khóa báo máy đang khóa màn hình, khớp màn hình thật | ☐ |
| P3 | Rút dây mạng máy học sinh, chờ ít nhất 2 phút, thử gõ phím, di chuột, Alt+Tab trên máy đó | Màn hình vẫn khóa suốt thời gian mất mạng, không tự mở; máy giáo viên thấy máy mất kết nối/ngoại tuyến; nhật ký (**Máy** → **Bảng & nhật ký tiết**) ghi sự kiện ngắt kết nối kèm máy và thời điểm | ☐ |
| P4 | Cắm lại dây mạng, chờ máy kết nối lại trong lưới máy giáo viên | Máy tự kết nối lại đúng phòng/số máy và **vẫn còn khóa màn hình**, không tự mở khi nối lại; nhật ký ghi sự kiện nối lại; bảng trạng thái khóa khớp màn hình thật | ☐ |
| P5 | Mở khóa thường: chọn máy thử, bấm **Khóa/Chặn** → **Mở khóa màn hình** | Chỉ máy thử được mở, dùng bình thường; bảng trạng thái khóa cập nhật hết khóa màn hình | ☐ |
| P6 | Khóa màn hình lại, rút dây mạng, trên máy học sinh nhấn **Ctrl+Alt+Shift+U**, giáo viên gõ sai mật khẩu 1 lần rồi gõ đúng; cắm lại dây mạng | Gõ sai không mở được; gõ đúng mở khóa khẩn cấp ngay cả khi mất mạng; cắm lại máy kết nối lại, bảng trạng thái khóa/nhật ký đồng bộ trạng thái đã mở, không khóa lại oan. Không chụp/ghi mật khẩu | ☐ |
| P7 | Khóa lại màn hình, Internet và USB cho máy thử; mở **bảng trạng thái khóa** và thử thật từng mục trên máy học sinh | Bảng báo đúng cả ba mục đang khóa và khớp thử thật: màn hình khóa, Internet ngoài LAN không vào được, USB lưu trữ không dùng được; mục phần mềm hiện đúng trạng thái mặc định | ☐ |
| P8 | Khi máy thử còn khóa ở P7, thử chuyển **Hồ sơ phòng** sang phòng khác rồi hủy; thử đóng/thoát chương trình giáo viên rồi hủy | Chương trình nhắc còn máy đang khóa trước khi chuyển phòng/đóng; hủy thì ở lại phòng cũ, trạng thái khóa và bảng trạng thái khóa giữ nguyên, máy học sinh không bị mở khóa lặng lẽ | ☐ |
| P9 | Từ **bảng trạng thái khóa**, bấm **mở khóa tạm thời** cho máy thử; dùng thử máy trong lúc tạm mở, rồi chờ hết thời gian/điều kiện tạm mở hiện trên giao diện | Máy dùng được trong lúc tạm mở; bảng hiện rõ đang **mở khóa tạm thời**, không báo như đã mở hẳn; hết tạm mở thì khóa lại đúng mục đã mở tạm thời, các mục khóa khác không đổi | ☐ |
| P10 | Bỏ chọn mọi máy, mở nhóm **Máy**; chọn lại đúng máy thử rồi bấm **Khởi động lại** | Chưa chọn: **Khởi động lại**/**Tắt máy** mờ, không bấm được. Đã chọn: hai nút sáng; máy thử khởi động lại, tự kết nối lại đúng phòng/số máy, bảng trạng thái khóa sau khởi động khớp máy thật, không treo màn hình khóa cũ | ☐ |
| P11 | (Chỉ khi sẵn sàng tắt hẳn máy thử) Chọn máy thử, bấm **Tắt máy** | Máy thử tắt đúng máy đã chọn sau cảnh báo; máy giáo viên thấy máy ngoại tuyến; bật lại máy thì tự kết nối lại đúng phòng/số máy | ☐ |
| P12 | Mở ca thi ngắn trên máy thử, chọn riêng máy đang thi, mở nhóm **Máy** và **Khóa/Chặn**; gửi thêm một lệnh cả phòng | **Khởi động lại**, **Tắt máy**, khóa màn hình và mở Internet/USB lệch trạng thái ca bị mờ/chặn kèm giải thích; lệnh cả phòng tự bỏ qua máy đang thi và báo số máy bị bỏ qua; thu bài/kết thúc ca xong các lệnh dùng lại được | ☐ |

**Không đạt** nếu có bất kỳ dấu hiệu nào sau: rút hoặc cắm lại mạng
làm màn hình tự mở; nhật ký thiếu sự kiện ngắt/nối lại hoặc sai thời
điểm; bảng trạng thái khóa lệch màn hình thật; mở khóa khẩn cấp không
được khi mất mạng; chuyển phòng/đóng chương trình không nhắc máy còn
khóa; mở khóa tạm thời không hiện rõ trạng thái hoặc không khóa lại;
**Khởi động lại**/**Tắt máy** bấm được khi chưa chọn máy hoặc khi máy
đang thi. Ghi số bước P1–P12, phiên bản đang thử, giờ rút/cắm mạng và
ảnh đã che mã phòng/mật khẩu khi báo lỗi.

## Phần Q — v1.12.5: Dọn Desktop giữ thư mục ThiThucHanh_

Chuẩn bị trên 1 máy học sinh cô lập: tạo sẵn trên Desktop hai thư mục
`ThiThucHanh_7A9_thu` và `ThiThucHanh_8A9_thu`, mỗi thư mục có một
file bài làm thử; thêm một file rác và một thư mục rác trên Desktop.
Không dùng bài thi thật cho phần này.

| Bước | Thao tác | Dấu hiệu đạt | Kết quả |
|---|---|---|---|
| Q1 | Chọn máy thử, bấm **Máy** → **Clear Desktop**, đọc hộp xác nhận rồi xác nhận | Hộp xác nhận nêu rõ thư mục `ThiThucHanh_` được giữ nguyên; sau khi dọn, hai thư mục `ThiThucHanh_*` và file bài làm thử bên trong vẫn nguyên trên Desktop, file/thư mục rác đã rời Desktop vào lưu tạm | ☐ |
| Q2 | Kết thúc một ca thực hành ngắn (hoặc giả lập ca đã kết thúc, bài chưa thu), chạy lại **Clear Desktop** | Thư mục `ThiThucHanh_*` của ca vẫn nguyên chỗ, mở được file bài làm để thu lại; không bị dời vào Archive | ☐ |

**Không đạt** nếu bất kỳ thư mục `ThiThucHanh_*` nào bị dời/xóa khỏi
Desktop sau Clear Desktop. Ghi phiên bản đang thử và ảnh Desktop
trước/sau (che mã phòng/mật khẩu) khi báo lỗi.

## Phần R — v1.12.6: giao diện 1366×768, vừa cả phòng, chế độ đơn giản

Chuẩn bị: máy giáo viên mở cửa sổ 1366×768 (hoặc màn hình 1366×768 thật), phòng/Demo có 32–40 máy nếu được.

| # | Việc làm | Kết quả đạt | ☐ |
|---|---|---|---|
| R1 | Nhìn hàng trên cùng | Tên **QLPM-AI** hiện trọn, không bị che thành "QLP"; hàng trên chỉ còn phòng, kết nối, tường lửa, Kết nối/Giơ tay/Cảnh báo, Cài đặt | ☐ |
| R2 | Bấm **Máy** | Thấy **Cài máy HS**, **Cập nhật máy HS**, **Hồ sơ phòng** ở đầu menu; bấm từng mục mở đúng bảng cũ | ☐ |
| R3 | Bấm **Cài đặt** | Thấy **Kết nối Điện thoại**, **Chế độ đơn giản**, **Cỡ chữ lớn** | ☐ |
| R4 | Để **Vừa cả phòng** (mặc định), xem lưới 32 rồi 40 máy | Cả phòng hiện trọn một khung hình, không phải cuộn dọc; thanh dưới hiện "Đang hiện 32/32 máy" / "40/40 máy" và nút Vừa cả phòng đang sáng | ☐ |
| R5 | Kéo thanh trượt số cột rồi bấm **Vừa cả phòng** | Kéo = chỉnh tay đúng số cột; bấm Vừa cả phòng = tự tính lại vừa màn hình | ☐ |
| R6 | Nhìn thẻ máy giơ tay/vi phạm/đang khóa/mất kết nối | Có nhãn chữ **Giơ tay** (cam), **Vi phạm** (đỏ), **Đang khóa** (cam), **Mất kết nối** (xám) kèm viền màu; máy bình thường không có nhãn | ☐ |
| R7 | Bấm **Cảnh báo** rồi **Giơ tay** ở hàng trên | Chỉ hiện máy tương ứng, nút sáng màu, thanh dưới hiện "Đang lọc …: hiện x/y máy" và nút **Bỏ lọc**; bấm Bỏ lọc hiện lại cả phòng | ☐ |
| R8 | Nhấp 1 máy, kéo khoanh chọn vài máy, nhấn Ctrl+A, bấm Bỏ chọn | Thanh lệnh hiện "Đang chọn n máy" kèm Khóa/Trình chiếu/Gửi-Thu/Kiểm tra/Bỏ chọn; Ctrl+A chọn máy đang hiện; Bỏ chọn về cả phòng | ☐ |
| R9 | **Cài đặt > Chế độ đơn giản**, rồi **Hiện đầy đủ** | Đơn giản chỉ còn Khóa/Chặn, Gửi/Thu, Kiểm tra, Trình chiếu; Hiện đầy đủ quay lại đủ nhóm | ☐ |
| R10 | **Cài đặt > Cỡ chữ lớn**, rồi **Cỡ chữ thường** | Chữ/nút/số máy to rõ cho máy chiếu, lưới tự giảm cột không tràn ngang; quay lại cỡ thường như cũ | ☐ |

## Phần S — v1.12.7: Demo 40 máy giống giao diện thật ở 1366×768

Chuẩn bị: máy giáo viên mở cửa sổ/màn hình 1366×768, tiêu đề hiện
**QLPM-AI v1.12.7**. Nếu chưa có máy học sinh kết nối, bấm
**Xem thử Demo · 40 máy mẫu**; nếu đang Live, vào Demo theo huy hiệu
trên tiêu đề rồi bấm huy hiệu lần nữa để quay lại Live sau khi thử.
Che mã phòng/mật khẩu khi chụp màn hình.

| # | Việc làm | Kết quả đạt | ☐ |
|---|---|---|---|
| S1 | Nhìn huy hiệu trên tiêu đề và nhật ký đầu tiên | Huy hiệu ghi **Xem thử Demo · 40 máy mẫu**, dòng phụ/nhật ký nêu cùng giao diện thật, chỉ khác dữ liệu giả, lệnh chỉ mô phỏng | ☐ |
| S2 | Đếm lưới máy, để **Vừa cả phòng** | Đủ 40 máy, 4 dãy × 10, hiện trọn một khung hình 1366×768 không cuộn dọc; thanh dưới ghi Đang hiện 40/40 máy | ☐ |
| S3 | Nhìn các thẻ bất thường | Thấy đủ Giơ tay, Vi phạm, Đang khóa, Đang che màn, Mất kết nối, Chờ điểm danh, đã nộp/chưa nộp; ứng dụng mẫu là Word/Excel/PowerPoint/Scratch/LibreOffice/trình duyệt học tập, không có Python | ☐ |
| S4 | Bấm lọc Giơ tay/Cảnh báo, chọn vài máy, mở Khóa/Chặn | Lọc/thanh lệnh/bảng trạng thái khóa chạy như thật trên dữ liệu mẫu (khóa Internet/USB/phần mềm hiện số máy mẫu) | ☐ |
| S5 | Mở lần lượt Kiểm tra, Lịch phòng, Cập nhật máy HS, Cài máy HS, Kết nối Điện thoại, Trình chiếu, Gửi/Thu, Điểm danh/App đang mở | Cùng panel/nút như thật; chỗ không chạy thật ghi rõ **Demo · dữ liệu giả** (ca thi, QR/PIN, mã ghép nối, tường lửa, file/ảnh màn hình thật), không báo thành công giả như thật | ☐ |
| S6 | Bấm huy hiệu Demo để quay lại Live | Quay đúng phòng/máy thật, layout thật theo phòng giữ nguyên, không còn 40 máy mẫu trong lưới Live | ☐ |
| S7 | (Nếu máy từng mở Demo bản cũ) Mở lại Demo sau khi nâng cấp | Thấy ngay 40 máy/4 dãy, không còn phòng mẫu cũ ít máy do bộ nhớ trình duyệt | ☐ |


## Phần T — v1.12.8–v1.12.9: rà từng panel Demo so với Live ở 1366×768

Chuẩn bị: máy giáo viên mở cửa sổ/màn hình 1366×768, tiêu đề hiện
**QLPM-AI v1.12.10**. Nếu đang Live và có dữ liệu thật, ghi nhớ một tên
đề/ca/học sinh/điểm thật để đối chiếu không bị hiện trong Demo; che mã
phòng/mật khẩu khi chụp màn hình. Bấm huy hiệu để vào Demo, thử lần lượt
từng mục, rồi quay lại Live kiểm tra dữ liệu/form thật còn nguyên.

| # | Việc làm | Kết quả đạt | ☐ |
|---|---|---|---|
| T1 | Từ Live có đề/ca/bài làm thật, chuyển sang Demo rồi mở **Kiểm tra** | Chỉ thấy đề/ca/lớp/học sinh/điểm mẫu ghi rõ Demo; không thấy tên đề/ca/học sinh/điểm/form/mật khẩu/file thật | ☐ |
| T2 | Mở đủ 5 tab Kiểm tra: Ra đề & Ngân hàng, Ca thi, Tổ chức & Thu bài, Chấm bài, Tổng hợp & Phúc khảo | Mỗi tab có bảng/dữ liệu mẫu như bố cục thật (roster, đã nộp/vắng/miễn thi, chấm tự luận/thực hành, phổ điểm/bảng điểm, sửa đáp án/thống kê/lịch sử); nút bấm mô phỏng tại chỗ hoặc báo rõ không đọc/tải file thật, không nút chết | ☐ |
| T3 | Mở **Gửi/Thu** | Thấy đường dẫn gửi/thu mẫu và danh sách file mẫu có nút Gửi từng file; Gửi cả thư mục/Lưu đường dẫn/Làm mới mô phỏng, chọn thư mục thật bị mờ kèm lí do | ☐ |
| T4 | Mở **Cài đặt > Kết nối Điện thoại** | Thấy bố cục đang bật như thật nhưng QR ghi QR mẫu không quét được, PIN/URL ghi mẫu; Bật/Tắt/Đổi PIN/Sửa tường lửa chỉ mô phỏng, sao chép URL mẫu bị chặn | ☐ |
| T5 | Mở **Trình chiếu** | Thấy thanh/trạng thái đang chiếu mẫu (máy đích, H.264/JPEG, fps, âm thanh, khung rớt) ghi rõ Demo; Bắt đầu/Dừng chỉ mô phỏng mẫu, không chiếu/dừng phiên thật | ☐ |
| T6 | Mở Giám sát, Khóa/Chặn, Máy, Cài máy HS, Cập nhật máy HS, Hồ sơ phòng, Lịch phòng, Điểm danh/App đang mở, Điều khiển HD, Thông báo/giao tiếp, Khóa phần mềm & nội dung | Cùng panel/nút như thật, dữ liệu mẫu ghi rõ Demo; nút không chạy thật bị mờ kèm lí do hoặc mô phỏng tại chỗ; Cài máy không hiện mã phòng/mật khẩu thật, Cập nhật không phát gói thật | ☐ |
| T7 | Chuột phải một máy và cả phòng; thử WOL máy ngoại tuyến đã chọn, Gửi cả thư mục, Tắt/Khởi động lại/Dọn Desktop rồi Hủy | Menu/hộp xác nhận ghi rõ Demo; WOL chỉ bật máy ngoại tuyến đã chọn; Enter chỉ kích hoạt nút đang focus, Tab không thoát khỏi hộp thoại | ☐ |
| T8 | Xem nhật ký lớp học trong Demo, làm vài lệnh mô phỏng, rồi quay lại Live | Nhật ký Demo ghi [Demo], tách riêng khỏi nhật ký thật; quay Live không thấy dòng Demo lẫn vào nhật ký thật và dữ liệu/form/ca thật còn nguyên | ☐ |
| T9 | Để **Vừa cả phòng**, mở panel Kiểm tra/Điện thoại/Trình chiếu ở 1366×768 | Lưới 40 máy 4 dãy × 10 không cuộn dọc; panel không tràn ngang, nút/chữ không bị che | ☐ |
| T10 | Đang Live có máy thật, tắt/ngắt Server LAN rồi chờ giao diện tự dò lại | **Từ v1.12.10:** giữ nguyên lưới máy thật gần nhất, làm mờ, băng đỏ “Mất kết nối, dữ liệu lúc HH:MM”, nút lệnh bị khóa, không tự sang Demo; mở lại server thì tự nối lại và mở khóa nút lệnh (xem Phần U) | ☐ |
| T11 | Bật Trình chiếu hoặc Điện thoại LAN thật, vào Demo, rồi quay Live | Trong Demo có cảnh báo phiên thật vẫn chạy ở nền, quay Live để dừng/tắt; không tưởng phiên thật đã tắt | ☐ |
| T12 | Gõ thử vào ô mã phòng/mật khẩu ở Live, vào Demo mở Hồ sơ phòng/Cài máy và drawer điện thoại | Ô nhạy cảm đã bị xóa và khóa; drawer chỉ hiện phòng mẫu, không hiện tên phòng thật | ☐ |
| T13 | Trong Demo mở Điều khiển HD, bấm Khóa máy này/Mở khóa/Hạ tay/Làm mới ảnh/Gửi Esc, chọn máy mẫu bấm Khởi động lại | Mỗi nút có phản hồi mô phỏng tại chỗ; máy mẫu ngoại tuyến rồi tự trực tuyến lại sau khoảng 3 giây | ☐ |
| T14 | Trong Demo sửa điểm danh, xếp/xóa lịch, chuyển tuần/làm mới panel | Điểm danh/lịch mẫu giữ thay đổi trong phiên xem Demo, vẫn ghi rõ không lưu thật | ☐ |


## Phần U — v1.12.10: tên tiếng Việt, mất kết nối Live và ô máy gọn

Chuẩn bị: cập nhật máy giáo viên và 1 máy học sinh cô lập lên v1.12.10,
tiêu đề hiện **QLPM-AI v1.12.10**. Che mã phòng/mật khẩu khi chụp màn hình.

| # | Việc làm | Kết quả đạt | ☐ |
|---|---|---|---|
| U1 | Trên Desktop máy học sinh tạo tệp `Đề thi học kì.docx`, `Bảng điểm lớp.xlsx`, thư mục `ThiThucHanh_7A_x` và `thithuchanh_7a`, rồi chạy **Dọn Desktop** | Chương trình máy học sinh không sập/đứng; hai thư mục ThiThucHanh_ ở lại nguyên chỗ, tệp tiếng Việt được dọn/lưu tạm như tệp thường | ☐ |
| U2 | Đang Live có máy thật, tắt/ngắt Server LAN rồi chờ | Không tự sang Demo; giữ lưới máy thật gần nhất làm mờ, băng đỏ “Mất kết nối, dữ liệu lúc HH:MM”, nút lệnh bị khóa; chỉ nút Kết nối lại ngay/Xem thử Demo bấm được | ☐ |
| U3 | Mở lại Server LAN, chờ tự kết nối; sau đó ngắt lại và tự bấm **Xem thử Demo** trên băng đỏ | Tự nối lại, băng đỏ mất, nút lệnh mở lại; Demo chỉ mở sau cú bấm tự chọn, quay Live khôi phục lưới thật | ☐ |
| U4 | Mở Demo, nhìn từng ô máy; rê chuột và chọn một máy nhiều trạng thái | Không còn nhãn Demo trên từng ô (chỉ ở đầu trang); thường trực tối đa 2 biểu tượng trạng thái, rê chuột/chọn máy mới hiện phần còn lại; chữ trạng thái không chồng nhau | ☐ |
| U5 | Phòng/sơ đồ 32 máy, màn hình 1366×768, bấm **Vừa cả phòng** | Lưới xếp 8 cột × 4 hàng, hiện trọn không cuộn dọc | ☐ |
