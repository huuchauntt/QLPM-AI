# QLPM-AI v1.1.1 (Kiến trúc Rust thuần · 100% Offline)

Mã nguồn **QLPM-AI (v1.1.1)** xây dựng trên nền **Rust** (lõi máy học sinh/máy giáo viên thuần Rust; riêng cửa sổ chương trình máy giáo viên trên Windows nhúng WebView2 qua crate `wry`, cần Microsoft Edge WebView2 Runtime) + giao diện **NetSupport School Monitor-First** 100% offline (nhúng CSS nội tuyến, không CDN) kết hợp bảng màu Dashboard 5 màu (`#ffffff`, `#a6d9e5`, `#209fbd`, `#ffd467`, `#fdb666`).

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
- **Không còn bí mật mặc định:** `ROOM` là secret phòng dài **>= 24 ký tự do server giáo viên sinh**, mật khẩu gỡ/khóa **>= 10 ký tự**; bộ cài và MSI **thất bại** nếu thiếu/yếu. Cách truyền khuyến nghị là file tham số `PARAMSFILE`/`--params-file` (bộ cài đọc rồi xóa, bí mật không nằm trên dòng lệnh); truyền `ROOM=`/`PASSWORD=` qua dòng lệnh vẫn chạy nhưng lộ trong danh sách tiến trình lúc cài.
- **Hash mật khẩu PBKDF2-HMAC-SHA256 600.000 vòng**, muối ngẫu nhiên mật mã 16 byte (BCryptGenRandom), định dạng có phiên bản; hash cũ vẫn xác thực được để nâng cấp dần.
- **Cấu hình tách hai file:** `agent_config.conf` (không bí mật) và `agent_secret.conf` (secret phòng + hash). ACL `SYSTEM`/`Administrators` toàn quyền, `Users` chỉ đọc/không sửa-xóa được. *Tồn dư đã biết:* agent chạy trong phiên đăng nhập học sinh nên tài khoản học sinh vẫn đọc được file secret; muốn giấu hẳn cần lõi Windows Service + helper theo phiên giao tiếp IPC (chưa làm). Học sinh có quyền Admin cục bộ vẫn can thiệp được hệ thống — QLPM-AI không hứa hẹn chống quản trị viên cục bộ.
- **Tự khởi động:** Scheduled Task `QLPM_MayTram_AutoStart` (ONLOGON, nhóm `Users`, quyền cao nhất khả dụng) kèm HKLM Run dự phòng, chống chạy trùng bằng mutex theo phiên; bộ cài xác minh agent thật đã kết nối trước khi báo thành công.
- **Gỡ cài đặt có xác thực và hoàn nguyên:** gỡ bằng `CaiDat_QLPM_AI.exe --uninstall` (hỏi mật khẩu) hoặc `msiexec /x ... PARAMSFILE=...`; gỡ không mật khẩu qua Apps and Features bị chặn trừ cờ quản trị tường minh `QLPM_ADMIN_FORCE_UNINSTALL=1`. Khi gỡ: dừng agent/watchdog, xóa task/Run key/firewall/config/secret, hoàn nguyên policy trình duyệt, Fast Startup, hibernate, WOL từ bản sao lưu lúc cài; `Archive` chỉ xóa khi chọn `--purge-archive`/`PURGEARCHIVE=1`.
- **Nâng cấp/repair:** dừng agent trước khi thay file; không truyền `ROOM`/`PASSWORD` thì giữ nguyên secret + mật khẩu cũ, truyền mới thì áp dụng mới. Bước bắt buộc thất bại thì bộ cài thoát mã lỗi kèm `provisioning.log`, không báo thành công giả. `--dry-run` tuyệt đối không ghi/xóa file.
- **Firewall máy học sinh:** bỏ rule TCP inbound; chỉ UDP discovery `remoteip=LocalSubnet` (Private/Domain) vì agent tự kết nối ra máy giáo viên.
- Trước khi triển khai cả phòng, thử trọn vòng cài → đăng nhập lại → nâng cấp/repair → gỡ sai mật khẩu → gỡ đúng mật khẩu → cài lại trên **1 máy cô lập** đúng loại tài khoản học sinh của phòng.

## Điểm mới ở v1.1 (Lõi Windows thật & Triển khai 30–50 máy)
- **Chụp màn hình GDI thật + JPEG thuần Rust:** `capture.rs` (`StretchBlt`/`GetDIBits`) + `jpeg.rs` (Baseline DCT ITU-T T.81). Lưới phòng dùng ảnh gọn **JPEG ~320×180** (mỗi 2–3 giây); nhấp đúp 1 máy tự nâng riêng máy đó lên **HD JPEG ~1280×720** (~700–800 ms) qua `SetStreamMode` và trả về thumbnail khi đóng modal (vẫn giữ fallback BMP 160×90).
- **Thực thi lệnh Windows thật (ẩn console):** `win_os.rs` (`FreeConsole()`, `CREATE_NO_WINDOW`) tự nhận `%COMPUTERNAME%` và địa chỉ MAC thật (phục vụ WOL), dùng đúng `%USERPROFILE%\Desktop`, `Desktop\BaiTap`, `Desktop\NopBai`, và lưu rác `Clear Desktop` ra ngoài tại `%LOCALAPPDATA%\QLPM-AI\Archive\clear_<ts>\`.
- **Khóa màn hình Win32 + Watchdog cho máy HS có quyền Admin:** `screen_lock.rs` khóa topmost + hook phím hệ thống `WH_KEYBOARD_LL` (**không chạm `DisableTaskMgr`**), mở khóa khẩn cấp cục bộ bằng `Ctrl+Alt+Shift+U` + mật khẩu giáo viên (xác thực PBKDF2). Nếu `MayTram.exe` bị tắt, `--watchdog` tự chạy lại sau 1 giây và đẩy cảnh báo đỏ `TamperAttempt` (`watchdog_restart`) lên máy GV & ghi `violations_live.csv`.
- **Điểm danh HS & Lưu sơ đồ trên server:** Nút **`🪪 Điểm danh HS`** (`RequestCheckIn` → hộp thoại WinForms → `StudentCheckIn`); sơ đồ dãy/số máy lưu bền vững tại `server_data/room_layout.json` (`GET`/`POST /api/layout`).
- **Giao diện 100% offline + Bộ cài im lặng `.msi`:** Gỡ hoàn toàn phụ thuộc Tailwind CDN (nhúng CSS nội tuyến `#qlpm-offline-css`) và đóng gói **WiX v5 `.msi`** (`QLPM-AI-Student-v1.1.1.msi`) để triển khai hàng loạt qua `msiexec /qn PARAMSFILE=...`.

## Cấu trúc Workspace
- `crates/common` (`qlpm-common`): Giao thức khung tin nhắn (`ToAgentCommand`, `SafetyViolationEvent`, `ViolationCategory::TamperAttempt`, `ClearDesktopOptions`, `PowerAction`), giao thức nhị phân TCP (`wire.rs`: thêm `StudentCheckIn`, `SetStreamMode`, `RequestCheckIn`), băm mật khẩu PBKDF2-HMAC-SHA256 600.000 vòng, muối CSPRNG (`password.rs`), gói **Wake-on-LAN 102 byte** (`wol.rs`), và LAN UDP Discovery Beacon (`discovery.rs`).
- `crates/agent` (`MayTram`): Phần mềm Máy Học Sinh chạy ngầm cùng Windows + Watchdog (`--watchdog` / `--worker` / `--selftest` / `--connect` / `--discover` / `--dry-run-os` / `--live-loop` / `--tamper-alert`):
  - `safeguard.rs`: **Always-On SafeGuard** quét nền mỗi 1,2 giây (cooldown 10 giây, `kill_pid`), chặn từ khóa nhạy cảm/18+/bạo lực, giả lập chơi game (BlueStacks, LDPlayer, Nox, MEmu, GameLoop, MuMu) và 4 game (Roblox, Garena, Mini World, Minecraft + lọc thông minh `javaw.exe`).
  - `coccoc_lock.rs`: **Khóa Cốc Cốc 4 lớp** (Policy Registry `BackgroundModeEnabled=0`, `DnsOverHttpsMode="off"`, `QuicAllowed=0`, `URLBlocklist`; Firewall TCP+UDP trừ LAN với subnet `AUTO`; diệt cây tiến trình `browser.exe`; hoàn nguyên sạch `rollback_firewall_lock`).
  - `screen_lock.rs`: Khóa màn hình Win32 topmost + hook `WH_KEYBOARD_LL` (không khóa Task Manager) + mở khóa khẩn cấp `Ctrl+Alt+Shift+U`.
  - `actions.rs` & `win_os.rs`: Mở/Tắt ứng dụng từ xa, tắt hết ứng dụng toàn phòng, **Clear Desktop an toàn** (chuyển rác ra `Archive` có hỗ trợ copy cross-drive), Gửi file vào `Desktop\BaiTap`, Thu bài từ `Desktop\NopBai` (giới hạn 500 MB), điểm danh HS (WinForms), và Tắt/Khởi động lại máy.
  - `capture.rs`, `jpeg.rs` & `net_client.rs`: Chụp màn hình GDI → JPEG 320×180 / HD 1280×720 (fallback BMP), truyền nhị phân TCP/UDP tự động kết nối lại.
  - `config.rs`: Cấu hình bền vững tách file không bí mật/`agent_secret.conf`, fail-closed khi secret phòng ngắn/mặc định cũ hoặc hash rỗng.
- `crates/installer` (`CaiDat_QLPM_AI`) & `installer/wix/QLPM-AI-Student.wxs`: Bộ cài máy học sinh hỗ trợ `--quiet`/`-q`, `--dry-run` (không ghi file), `--params-file`, `--maytram-src`, `--purge-archive`, tự sao chép `MayTram.exe`, ghi cấu hình tách secret, đăng ký duy nhất Scheduled Task chạy `--watchdog --config`, ACL, Firewall UDP LocalSubnet, bật WOL kèm sao lưu/hoàn nguyên trạng thái hệ thống, gỡ có xác thực mật khẩu và đóng gói `.msi` bằng WiX v5.
- `crates/teacher-core` (`QLPM_AI_Server`): Máy chủ LAN TCP/UDP, cầu nối HTTP/1.1 API (`http_api.rs`: `/api/info`, `/api/stations`, `/api/thumb/<id>`, `/api/violations`, `/api/layout`, `/api/rooms` hồ sơ nhiều phòng chuyển không cần khởi động lại, `/api/action/stream-mode`, `/api/action/checkin`...), hồ sơ phòng bền vững (`rooms.rs`, `teacher_rooms.conf` cạnh chương trình, chỉ lưu khóa dẫn xuất), tự khởi động HKCU + lối tắt Desktop/Start Menu (`autostart.rs`, không cần quyền quản trị), lưu `server_data/room_layout.json` nguyên tử và **Nhật ký vi phạm tự động** CSV UTF-8 BOM (`violation_log.rs`).
- `teacher-ui/dist/index.html`: Giao diện **QLPM-AI v1.1** (Monitor-First NetSupport School + 5 màu Dashboard, **100% offline, 0 CDN**).

## Kiểm thử & Chạy thử nhanh
```bash
cargo test --workspace
```

Chạy thử Server Giáo viên bằng dòng lệnh cho kỹ thuật viên (giao diện nội bộ tại `http://127.0.0.1:8787`; cách dùng chính là nhấp đúp `QLPM_AI_Server.exe` mở cửa sổ chương trình):
```bash
cargo run -p qlpm-teacher -- --serve --http-port 8787  # secret phòng do server sinh; xem hướng dẫn server
```

Kiểm tra tự động Máy Học Sinh:
```bash
cargo run -p qlpm-agent -- --selftest
```

## Build & Triển khai trên Windows 10/11
Xem chi tiết trong [BUILD_WINDOWS.md](BUILD_WINDOWS.md), [Hướng dẫn Cài đặt & Sử dụng](docs/HUONG_DAN_CAI_DAT_VA_SU_DUNG.md) và [Giới thiệu Chức năng & Quy trình](docs/GIOI_THIEU_CHUC_NANG_VA_QUY_TRINH.md).

> **Lưu ý:** Khóa/mở USB lưu trữ (chính sách Windows + `USBSTOR` khi có quyền, hoàn nguyên khi mở khóa/gỡ cài; USB đã cắm từ trước có thể cần rút/cắm lại), chọn thư mục gửi/thu bài nhớ lựa chọn và thu bài kiểm tra hai pha (chỉ xóa bài trên máy học sinh sau khi máy giáo viên kiểm chứng đủ) đã có lõi thật — xem `docs/HUONG_DAN_CAI_DAT_VA_SU_DUNG.md` mục 3.10, bắt buộc thử trên 1 máy Windows thật trước khi dùng cả phòng. Các phần nâng cao còn lại (trình chiếu màn hình GV, chiếu bài bạn, che màn, Tauri 1-click app, tạo câu hỏi AI, Game 3D, sổ điểm vnEdu/SMAS) dự kiến triển khai ở **v1.2**. Trước khi cài toàn phòng 30–50 máy, hãy thử thực tế bản v1.1.1 trên 1 máy GV + 1 máy HS cô lập Windows 10/11 trọn vòng cài/nâng cấp/gỡ/cài lại trước khi triển khai cả phòng.


## Kiểm tra máy học sinh đã cài QLPM-AI bằng nhấp chuột

- Nhìn **khay hệ thống** góc dưới phải màn hình: biểu tượng QLPM-AI hiện trạng thái đã kết nối/chưa kết nối máy giáo viên. Chỉ **Ctrl + Shift + nhấp chuột** vào biểu tượng mới mở xem trạng thái/menu; nhấp chuột thường không mở gì. Menu gồm Trạng thái kết nối, Kiểm tra kết nối, Mở nhật ký, Gỡ cài đặt (cần mật khẩu giáo viên). Học sinh không tự tắt/gỡ được nếu không có mật khẩu.
- Mở **Start Menu** hoặc **Desktop**, nhấp lối tắt **QLPM-AI Máy học sinh** để xem trạng thái.
- Mở **Settings > Apps > Installed apps** (Apps & Features), tìm **QLPM-AI — Quản lý phòng máy (máy học sinh)** để kiểm tra đã cài hoặc gỡ cài đặt bằng chuột.
