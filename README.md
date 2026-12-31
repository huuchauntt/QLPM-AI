# QLPM-AI v1.7.4 (Kiến trúc Rust thuần · 100% Offline)

Mã nguồn **QLPM-AI (v1.7.4)** xây dựng trên nền **Rust** (lõi máy học sinh/máy giáo viên thuần Rust; cửa sổ chương trình máy giáo viên và cửa sổ làm bài kiểm tra trên máy học sinh trên Windows đều nhúng WebView2 qua crate `wry`, cần Microsoft Edge WebView2 Runtime ở cả hai phía) + giao diện **NetSupport School Monitor-First** 100% offline (nhúng CSS nội tuyến, không CDN) kết hợp bảng màu Dashboard 5 màu (`#ffffff`, `#a6d9e5`, `#209fbd`, `#ffd467`, `#fdb666`).

## Kiểm tra lý thuyết và thi thực hành hỗn hợp

Panel **Kiểm tra** hỗ trợ ngân hàng đề Word/text, phát đề đảo riêng từng học sinh, tự lưu/khôi phục, chấm tự động/tự luận, nhật ký vi phạm, sửa đáp án chấm lại, phúc khảo và xuất Excel/CSV. Từ v1.6.0, một ca có thể gồm lý thuyết + thực hành: gửi file dữ liệu vào thư mục riêng của ca thi, cho phép Word/Excel/PowerPoint/Scratch/LibreOffice theo danh sách, khóa Internet/USB/ứng dụng ngoài danh sách, tự sao lưu, hết giờ thu cả thư mục và chỉ xóa bản học sinh sau khi máy giáo viên lưu/kiểm chứng đủ file bắt buộc. Kiểm tra tự động Word/Excel/file thực hành chỉ gợi ý điểm; giáo viên chấm tiêu chí quyết định điểm thực hành cuối rồi cộng với lý thuyết quy đổi. Bản v1.6.3 nối dây cuối: kiểm tra tự động không kết luận được (kể cả file quá lớn) hiện riêng ở hàng đợi chấm và phiếu phúc khảo, cảnh báo ứng dụng còn mở/file khóa hiện cho giáo viên cả khi thu trọn mà không tính là lỗi, thu/xóa thường từ `Desktop\NopBai` không thu/xóa file khóa và giữ file chính khi ứng dụng còn mở, hộp xác nhận nộp nhắc lưu file và đóng Word/Excel/PowerPoint/LibreOffice. Từ v1.7.0 (đợt 4, chỉ máy giáo viên) ngân hàng đề có mức độ/nhãn, tìm kiếm/lọc không dấu, nhân bản theo khối/môn/mức độ, chia sẻ bộ đề giữa các máy giáo viên bằng gói `.qlpmde` mã hóa mật khẩu khi kèm đáp án (gói không kèm đáp án gỡ đáp án thật thành bản nháp), lịch sử sử dụng từng câu gộp nhiều ca, cảnh báo câu quá dễ/quá khó/dấu hiệu đáp án sai, và sao lưu/khôi phục toàn bộ ngân hàng đề + ca thi + bảng điểm bằng gói `.qlpmbk`. Từ v1.8.0 có nhiều ca thi lưu riêng, vắng/miễn thi giữ dòng bảng điểm và chia điểm theo phần đề. Từ v1.9.0, ca chờ mở có **phòng chờ kiểu B** (tab Tổ chức & Thu bài): học sinh ngồi máy tốt bất kỳ tự chọn mã/tên trong danh sách lớp (gợi ý từ điểm danh), xác nhận họ tên + lớp + số máy, tên đã chọn bị khóa trùng; giáo viên gán máy trước/chuyển máy/mở khóa chọn nhầm/đổi vắng-miễn thi song song, đủ xác nhận mới bắt đầu ca đồng loạt, mọi biến cố ghi nhật ký danh tính. Từ v1.10.0, tab Chấm bài có **tải gói bài làm ZIP** (phiếu chấm Excel + thư mục từng học sinh), **phiếu chấm Excel** chấm offline ở nhà rồi **tải phiếu đã chấm lên** xem trước đối chiếu và tổng hợp thang 10 (chặn tải nhầm ca/lớp, vượt điểm, nhập điểm cho vắng; giữ lịch sử cũ/mới), cùng chấm tự luận trên app theo từng câu kèm hướng dẫn chấm và lưu tất cả một lượt. Từ v1.11.0 panel Kiểm tra chia 5 tab Ra đề & Ngân hàng, Ca thi, Tổ chức & Thu bài, Chấm bài, Tổng hợp & Phúc khảo; tab Tổng hợp có phổ điểm Giỏi/Khá/Đạt/Chưa đạt, trung bình, bảng điểm đúng thứ tự lớp và gói phúc khảo cả lớp ZIP. Xem `docs/NGAN_HANG_DE.md`, `docs/KIEM_TRA_THUC_HANH_HON_HOP.md`, `docs/RELEASE_NOTES_v1.11.md` và phiếu thử 1 máy (Phần K cho giao diện 5 tab/phổ điểm/phúc khảo) trước khi dùng cả lớp.

## Cài đặt nhanh chỉ bằng nhấp chuột (khuyến nghị)

1. **Máy giáo viên:** giải nén gói, nhấp đúp **`QLPM_AI_Server.exe`**. Lần đầu, cửa sổ thiết lập hiện ra: thầy đặt **Tên phòng** (ví dụ Phòng Tin học 1) và **Mã phòng do thầy tự chọn** (ít nhất 8 ký tự, ví dụ phongtin1-2026), nhập lại mã để xác nhận rồi bấm **Lưu và mở giao diện giám sát**. Nếu Windows hỏi quyền tường lửa, bấm **Yes** một lần. **Cửa sổ chương trình QLPM-AI** tự mở (tiêu đề kèm tên phòng, có biểu tượng QLPM-AI) — **không mở trình duyệt**. Đóng cửa sổ chỉ ẩn xuống khay hệ thống, máy chủ vẫn chạy nền; **nhấp biểu tượng QLPM-AI ở khay** (góc dưới phải màn hình) hoặc nhấp đúp lại chương trình/lối tắt để hiện lại cửa sổ, **bấm chuột phải** vào biểu tượng để mở menu **Mở giao diện giám sát**, **Tự khởi động khi đăng nhập Windows**, **Sửa tường lửa / Kiểm tra cổng điều khiển** hoặc **Thoát** (chỉ **Thoát** mới dừng hẳn máy chủ). Sau lần chạy đầu tiên, chương trình tự đăng ký **tự khởi động khi thầy đăng nhập Windows** (không cần quyền quản trị, chỉ chạy khay, không bật cửa sổ) và tạo lối tắt **QLPM-AI Máy giáo viên** trên Desktop + Start Menu. Cửa sổ chương trình cần **Microsoft Edge WebView2 Runtime** (có sẵn trên Windows 11 và hầu hết Windows 10 đã cập nhật); máy chưa có, chương trình báo rõ và tạm mở giao diện bằng trình duyệt, máy chủ vẫn chạy ở khay. Giao diện giám sát cũng có nút **Sửa tường lửa** và hiện trạng thái tường lửa; nếu máy học sinh quét thấy phòng nhưng không hiện trong lưới, thầy bấm nút này rồi bấm **Yes** khi Windows hỏi quyền. Nếu một bản QLPM-AI cũ vẫn đang chạy ở khay hệ thống, nhấp đúp bản mới sẽ hỏi thầy có muốn dừng bản cũ và khởi động lại bằng bản mới không, thầy chọn **Yes**. Đóng cửa sổ chương trình không dừng máy chủ; không còn cửa sổ đen phải giữ mở.
2. **Máy học sinh:** sao chép cả thư mục gói sang máy học sinh (cùng mạng LAN), nhấp đúp **`CaiDat_QLPM_AI.exe`**, bấm **Yes** khi Windows hỏi quyền quản trị.
3. Bấm **Quét phòng**, nhấp chọn đúng **Tên phòng** trong danh sách, nhập **Mã phòng** thầy đã đặt, nhập mật khẩu giáo viên (từ 10 ký tự, hiện dấu *) hai lần. Phím **Tab** chuyển ô, **Enter** bấm nút chính.
4. Bấm **Kiểm tra kết nối** để xem chẩn đoán từng bước bằng tiếng Việt, hoặc bấm **Cài đặt** luôn. Bước 1-3 là kết nối chẩn đoán của bộ cài, chưa phải agent thật; bộ cài chỉ báo **Cài đặt thành công và kết nối tốt** ở Bước 4 khi agent MayTram thật đã xác thực, hiện biểu tượng QLPM-AI ở khay hệ thống máy học sinh và máy phải hiện trong lưới máy giáo viên. Địa chỉ máy giáo viên đã chọn được lưu làm dự phòng nếu lần sau dò phòng qua UDP không được.
5. Quay lại máy giáo viên kiểm tra máy học sinh đã hiện trong lưới màn hình.
6. **Gỡ cài đặt:** nhấp đúp `CaiDat_QLPM_AI.exe`, nhập mật khẩu giáo viên, bấm **Gỡ cài đặt**.
7. **Đổi mã phòng:** nếu máy giáo viên đặt mã phòng mới, máy học sinh đã cài bằng mã cũ sẽ không kết nối nữa và phải cài lại bằng mã mới; cửa sổ cài đặt và nút Kiểm tra kết nối sẽ báo rõ điều này.


### Máy giáo viên: tự khởi động, lối tắt và nhiều phòng

- **Tự khởi động khi đăng nhập:** sau lần thiết lập/chạy đầu tiên, QLPM-AI tự đăng ký khởi động cùng tài khoản Windows của thầy (chỉ khay hệ thống, không bật cửa sổ, **không cần quyền quản trị** mỗi lần đăng nhập; quyền quản trị chỉ cần một lần lúc thiết lập tường lửa). Từ tiết sau thầy đăng nhập Windows là máy chủ đã chạy nền, máy học sinh tự kết nối; thầy nhấp biểu tượng khay để mở cửa sổ giám sát.
- **Lối tắt:** chương trình tạo lối tắt **QLPM-AI Máy giáo viên** trên **Desktop** và trong **Start Menu**; nhấp đúp lối tắt để mở cửa sổ giám sát (nếu máy chủ đang chạy nền, lối tắt hiện lại cửa sổ của bản đang chạy, không chạy bản thứ hai).
- **Bật/tắt tự khởi động:** bấm chuột phải vào biểu tượng QLPM-AI ở khay hệ thống máy giáo viên để mở menu, chọn **Tự khởi động khi đăng nhập Windows** (có dấu ✓ khi đang bật). Nhấp chuột trái vào biểu tượng là hiện lại cửa sổ giám sát. Tắt rồi thì chương trình không tự bật lại sau các lần chạy tay; muốn dùng lại chỉ cần chọn lại mục này trong menu. Lưu ý quy tắc này chỉ ở máy giáo viên: ở máy học sinh vẫn phải **Ctrl + Shift + nhấp chuột** vào biểu tượng khay mới mở trạng thái/menu, nhấp thường không mở gì để học sinh không tự tắt/gỡ.
- **Dạy nhiều phòng (hồ sơ phòng):** trong giao diện giám sát bấm **🏫 Hồ sơ phòng**, tạo hồ sơ cho từng phòng (tên phòng + mã phòng riêng, nhập mã hai lần). Phòng hiện tại (ví dụ Phòng Tin học 1) tự thành hồ sơ đầu tiên. Khi sang phòng khác, thầy chỉ cần **bấm tên phòng** trong danh sách và xác nhận: chương trình chuyển phòng ngay, **không cần khởi động lại**; máy học sinh của phòng cũ ngắt kết nối, máy học sinh của phòng mới (đã cài đúng tên phòng + mã phòng đó) tự dò thấy phòng và kết nối. Bộ cài máy học sinh khi **Quét phòng** chỉ thấy phòng đang được chọn. Mã phòng không lưu dạng gốc và không hiện lại; đổi tên phòng thì nhập lại mã phòng kèm xác nhận, xóa phòng có hộp xác nhận trước khi xóa.
- Hồ sơ phòng lưu trong `teacher_rooms.conf` cạnh `QLPM_AI_Server.exe` (chỉ chứa tên phòng + khóa dẫn xuất từ mã phòng). Thầy sao lưu/di chuyển thư mục chương trình thì mang theo tệp này để giữ các phòng.

PowerShell/dòng lệnh và MSI im lặng chỉ dành cho triển khai hàng loạt nâng cao, xem hướng dẫn cài đặt.

## Thay đổi bảo mật cài đặt ở v1.1.1
- **Không còn bí mật mặc định:** `ROOM` là secret phòng dài **>= 24 ký tự do server giáo viên sinh**, mật khẩu gỡ/khóa **>= 10 ký tự**; bộ cài và MSI **thất bại** nếu thiếu/yếu. Với **MSI (`QLPM-AI-Student-v1.1.1.msi`)**, bí mật **chỉ được truyền qua `PARAMSFILE`** (truyền thẳng `ROOM=`/`PASSWORD=` trên dòng lệnh `msiexec` bị chặn để tránh lộ mật khẩu và lỗi ký tự `"`/`\`).
- **Hash mật khẩu PBKDF2-HMAC-SHA256 600.000 vòng**, muối ngẫu nhiên mật mã 16 byte (BCryptGenRandom), định dạng có phiên bản; hash cũ vẫn xác thực được để nâng cấp dần.
- **Cấu hình tách hai file:** `agent_config.conf` (không bí mật) và `agent_secret.conf` (secret phòng + hash). ACL `SYSTEM`/`Administrators` toàn quyền, `Users` chỉ đọc/không sửa-xóa được. *Tồn dư đã biết:* agent chạy trong phiên đăng nhập học sinh nên tài khoản học sinh vẫn đọc được file secret; muốn giấu hẳn cần lõi Windows Service + helper theo phiên giao tiếp IPC (chưa làm). Học sinh có quyền Admin cục bộ vẫn can thiệp được hệ thống — QLPM-AI không hứa hẹn chống quản trị viên cục bộ.
- **Tự khởi động:** Scheduled Task `QLPM_MayTram_AutoStart` (ONLOGON, nhóm `Users`, quyền cao nhất khả dụng) kèm HKLM Run dự phòng, chống chạy trùng bằng mutex theo phiên; bộ cài xác minh agent thật đã kết nối trước khi báo thành công.
- **Gỡ cài đặt có xác thực và hoàn nguyên:** gỡ bằng `CaiDat_QLPM_AI.exe --uninstall` (hỏi mật khẩu) hoặc `msiexec /x ... PARAMSFILE=...`; gỡ không mật khẩu qua Apps and Features bị chặn trừ cờ quản trị tường minh `QLPM_ADMIN_FORCE_UNINSTALL=1`. Khi gỡ: dừng agent/watchdog, xóa task/Run key/firewall/config/secret, hoàn nguyên policy trình duyệt, Fast Startup, hibernate, WOL từ bản sao lưu lúc cài; `Archive` chỉ xóa khi chọn `--purge-archive`/`PURGEARCHIVE=1`.
- **Nâng cấp/repair:** dừng agent hai lớp (`StopAgentImmediate` trước `InstallValidate` + `StopAgentBeforeInstallFiles` quyền SYSTEM trước `InstallFiles`) trước khi thay file; không truyền `PARAMSFILE` thì giữ nguyên secret + mật khẩu cũ, truyền mới thì áp dụng mới. Bước bắt buộc thất bại thì bộ cài thoát mã lỗi kèm `provisioning.log`, không báo thành công giả. `--dry-run` tuyệt đối không ghi/xóa file.
- **Firewall máy học sinh:** bỏ rule TCP inbound; chỉ mở UDP discovery `remoteip=LocalSubnet` (`profile=any`) vì agent tự kết nối ra máy giáo viên.
- Trước khi triển khai cả phòng, thử trọn vòng cài → đăng nhập lại → nâng cấp/repair → gỡ sai mật khẩu → gỡ đúng mật khẩu → cài lại trên **1 máy cô lập** đúng loại tài khoản học sinh của phòng.

## Điểm mới ở v1.1.1 (Lõi Windows thật, Cửa sổ WebView2 & Triển khai 30–50 máy)
- **Chụp màn hình GDI thật + JPEG thuần Rust:** `capture.rs` (`StretchBlt`/`GetDIBits`) + `jpeg.rs` (Baseline DCT ITU-T T.81). Lưới phòng dùng ảnh gọn **JPEG ~320×180** (mỗi 2–3 giây, 3–10 cột + nút **Vừa 40 máy 4×10**); nhấp đúp 1 máy tự nâng riêng máy đó lên **HD JPEG ~1280×720** kèm điều khiển chuột/phím từ xa qua `SetStreamMode`/`RemoteInput` và trả về thumbnail khi đóng modal (vẫn giữ fallback BMP 160×90).
- **Thực thi lệnh Windows thật (ẩn console):** `win_os.rs` (`FreeConsole()`, `CREATE_NO_WINDOW`) tự nhận `%COMPUTERNAME%` và địa chỉ MAC thật (phục vụ WOL), dùng đúng `%USERPROFILE%\Desktop`, `Desktop\BaiTap`, `Desktop\NopBai`, và lưu rác `Clear Desktop` ra ngoài tại `%LOCALAPPDATA%\QLPM-AI\Archive\clear_<ts>\`.
- **Khóa màn hình Win32 + Watchdog:** `screen_lock.rs` khóa topmost + hook phím hệ thống `WH_KEYBOARD_LL` (**không chạm `DisableTaskMgr`**), scale DPI cả màn phủ khóa lẫn hộp thoại mở khóa khẩn cấp cục bộ **`Ctrl+Alt+Shift+U`** + mật khẩu giáo viên (PBKDF2). Nếu `MayTram.exe` bị tắt, `--watchdog` tự chạy lại sau 1 giây và đẩy cảnh báo đỏ `TamperAttempt` (`watchdog_restart`) lên máy GV & ghi `logs\violations_YYYY-MM-DD.csv`.
- **Điểm danh theo tiết, Giơ tay & Lưu sơ đồ theo phòng:** Nút **`🪪 Điểm danh HS`** (bắt buộc nhập Họ tên/Lớp, lưu theo `(room, date, period, machine_id)` tại `server_data\DiemDanh\`), bong bóng số máy/giơ tay (`classroom_ui.rs`), sơ đồ dãy/số máy lưu riêng từng phòng tại `server_data\layouts\<phòng>-<hash>.json`.
- **Gửi bài 3 chế độ & Thu bài kiểm tra 2 pha an toàn:** Gửi 1 tệp (≤16 MB) hoặc cả thư mục (≤500 tệp, ≤64 MB, ≤15 MB/tệp); thu bài về `server_data\BaiDaThu\<phòng>\<ngày>\<giờ>_<máy>\` (chế độ kiểm tra chỉ xóa đúng các tệp khớp kích thước + **SHA-256** qua handle mở chỉ-đọc `FILE_SHARE_READ`).
- **Giao diện 100% offline + Bộ cài im lặng `.msi`:** Gỡ hoàn toàn phụ thuộc Tailwind CDN (nhúng CSS nội tuyến `#qlpm-offline-css`) và đóng gói **WiX v5 `.msi`** (`QLPM-AI-Student-v1.1.1.msi`) để triển khai hàng loạt qua `msiexec /qn PARAMSFILE=...`.

## Cấu trúc Workspace
- `crates/common` (`qlpm-common`): Giao thức nhị phân TCP mã hóa **ChaCha20-Poly1305 AEAD** (`crypto.rs`, `wire.rs`: hỗ trợ capability negotiation tương thích ngược cho `DeleteCollectedFiles`), băm mật khẩu PBKDF2-HMAC-SHA256 600.000 vòng (`password.rs`), gói **Wake-on-LAN 102 byte** (`wol.rs`), và LAN UDP Discovery Beacon (`discovery.rs`).
- `crates/agent` (`MayTram`): Phần mềm Máy Học Sinh chạy ngầm cùng Windows + Watchdog (`safeguard.rs`, `coccoc_lock.rs`, `usb_lock.rs`, `screen_lock.rs`, `classroom_ui.rs`, `remote_input.rs`, `actions.rs`, `win_os.rs`, `capture.rs`, `jpeg.rs`, `net_client.rs`, `config.rs`, `tray.rs`).
- `crates/installer` (`CaiDat_QLPM_AI`) & `installer/wix/QLPM-AI-Student.wxs`: Bộ cài máy học sinh GUI/CLI hỗ trợ `--quiet`/`-q`, `--dry-run`, `--params-file`, `--maytram-src`, `--purge-archive`, gọi công cụ OS qua `%SystemRoot%\System32\`, biến môi trường `$env:` cho PowerShell, sao lưu/hoàn nguyên trạng thái hệ thống và đóng gói `.msi` bằng WiX v5.
- `crates/teacher-core` (`QLPM_AI_Server`): Máy chủ LAN TCP/UDP, cầu nối HTTP/1.1 API (`http_api.rs`, xác thực `X-QLPM-Token` 32 byte + kiểm `Host`/`Origin`), cửa sổ chương trình Windows nhúng **WebView2** (`win_ui.rs`, crate `wry`), hồ sơ nhiều phòng (`rooms.rs`), tường lửa (`firewall.rs`), điểm danh/nhật ký tiết (`records.rs`) và nhật ký vi phạm theo ngày CSV UTF-8 BOM (`violation_log.rs`).
- `teacher-ui/dist/index.html`: Giao diện **QLPM-AI v1.1.1** (Monitor-First NetSupport School + 5 màu Dashboard, **100% offline, 0 CDN**).

## Kiểm thử & Chạy thử nhanh
```bash
cargo test --workspace
```

Chạy thử Server Giáo viên bằng dòng lệnh cho kỹ thuật viên (giao diện nội bộ tại `http://127.0.0.1:8787`; cách dùng chính là nhấp đúp `QLPM_AI_Server.exe` mở cửa sổ chương trình):
```bash
cargo run -p qlpm-teacher -- --serve --http-port 8787
```

Kiểm tra tự động Máy Học Sinh:
```bash
cargo run -p qlpm-agent -- --selftest
```

## Build & Triển khai trên Windows 10/11
Xem chi tiết trong [BUILD_WINDOWS.md](BUILD_WINDOWS.md), [Hướng dẫn Cài đặt & Sử dụng](docs/HUONG_DAN_CAI_DAT_VA_SU_DUNG.md) và [Giới thiệu Chức năng & Quy trình](docs/GIOI_THIEU_CHUC_NANG_VA_QUY_TRINH.md).

> **Lưu ý:** Các phần nâng cao còn lại (trình chiếu màn hình GV, chiếu bài bạn, giao diện điện thoại QR/PIN, lịch đặt phòng máy, tạo câu hỏi AI, Game 3D, sổ điểm vnEdu/SMAS) dự kiến triển khai ở **v1.2+**. Trước khi cài toàn phòng 30–50 máy, hãy thử thực tế bản v1.1.1 trên 1 máy GV + 1 máy HS cô lập Windows 10/11 trọn vòng cài/nâng cấp/gỡ/cài lại.


## Kiểm tra máy học sinh đã cài QLPM-AI bằng nhấp chuột

- Nhìn **khay hệ thống** góc dưới phải màn hình: biểu tượng QLPM-AI hiện trạng thái đã kết nối/chưa kết nối máy giáo viên. Chỉ **Ctrl + Shift + nhấp chuột** vào biểu tượng mới mở xem trạng thái/menu; nhấp chuột thường không mở gì. Menu gồm Trạng thái kết nối, Kiểm tra kết nối, Mở nhật ký, Gỡ cài đặt (cần mật khẩu giáo viên). Học sinh không tự tắt/gỡ được nếu không có mật khẩu.
- Mở **Start Menu** hoặc **Desktop**, nhấp lối tắt **QLPM-AI Máy học sinh** để xem trạng thái.
- Mở **Settings > Apps > Installed apps** (Apps & Features), tìm **QLPM-AI — Quản lý phòng máy (máy học sinh)** để kiểm tra đã cài hoặc gỡ cài đặt bằng chuột.

## Cập nhật 30/12/2026 — Mã phòng 4 ký tự, tự vào, xóa máy thu hồi

- Mã phòng mới gồm **đúng 4 ký tự** chữ/số (ví dụ `A1B2`). Phòng cũ mã dài vẫn chạy; khi sửa/tạo phòng mới phải đặt mã 4 ký tự.
- Cài máy học sinh: chọn đúng tên phòng trong danh sách quét (phòng trùng tên phân biệt bằng tên máy giáo viên + địa chỉ IP), nhập mã phòng 4 ký tự, bấm Cài đặt. Đúng phòng, đúng mã là tự kết nối, không cần thầy phê duyệt, không nhập mã ghép nối, không gõ mật khẩu giáo viên tại máy học sinh.
- Máy học sinh chỉ nhận **bản băm** mật khẩu giáo viên đã niêm phong để kiểm tra khi gỡ cài đặt/mở khóa khẩn cấp; mật khẩu gốc không rời máy giáo viên. Đổi mật khẩu chỉ ghi nhật ký thời điểm/số máy đã cập nhật, không ghi mật khẩu cũ hay mới.
- Sai mã phòng nhiều lần từ một máy sẽ bị tạm khóa gia nhập 5 phút (chống dò mã).
- Mỗi lần cài máy học sinh tạo một khóa thiết bị riêng. Thầy chuột phải vào máy > **Xóa máy này khỏi phòng (thu hồi)**: máy bị ngắt ngay, khóa cũ bị chặn kể cả đổi tên/IP/khởi động lại; muốn vào lại phải cài lại và nhập đúng mã phòng. Xóa không gỡ cài đặt trên máy học sinh.
- Mã ghép nối 6 số cũ vẫn dùng được như cách dự phòng, không còn bắt buộc.
