//! Binary-safe, zero-dependency wire codec for Teacher <-> Student LAN TCP communication.
//! Supports real binary file transfer, real screen thumbnail bytes, remote control, and SafeGuard alerts.

use crate::crypto::{aead_open, aead_seal, hex_encode, hmac_sha256};
use crate::protocol::{read_frame, write_frame};
use std::io::{Read, Write};

pub use crate::protocol::validate_machine_id;

/// Giới hạn văn bản cho các gói tương tác lớp học (StudentEvent / RemoteInput
/// text / SetBubble / ShowMessage). Kiểm tra ở cả encode phía gửi (agent tự
/// cắt/kiểm tra trước) lẫn decode: gói vượt giới hạn bị từ chối, không cắt cụt
/// âm thầm.
pub const MAX_STUDENT_EVENT_TEXT_CHARS: usize = 500;
pub const MAX_REMOTE_INPUT_TEXT_CHARS: usize = 500;
pub const MAX_MACHINE_NUMBER_CHARS: usize = 20;
pub const MAX_SHOW_MESSAGE_TITLE_CHARS: usize = 120;
pub const MAX_SHOW_MESSAGE_TEXT_CHARS: usize = 1000;
pub const MAX_USB_LOCK_ERROR_CHARS: usize = 512;
/// Giới hạn danh sách tệp xóa sau thu bài kiểm tra (pha 2): số tệp và độ
/// dài từng đường dẫn tương đối. Vượt giới hạn thì gói bị từ chối khi
/// decode, agent không xóa gì cả.
pub const MAX_DELETE_COLLECTED_FILES: usize = 10_000;
pub const MAX_DELETE_RELATIVE_PATH_CHARS: usize = 1024;

/// Cờ khả năng agent quảng bá ở cuối khung `Hello` (u32 big-endian nối
/// sau trường `proof`, xem `encode_hello_with_capabilities`). Agent cũ
/// không có 4 byte này nên teacher mới coi khả năng = 0; teacher cũ bỏ
/// qua byte thừa sau `proof` (decode Hello không kiểm tra byte thừa)
/// nên agent mới vẫn kết nối được với teacher cũ. Cờ không nằm trong
/// proof để giữ tương thích hai chiều đó: kẻ sửa khung Hello trên LAN
/// chỉ có thể làm phiên xóa bài xuống cấp/ngắt (agent mới từ chối xóa
/// khi thiếu checks, agent cũ báo lỗi decode), không giả mạo được danh
/// tính vì proof vẫn bắt buộc đúng bí mật phòng.
/// Agent hiểu trường `checks` của `DeleteCollectedFiles` (tag 120).
/// Teacher chỉ gửi `checks` cho agent quảng bá cờ này; agent cũ nhận
/// gói dạng cũ (kết thúc ngay sau `relative_paths`, xóa theo đường dẫn
/// như trước) thay vì byte thừa làm decode lỗi và ngắt phiên.
pub const AGENT_CAP_DELETE_COLLECTED_CHECKS: u32 = 1 << 0;
/// Agent hỗ trợ nhận chiếu màn hình (tags 121/122/123).
pub const AGENT_CAP_BROADCAST_VIEWER: u32 = 1 << 1;
/// Agent hỗ trợ phát âm thanh đồng bộ với chiếu màn hình (tags 124/125/126).
/// Teacher chỉ gửi gói âm thanh cho agent quảng bá cờ này; agent cũ nhận
/// tag lạ sẽ ngắt phiên nên không được gửi thử.
pub const AGENT_CAP_BROADCAST_AUDIO: u32 = 1 << 2;
/// Agent hiểu gói `SetTeacherPasswordHash` (tag 128): khi giáo viên đặt
/// lại mật khẩu, teacher đẩy hash mới cho máy đang kết nối quảng bá cờ
/// này; agent cũ nhận tag lạ sẽ ngắt phiên nên tuyệt đối không gửi thử.
pub const AGENT_CAP_TEACHER_PASSWORD_HASH: u32 = 1 << 3;
/// Agent giải mã được H.264 chiếu màn hình (tags 129/130) bằng Media
/// Foundation của Windows. Agent chỉ quảng bá cờ này khi dò thấy bộ
/// giải mã thật lúc kết nối; máy không có cờ nhận khung JPEG dự phòng
/// trong cùng phiên chiếu H.264, không bao giờ nhận tag lạ.
pub const AGENT_CAP_BROADCAST_H264: u32 = 1 << 4;
/// Agent nhận cập nhật MayTram từ máy giáo viên (tags 131-134). Bản
/// v1.3.0 đầu tiên ký gói bằng HMAC khóa phòng; cờ này một mình không
/// còn đủ để máy giáo viên phát gói (xem cờ Ed25519 dưới đây).
pub const AGENT_CAP_SELF_UPDATE: u32 = 1 << 5;
/// Agent kiểm chứng gói cập nhật bằng chữ ký Ed25519 với khóa công khai
/// đã ghim lúc cài đặt (chữ ký hex 128 ký tự trong `UpdateBegin`), thay
/// vì HMAC khóa phòng mà học sinh tự ký được. Teacher chỉ phát gói cho
/// agent quảng bá cờ này; agent v1.3.0 cũ (chỉ có `AGENT_CAP_SELF_UPDATE`,
/// giới hạn chữ ký 64 ký tự khi decode) được báo rõ cần cài thủ công lần
/// cuối để ghim khóa, thay vì nhận gói rồi rớt phiên vì decode lỗi.
pub const AGENT_CAP_SELF_UPDATE_ED25519: u32 = 1 << 6;
/// Agent hỗ trợ kiểm tra lý thuyết trên máy (tags 12/135/136/137):
/// nhận `ExamStart`/`ExamControl`/`ExamReceipt`, hiện bài kiểm tra và
/// gửi `ExamAnswer`. Teacher chỉ gửi gói kiểm tra cho agent quảng bá cờ
/// này; agent cũ nhận tag lạ sẽ ngắt phiên nên không được gửi thử.
pub const AGENT_CAP_EXAM: u32 = 1 << 7;
/// Agent hỗ trợ kiểm tra đợt 2 (tags 13/14/138): câu nhiều đáp án/ghép
/// nối/nhóm/ảnh trong payload, gói dò sẵn sàng `ExamProbe`/`ExamReadiness`,
/// báo vi phạm chi tiết `ExamViolation`, lệnh tạm dừng/tiếp tục/chuyển máy/
/// mở lại bài. Teacher chỉ gửi `ExamProbe` và lệnh đợt 2 cho agent quảng
/// bá cờ này; agent đợt 1 (chỉ `AGENT_CAP_EXAM`) vẫn nhận đề đợt 1 như cũ
/// và được báo rõ chưa đủ khả năng khi đề có tính năng đợt 2.
pub const AGENT_CAP_EXAM_V2: u32 = 1 << 8;
/// Agent hỗ trợ thi thực hành hỗn hợp đợt 3 (tags 15/16/139/140/141):
/// thư mục ca thi riêng, ứng dụng cho phép, tự sao lưu, thu nhiều file
/// theo đoạn và xóa hai pha. Teacher chỉ gửi gói đợt 3 cho agent quảng
/// bá cờ này; máy v1.5.0 vẫn thi lý thuyết đợt 1/2 như cũ.
pub const AGENT_CAP_EXAM_V3: u32 = 1 << 9;
/// Agent hỗ trợ phòng chờ ca thi kiểu B (tags 17/142): hiện danh sách
/// lớp để học sinh tự chọn mã/tên, xác nhận danh tính rồi chờ lệnh bắt
/// đầu; gửi `ExamLobbyClaim` về máy giáo viên khóa trùng tên/máy.
/// Teacher chỉ gửi `ExamLobby` cho agent quảng bá cờ này; máy cũ vẫn
/// thi theo cách giáo viên gán máy + phát đề trực tiếp như trước.
pub const AGENT_CAP_EXAM_V4: u32 = 1 << 10;
/// Mọi khả năng bản agent hiện tại có thể quảng bá trong Hello. Cờ
/// H.264 chỉ được bật khi `qlpm_common::h264::h264_decoder_available`
/// đúng trên máy đó (xem phía agent), nên hằng này là trần khả năng.
pub const AGENT_CAPABILITIES_CURRENT: u32 = AGENT_CAP_DELETE_COLLECTED_CHECKS
    | AGENT_CAP_BROADCAST_VIEWER
    | AGENT_CAP_BROADCAST_AUDIO
    | AGENT_CAP_TEACHER_PASSWORD_HASH
    | AGENT_CAP_BROADCAST_H264
    | AGENT_CAP_SELF_UPDATE
    | AGENT_CAP_SELF_UPDATE_ED25519
    | AGENT_CAP_EXAM
    | AGENT_CAP_EXAM_V2
    | AGENT_CAP_EXAM_V3
    | AGENT_CAP_EXAM_V4;

/// Giới hạn gói kiểm tra lý thuyết: payload đề gửi học sinh (JSON không
/// đáp án, xem `crate::exam::student_payload_json`) và bài làm gửi về
/// (`crate::exam::encode_answers`) tối đa 2 MiB mỗi chuỗi; mã phiên kiểm
/// tra tối đa 128 ký tự. Vượt giới hạn thì gói bị từ chối khi decode,
/// không cắt cụt âm thầm.
pub const MAX_EXAM_PAYLOAD_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_EXAM_ANSWERS_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_EXAM_SESSION_CHARS: usize = 128;
pub const MAX_EXAM_NAME_CHARS: usize = 256;
pub const MAX_EXAM_MESSAGE_CHARS: usize = 2000;
/// Giới hạn gói sẵn sàng/vi phạm kiểm tra đợt 2.
pub const MAX_EXAM_PROBE_CHARS: usize = 128;
pub const MAX_EXAM_DETAIL_CHARS: usize = 512;
/// Giới hạn gói thi thực hành đợt 3.
pub const MAX_PRACTICAL_CONFIG_BYTES: usize = 256 * 1024;
pub const MAX_PRACTICAL_MANIFEST_BYTES: usize = 512 * 1024;
pub const MAX_PRACTICAL_CHUNK_BYTES: usize = 1024 * 1024;
pub const MAX_PRACTICAL_PATH_CHARS: usize = 512;
/// Giới hạn gói phòng chờ kiểu B: payload JSON danh sách lớp (không
/// đáp án, không đề) tối đa 256 KiB; mã học sinh tối đa 128 ký tự.
pub const MAX_EXAM_LOBBY_PAYLOAD_BYTES: usize = 256 * 1024;
pub const MAX_EXAM_STUDENT_ID_CHARS: usize = 128;
/// ExamLobby.action: 1 mở/cập nhật danh sách chọn tên, 2 đã xác nhận
/// danh tính (màn chờ bắt đầu), 3 bị từ chối/mở khóa chọn lại,
/// 4 đóng phòng chờ trên máy này.
pub const EXAM_LOBBY_OPEN: u8 = 1;
pub const EXAM_LOBBY_CONFIRMED: u8 = 2;
pub const EXAM_LOBBY_REJECTED: u8 = 3;
pub const EXAM_LOBBY_CLOSE: u8 = 4;

/// ExamViolation.kind_code (đợt 2).
pub const EXAM_VIOLATION_FOCUS_LOST: u8 = 1;
pub const EXAM_VIOLATION_VISIBILITY_HIDDEN: u8 = 2;
pub const EXAM_VIOLATION_COPY: u8 = 3;
pub const EXAM_VIOLATION_PASTE: u8 = 4;
pub const EXAM_VIOLATION_CONTEXT_MENU: u8 = 5;
pub const EXAM_VIOLATION_FORBIDDEN_KEY: u8 = 6;
pub const EXAM_VIOLATION_DEVTOOLS_KEY: u8 = 7;
pub const EXAM_VIOLATION_CLOSE_ATTEMPT: u8 = 8;
pub const EXAM_VIOLATION_OTHER: u8 = 9;
pub const EXAM_VIOLATION_DISALLOWED_APP: u8 = 10;
pub const EXAM_VIOLATION_PRACTICAL_FILE: u8 = 11;

/// BroadcastStart.mode: 1 = toàn màn hình & khóa chuột/phím, 2 = cửa sổ thu phóng không tự đóng.
pub const BROADCAST_MODE_LOCKED: u8 = 1;
pub const BROADCAST_MODE_WINDOW: u8 = 2;
pub const MAX_BROADCAST_LABEL_CHARS: usize = 120;
pub const MAX_BROADCAST_JPEG_BYTES: usize = 2 * 1024 * 1024;
/// Trần khung H.264 Annex-B và blob SPS/PPS trên dây (xem `crate::h264`).
pub const MAX_BROADCAST_H264_BYTES: usize = crate::h264::MAX_BROADCAST_H264_BYTES;
pub const MAX_BROADCAST_H264_SEQUENCE_HEADER_BYTES: usize =
    crate::h264::MAX_BROADCAST_H264_SEQUENCE_HEADER_BYTES;
/// Tần số lấy mẫu chuẩn của âm thanh chiếu: PCM16 little-endian, mono,
/// chunk khoảng 100 ms (4 410 bytes). Decode vẫn nhận dải rộng hơn
/// (8 000..=48 000 Hz, 1..=2 kênh) để hai phía nâng cấp lệch nhịp được.
pub const BROADCAST_AUDIO_SAMPLE_RATE: u16 = 22_050;
/// Giới hạn một chunk PCM của `BroadcastAudio` (tag 125). Vượt giới hạn
/// thì gói bị từ chối khi decode, agent không phát phần nào của chunk đó.
pub const MAX_BROADCAST_AUDIO_PCM_BYTES: usize = 32_768;
/// Độ dài thẻ xác thực AEAD nối sau ciphertext khi `SecureSession::seal`.
pub const AEAD_TAG_BYTES: usize = 16;

/// StudentEvent.kind
pub const STUDENT_EVENT_RAISE_HAND: u8 = 1;
pub const STUDENT_EVENT_DONE: u8 = 2;
pub const STUDENT_EVENT_NEED_HELP: u8 = 3;
pub const STUDENT_EVENT_MESSAGE: u8 = 4;
pub const STUDENT_EVENT_CLEAR: u8 = 5;

/// PushFile.open_mode: what the student agent does after saving the file.
/// `NONE` = save silently (also used for every file of a folder send
/// except the last one, so a folder never pops up dozens of windows);
/// `FOLDER` = open the containing folder with the file selected (or, when
/// `open_subdir` is set, open that folder — the root of a sent folder);
/// `FILE` = open the file itself with its default application.
pub const PUSH_OPEN_NONE: u8 = 0;
pub const PUSH_OPEN_FOLDER: u8 = 1;
pub const PUSH_OPEN_FILE: u8 = 2;

/// Giới hạn độ dài đường dẫn tương đối trong PushFile (dest_subdir /
/// open_subdir lồng nhau khi gửi cả thư mục) và tên tệp một thành phần.
pub const MAX_PUSH_SUBDIR_CHARS: usize = 512;
pub const MAX_PUSH_FILENAME_CHARS: usize = 255;

/// RemoteInput.kind
pub const REMOTE_INPUT_MOVE: u8 = 1;
pub const REMOTE_INPUT_BUTTON_DOWN: u8 = 2;
pub const REMOTE_INPUT_BUTTON_UP: u8 = 3;
pub const REMOTE_INPUT_WHEEL: u8 = 4;
pub const REMOTE_INPUT_KEY_DOWN: u8 = 5;
pub const REMOTE_INPUT_KEY_UP: u8 = 6;
pub const REMOTE_INPUT_TEXT: u8 = 7;

fn validate_text_limit(field: &str, text: &str, max_chars: usize) -> Result<(), String> {
    if text.chars().count() > max_chars {
        return Err(format!(
            "Trường {field} vượt quá giới hạn {max_chars} ký tự ({} ký tự)",
            text.chars().count()
        ));
    }
    Ok(())
}

fn validate_bytes_limit(field: &str, text: &str, max_bytes: usize) -> Result<(), String> {
    if text.len() > max_bytes {
        return Err(format!(
            "Trường {field} vượt quá giới hạn {max_bytes} bytes ({} bytes)",
            text.len()
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentPacket {
    Hello {
        machine_id: String,
        hostname: String,
        student_name: String,
        mac_address: String,
        agent_nonce: String,
        proof: String,
    },
    Heartbeat {
        active_app: String,
        window_title: String,
        cpu_pct: u8,
        ram_pct: u8,
        locked: bool,
        running_apps: Vec<String>,
    },
    ScreenThumb {
        width: u16,
        height: u16,
        format: String,
        image_bytes: Vec<u8>,
    },
    FileCollected {
        request_id: u64,
        relative_path: String,
        data: Vec<u8>,
    },
    ActionAck {
        request_id: u64,
        ok: bool,
        summary: String,
    },
    SafetyViolation {
        category_code: u8,
        matched_rule: String,
        detail: String,
        auto_locked: bool,
    },
    StudentCheckIn {
        student_name: String,
        class_name: String,
    },
    /// Học sinh báo trạng thái qua bong bóng giao tiếp.
    /// kind: 1=giơ tay, 2=đã xong, 3=cần hỗ trợ, 4=tin nhắn, 5=xóa trạng thái.
    StudentEvent { kind: u8, text: String },
    /// Trạng thái khóa USB lưu trữ thật trên máy học sinh (tag 9, gói mới).
    /// Agent gửi khi kết nối, sau mỗi lệnh SetUsbLock và khi áp lại trạng
    /// thái đã lưu lúc khởi động. `error` rỗng khi áp dụng/đọc lại đạt;
    /// có nội dung khi thiếu quyền hoặc kiểm chứng registry thất bại —
    /// khi đó `locked` là trạng thái thật đã kiểm chứng, không phải mong muốn.
    UsbLockStatus { locked: bool, error: String },
    /// Bộ cài máy học sinh xin hash mật khẩu giáo viên bằng mã ghép nối
    /// 6 số một lần (tag 10). Chỉ gửi thay cho `Hello` trong bắt tay đầu
    /// tiên, sau khi nhận `Challenge`. Mã ghép nối KHÔNG nằm trong gói:
    /// `proof` là HMAC của khóa chủ PBKDF2(mã ghép nối, muối gắn khóa
    /// phòng + hai nonce) — xem `crate::pairing`. `claim_id` dạng
    /// `PAIR-<hex>` chỉ để ghi nhật ký, không đăng ký máy trạm.
    PairingClaim {
        claim_id: String,
        client_nonce: String,
        proof: String,
    },
    /// Trạng thái cập nhật agent (tag 11).
    UpdateStatus {
        request_id: u64,
        state: u8,
        percent: u8,
        version: String,
        message: String,
    },
    /// Bài làm kiểm tra lý thuyết học sinh gửi về (tag 12, chỉ agent quảng
    /// bá `AGENT_CAP_EXAM`). `answers` là `crate::exam::encode_answers`;
    /// `seq` tăng dần theo từng lần lưu tự động/nộp để máy giáo viên bỏ
    /// gói cũ đến muộn; `submitted=true` là nộp bài chính thức;
    /// `focus_warnings` là số lần cửa sổ bài kiểm tra mất tiêu điểm.
    ExamAnswer {
        session_id: String,
        seq: u64,
        answers: String,
        submitted: bool,
        focus_warnings: u32,
    },
    /// Trả lời dò sẵn sàng kiểm tra đợt 2 (tag 13, chỉ agent quảng bá
    /// `AGENT_CAP_EXAM_V2`). `payload_images`/`payload_image_bytes` là số
    /// ảnh/dung lượng base64 trong đề máy đang giữ (0 khi chưa nhận đề);
    /// `clock_unix` là đồng hồ máy học sinh để máy giáo viên tính lệch giờ.
    ExamReadiness {
        probe_id: String,
        agent_version: String,
        exam_active: bool,
        session_id: String,
        payload_images: u32,
        payload_image_bytes: u32,
        webview_ok: bool,
        clock_unix: i64,
        user_name: String,
        hostname: String,
        internet_locked: bool,
        usb_locked: bool,
        screen_locked: bool,
    },
    /// Một sự kiện vi phạm trong giờ kiểm tra (tag 14, đợt 2): thời điểm
    /// do máy giáo viên ghi khi nhận, `active_app`/`window_title` là ứng
    /// dụng/cửa sổ đang mở trên máy học sinh lúc sự kiện xảy ra (bằng
    /// chứng kèm theo). Chỉ ghi nhật ký cho giáo viên xử lí, không tự
    /// hủy bài.
    ExamViolation {
        session_id: String,
        kind_code: u8,
        detail: String,
        active_app: String,
        window_title: String,
    },
    /// Một đoạn file thực hành học sinh gửi về (tag 15, đợt 3). File lớn
    /// chia đoạn 1 MiB; máy giáo viên chỉ coi file đủ khi nhận đủ offset
    /// và SHA-256 khớp manifest gửi sau.
    ExamPracticalFileChunk {
        session_id: String,
        transfer_id: String,
        relative_path: String,
        offset: u64,
        total_size: u64,
        sha256_hex: String,
        data: Vec<u8>,
    },
    /// Manifest kết thúc một lượt tự sao lưu/nộp/thu thực hành (tag 16).
    /// `kind`: 1 tự sao lưu, 2 học sinh nộp, 3 giáo viên/hết giờ thu.
    /// `files_text`: mỗi dòng `đường_dẫn\tdung_lượng\tsha256`.
    ExamPracticalManifest {
        session_id: String,
        transfer_id: String,
        kind: u8,
        complete: bool,
        files_text: String,
        message: String,
    },
    /// Học sinh tự chọn danh tính trong phòng chờ kiểu B (tag 17, chỉ
    /// agent quảng bá `AGENT_CAP_EXAM_V4`). Máy giáo viên là nơi quyết
    /// định cuối: khóa trùng hai máy một tên, vắng/miễn thi không chọn
    /// được, rồi trả `ExamLobby` xác nhận hoặc từ chối kèm danh sách
    /// mới. `student_id` là mã trong danh sách lớp của ca, không phải
    /// tên học sinh tự gõ.
    ExamLobbyClaim {
        session_id: String,
        student_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TeacherPacket {
    Challenge {
        server_nonce: String,
    },
    Welcome {
        accepted: bool,
        message: String,
        thumb_interval_ms: u32,
        server_nonce: String,
        proof: String,
    },
    RequestThumb {
        request_id: u64,
    },
    LaunchApp {
        request_id: u64,
        program: String,
        args: Vec<String>,
        maximize: bool,
    },
    CloseApp {
        request_id: u64,
        process_name: String,
        force: bool,
    },
    CloseAllStudentApps {
        request_id: u64,
        extra_preserve: Vec<String>,
        force: bool,
    },
    ClearDesktop {
        request_id: u64,
        archive_first: bool,
        preserve_shortcuts: bool,
    },
    PushFile {
        request_id: u64,
        /// Thư mục đích tương đối dưới Desktop máy học sinh; có thể lồng
        /// nhau (`BaiTap/<thư mục gốc>/<thư mục con>`) khi gửi cả thư mục.
        /// Agent chặn `..`/đường dẫn tuyệt đối và symlink thoát thư mục.
        dest_subdir: String,
        /// Tên tệp thuần một thành phần (không chứa dấu phân cách).
        filename: String,
        data: Vec<u8>,
        /// `PUSH_OPEN_*`: chỉ lưu / mở thư mục chứa / mở chính tệp.
        open_mode: u8,
        /// Khi gửi cả thư mục, gói cuối mang `open_mode=FOLDER` và
        /// `open_subdir=BaiTap/<thư mục gốc>` để mở thư mục gốc đã gửi
        /// đúng một lần. Rỗng = mở theo chính tệp vừa lưu.
        open_subdir: String,
    },
    CollectFiles {
        request_id: u64,
        source_dir: String,
        max_bytes: u64,
    },
    Power {
        request_id: u64,
        mode: u8, // 1=Shutdown, 2=Restart, 3=Cancel
        delay_secs: u32,
        reason: String,
    },
    SetHardInternetLock {
        request_id: u64,
        enabled: bool,
        teacher_lan_subnet: String,
    },
    SetScreenLock {
        request_id: u64,
        locked: bool,
        message: String,
    },
    SetStreamMode {
        request_id: u64,
        hd: bool,
        width: u16,
        height: u16,
        interval_ms: u32,
        quality: u8,
    },
    RequestCheckIn {
        request_id: u64,
        prompt: String,
    },
    /// Giáo viên hủy/đóng hộp điểm danh đang mở trên máy học sinh.
    CancelCheckIn {
        request_id: u64,
    },
    /// Điều khiển chuột/bàn phím từ xa.
    /// kind: 1=move, 2=button down, 3=button up, 4=wheel, 5=key down,
    /// 6=key up, 7=text (Unicode). x/y là permille 0..=1000 trên màn hình ảo
    /// (virtual screen). button: 0=trái, 1=phải, 2=giữa.
    /// key_code là Windows virtual-key code; modifiers bit0=Shift, bit1=Ctrl,
    /// bit2=Alt, bit3=Win. Move dùng request_id=0 và agent không ack.
    RemoteInput {
        request_id: u64,
        kind: u8,
        x: u16,
        y: u16,
        button: u8,
        wheel: i16,
        key_code: u16,
        modifiers: u8,
        text: String,
    },
    /// Bật/tắt bong bóng giao tiếp trên máy học sinh. Bong bóng chỉ hiện số
    /// máy do giáo viên đặt + nút Giơ tay/Hạ tay. chat_enabled=true mới mở ô
    /// nhắn tin trong panel (mặc định đóng; đóng lại là khóa nhắn tin ngay).
    /// locked=true: học sinh không thu gọn/tắt hẳn được (chỉ giáo viên tắt
    /// bằng enabled=false).
    SetBubble {
        request_id: u64,
        enabled: bool,
        locked: bool,
        machine_number: String,
        chat_enabled: bool,
    },
    /// Hiện thông báo/panel trả lời của giáo viên trên máy học sinh.
    ShowMessage {
        request_id: u64,
        title: String,
        text: String,
    },
    /// Đồng bộ đủ bốn quy tắc lớp học cho một máy học sinh. Teacher-core
    /// luôn gửi trạng thái đầy đủ (không phải partial update) theo đúng
    /// thứ tự trường này; agent tự phân biệt trạng thái mong muốn với
    /// trạng thái đã áp dụng thật để có thể thử lại khi firewall/policy lỗi.
    SetRules {
        request_id: u64,
        internet_lock: bool,
        app_lock: bool,
        sensitive_keywords: bool,
        coccoc_lock: bool,
    },
    /// Khóa/mở USB lưu trữ thật (tag 119, gói mới). Agent ghi policy
    /// RemovableStorageDevices (HKCU) + thử USBSTOR (HKLM), sao lưu giá trị
    /// cũ, đọc lại kiểm chứng rồi mới ack; lỗi/thiếu quyền ack ok=false.
    SetUsbLock {
        request_id: u64,
        locked: bool,
    },
    /// Pha 2 của thu bài chế độ kiểm tra (tag 120, gói mới): chỉ gửi sau
    /// khi máy giáo viên đã lưu và kiểm chứng đủ số tệp/dung lượng của pha
    /// thu. Agent chỉ xóa đúng các `relative_paths` đã liệt kê trong
    /// `Desktop\NopBai` (source_dir phải là NopBai), chống path traversal,
    /// không xóa thư mục hay tệp ngoài danh sách, rồi ack kết quả từng máy.
    DeleteCollectedFiles {
        request_id: u64,
        source_dir: String,
        relative_paths: Vec<String>,
        /// Song song với `relative_paths`: `(size, sha256_hex)` của dữ liệu
        /// máy giáo viên đã nhận ở pha thu. Agent chỉ xóa khi tệp hiện tại
        /// khớp cả size lẫn SHA-256 (học sinh sửa bài sau khi thu thì tệp
        /// mới không bị xóa). Gói cũ không có trường này decode thành
        /// `checks` rỗng và agent từ chối xóa (fail-closed).
        checks: Vec<(u64, String)>,
    },
    /// Bắt đầu chiếu màn hình GV hoặc bài mẫu HS tới máy trạm (tag 121).
    BroadcastStart {
        request_id: u64,
        mode: u8,
        label: String,
        fps: u8,
    },
    /// Khung hình JPEG của phiên chiếu đang mở (tag 122, không ack).
    BroadcastFrame {
        seq: u64,
        width: u16,
        height: u16,
        jpeg_bytes: Vec<u8>,
    },
    /// Kết thúc chiếu màn hình trên máy trạm (tag 123). Agent dừng cả
    /// âm thanh chiếu kèm theo, kể cả khi chưa nhận `BroadcastAudioStop`.
    BroadcastStop {
        request_id: u64,
    },
    /// Bắt đầu phát âm thanh đồng bộ với phiên chiếu (tag 124). Định dạng
    /// chuẩn: PCM16 little-endian, mono, `BROADCAST_AUDIO_SAMPLE_RATE` Hz.
    /// Agent ack kết quả mở thiết bị phát mặc định; máy không có thiết bị
    /// âm thanh ack `ok=false` nhưng chiếu hình vẫn chạy bình thường.
    BroadcastAudioStart {
        request_id: u64,
        sample_rate: u16,
        channels: u8,
    },
    /// Một chunk PCM16 little-endian của phiên chiếu (tag 125, không ack,
    /// khoảng 100 ms mỗi chunk). `seq` tăng dần theo chunk, `timestamp_ms`
    /// là mốc thời gian phía giáo viên để agent bỏ chunk quá cũ thay vì
    /// phát trễ dần khi mạng nghẽn.
    BroadcastAudio {
        seq: u64,
        timestamp_ms: u64,
        pcm_bytes: Vec<u8>,
    },
    /// Dừng phát âm thanh chiếu ngay (tag 126); chiếu hình vẫn tiếp tục
    /// cho tới `BroadcastStop`.
    BroadcastAudioStop {
        request_id: u64,
    },
    /// Trả lời `PairingClaim` (tag 127, gói bắt tay không mã hóa phiên):
    /// khi `accepted`, `sealed_password_hash` là hash mật khẩu giáo viên
    /// kèm khóa công khai ký cập nhật Ed25519 (dòng
    /// `update_public_key=<hex>`) niêm phong AEAD bằng khóa dẫn xuất từ
    /// mã phòng + mã ghép nối + hai nonce (xem `crate::pairing`); mật
    /// khẩu gốc và khóa riêng ký cập nhật không bao giờ lên dây.
    /// Khi bị từ chối, `sealed_password_hash` rỗng và `reason_code` là một
    /// hằng `PAIRING_*` trong `crate::pairing`, `attempts_left` là số lần
    /// thử còn lại của mã đang hoạt động (0 khi không còn mã).
    PairingResult {
        accepted: bool,
        reason_code: u8,
        attempts_left: u8,
        message: String,
        server_nonce: String,
        sealed_password_hash: Vec<u8>,
    },
    /// Đẩy hash mật khẩu giáo viên mới cho máy đang kết nối (tag 128,
    /// trong phiên AEAD, chỉ gửi cho agent quảng bá
    /// `AGENT_CAP_TEACHER_PASSWORD_HASH`). Agent áp dụng ngay cho mở khóa
    /// khẩn cấp trong bộ nhớ và ack; agent không ghi đè được
    /// `agent_secret.conf` (chỉ đọc với tài khoản học sinh) nên sau khi
    /// khởi động lại/gỡ cài đặt vẫn là hash cũ cho tới khi ghép nối/cài
    /// lại — giới hạn này được ghi rõ trong giao diện giáo viên.
    SetTeacherPasswordHash {
        request_id: u64,
        password_hash: String,
    },
    /// Cấu hình luồng H.264 của phiên chiếu (tag 129, chỉ gửi cho agent
    /// quảng bá `AGENT_CAP_BROADCAST_H264`, sau `BroadcastStart` và mỗi
    /// khi độ phân giải/fps/bitrate đổi). Agent ack bằng `request_id`
    /// này: `ok=false` nghĩa là không mở được bộ giải mã, máy giáo
    /// viên chuyển máy đó sang JPEG dự phòng và hiện rõ trong trạng
    /// thái. `sequence_header` là SPS/PPS Annex-B (có thể rỗng nếu bộ
    /// mã hóa chưa trả; khung khóa vẫn kèm SPS/PPS).
    BroadcastH264Start {
        request_id: u64,
        width: u16,
        height: u16,
        fps: u8,
        bitrate_kbps: u32,
        sequence_header: Vec<u8>,
    },
    /// Một khung H.264 Annex-B (tag 130, không ack). `seq` dùng chung
    /// dãy với khung JPEG của phiên để máy nhận phát hiện lỡ khung:
    /// lỡ khung thường thì bỏ các khung thường tiếp theo cho tới
    /// `keyframe=true` kế tiếp (chống vỡ hình), giữ khung tốt cuối.
    /// `timestamp_ms` tính từ đầu phiên chiếu, cùng gốc với mốc âm
    /// thanh kèm hình để đo độ lệch tiếng/hình.
    BroadcastH264Frame {
        seq: u64,
        timestamp_ms: u64,
        width: u16,
        height: u16,
        keyframe: bool,
        data: Vec<u8>,
    },
    /// Bắt đầu cập nhật MayTram (tag 131, chỉ agent quảng bá
    /// SELF_UPDATE + SELF_UPDATE_ED25519). `signature` là chữ ký
    /// Ed25519 hex 128 ký tự trên manifest (phiên bản, dung lượng,
    /// SHA-256, tên file `MayTram.exe`); agent và bộ cập nhật SYSTEM
    /// kiểm tra bằng khóa công khai đã ghim, không dùng khóa phòng.
    UpdateBegin {
        request_id: u64,
        version: String,
        total_size: u64,
        sha256_hex: String,
        signature: String,
        mode: u8,
        apply_after_unix: u64,
    },
    UpdateChunk {
        request_id: u64,
        offset: u64,
        data: Vec<u8>,
    },
    UpdateCommit {
        request_id: u64,
    },
    UpdateCancel {
        request_id: u64,
    },
    /// Bắt đầu/khôi phục phiên kiểm tra lý thuyết trên máy học sinh
    /// (tag 135, chỉ agent quảng bá `AGENT_CAP_EXAM`). `payload` là JSON
    /// không đáp án từ `crate::exam::student_payload_json` (kèm bài làm
    /// đã lưu nếu khôi phục); `remaining_secs` là thời gian còn lại phía
    /// máy giáo viên tính; `show_score` cho phép hiện điểm khách quan
    /// ngay sau khi nộp.
    ExamStart {
        request_id: u64,
        session_id: String,
        student_name: String,
        class_name: String,
        remaining_secs: u32,
        show_score: bool,
        payload: String,
    },
    /// Điều khiển phiên kiểm tra đang mở (tag 136). `action` do tầng trên
    /// quy ước (ví dụ gia hạn thời gian, thu bài, hủy phiên, hiện thông
    /// báo); `remaining_secs` là thời gian còn lại mới nếu action liên
    /// quan thời gian; `message` hiện cho học sinh khi có nội dung.
    ExamControl {
        request_id: u64,
        session_id: String,
        action: u8,
        remaining_secs: u32,
        message: String,
    },
    /// Biên nhận bài làm (tag 137): máy giáo viên xác nhận đã lưu
    /// `ExamAnswer` có `seq` tương ứng; `submitted` nhắc lại trạng thái
    /// nộp đã ghi nhận; `message` là thông báo kèm theo (ví dụ điểm
    /// khách quan khi được phép hiện, hoặc lý do từ chối).
    ExamReceipt {
        session_id: String,
        seq: u64,
        submitted: bool,
        message: String,
    },
    /// Dò sẵn sàng kiểm tra đợt 2 (tag 138, chỉ agent quảng bá
    /// `AGENT_CAP_EXAM_V2`): máy học sinh trả `ExamReadiness` cùng
    /// `probe_id`. `expected_images`/`expected_image_bytes` là số ảnh và
    /// tổng dung lượng ảnh của đề sắp phát (0 nếu chưa chọn đề) để đối
    /// chiếu khi máy đã nhận đề.
    ExamProbe {
        request_id: u64,
        probe_id: String,
        expected_images: u32,
        expected_image_bytes: u32,
    },
    /// Bắt đầu/khôi phục phần thực hành (tag 139, chỉ agent đợt 3).
    /// `config_text` là serialize_practical_config; file dữ liệu ban đầu
    /// gửi riêng bằng ExamPracticalFileChunk vào thư mục ca thi.
    ExamPracticalStart {
        request_id: u64,
        session_id: String,
        config_text: String,
        folder_name: String,
        remaining_secs: u32,
    },
    /// Một đoạn file dữ liệu ban đầu gửi xuống (tag 140, đợt 3).
    ExamPracticalFileChunk {
        request_id: u64,
        session_id: String,
        transfer_id: String,
        relative_path: String,
        offset: u64,
        total_size: u64,
        sha256_hex: String,
        data: Vec<u8>,
    },
    /// Điều khiển phần thực hành (tag 141, đợt 3). action: 1 thu ngay,
    /// 2 kết thúc/mở khóa, 3 tạm dừng, 4 tiếp tục, 5 mở lại,
    /// 6 xóa bản học sinh đã kiểm chứng (payload là manifest),
    /// 7 tự sao lưu ngay.
    ExamPracticalControl {
        request_id: u64,
        session_id: String,
        action: u8,
        remaining_secs: u32,
        message: String,
        payload: String,
    },
    /// Phòng chờ ca thi kiểu B (tag 142, chỉ agent quảng bá
    /// `AGENT_CAP_EXAM_V4`). `action` là hằng `EXAM_LOBBY_*`; `payload`
    /// là JSON trạng thái phòng chờ riêng cho máy này (lớp, số máy,
    /// gợi ý điểm danh, tên đã xác nhận/gán trước nếu có, danh sách
    /// lớp kèm trạng thái chọn được/đã có máy/vắng/miễn thi), không
    /// chứa đề hay đáp án. Bắt đầu ca vẫn dùng `ExamStart` như cũ nên
    /// mọi máy đã xác nhận nhận đề đồng loạt theo một lệnh giáo viên.
    ExamLobby {
        request_id: u64,
        session_id: String,
        action: u8,
        payload: String,
        message: String,
    },
}

struct Enc(Vec<u8>);
impl Enc {
    fn new(tag: u8) -> Self {
        Self(vec![tag])
    }
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn bool(&mut self, v: bool) {
        self.0.push(if v { 1 } else { 0 });
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn i16(&mut self, v: i16) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn bytes(&mut self, b: &[u8]) {
        self.u32(b.len() as u32);
        self.0.extend_from_slice(b);
    }
    fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
    fn vec_str(&mut self, list: &[String]) {
        self.u32(list.len() as u32);
        for s in list {
            self.str(s);
        }
    }
    fn finish(self) -> Vec<u8> {
        self.0
    }
}

struct Dec<'a> {
    buf: &'a [u8],
    pos: usize,
}
impl<'a> Dec<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.pos.saturating_add(n) > self.buf.len() {
            return Err("Khung dữ liệu bị cắt cụt (unexpected EOF)".to_string());
        }
        let slice = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(slice)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn bool(&mut self) -> Result<bool, String> {
        Ok(self.u8()? != 0)
    }
    fn bool_strict(&mut self, field: &str) -> Result<bool, String> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(format!(
                "Trường {field} phải là bool 0 hoặc 1, nhận {other}"
            )),
        }
    }
    fn finish(&self, packet: &str) -> Result<(), String> {
        if self.pos != self.buf.len() {
            return Err(format!(
                "Gói {packet} có {} byte thừa ở cuối",
                self.buf.len() - self.pos
            ));
        }
        Ok(())
    }
    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Result<u64, String> {
        let b = self.take(8)?;
        Ok(u64::from_be_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }
    fn i16(&mut self) -> Result<i16, String> {
        let b = self.take(2)?;
        Ok(i16::from_be_bytes([b[0], b[1]]))
    }
    fn str_limit(&mut self, field: &str, max_chars: usize) -> Result<String, String> {
        let text = self.str()?;
        validate_text_limit(field, &text, max_chars)?;
        Ok(text)
    }
    fn str_bytes_limit(&mut self, field: &str, max_bytes: usize) -> Result<String, String> {
        let text = self.str()?;
        validate_bytes_limit(field, &text, max_bytes)?;
        Ok(text)
    }
    fn bytes(&mut self) -> Result<Vec<u8>, String> {
        let len = self.u32()? as usize;
        Ok(self.take(len)?.to_vec())
    }
    fn str(&mut self) -> Result<String, String> {
        let b = self.bytes()?;
        String::from_utf8(b).map_err(|_| "Chuỗi UTF-8 không hợp lệ trong gói tin".to_string())
    }
    fn vec_str(&mut self) -> Result<Vec<String>, String> {
        let n = self.u32()? as usize;
        if n > 10_000 {
            return Err("Danh sách chuỗi vượt quá giới hạn an toàn".to_string());
        }
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(self.str()?);
        }
        Ok(out)
    }
}

fn packet_percent_invalid(p: &AgentPacket) -> bool {
    matches!(p, AgentPacket::UpdateStatus { percent, .. } if *percent > 100)
}

impl AgentPacket {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Hello {
                machine_id,
                hostname,
                student_name,
                mac_address,
                agent_nonce,
                proof,
            } => {
                let mut e = Enc::new(1);
                e.str(machine_id);
                e.str(hostname);
                e.str(student_name);
                e.str(mac_address);
                e.str(agent_nonce);
                e.str(proof);
                e.finish()
            }
            Self::Heartbeat {
                active_app,
                window_title,
                cpu_pct,
                ram_pct,
                locked,
                running_apps,
            } => {
                let mut e = Enc::new(2);
                e.str(active_app);
                e.str(window_title);
                e.u8(*cpu_pct);
                e.u8(*ram_pct);
                e.bool(*locked);
                e.vec_str(running_apps);
                e.finish()
            }
            Self::ScreenThumb {
                width,
                height,
                format,
                image_bytes,
            } => {
                let mut e = Enc::new(3);
                e.u16(*width);
                e.u16(*height);
                e.str(format);
                e.bytes(image_bytes);
                e.finish()
            }
            Self::FileCollected {
                request_id,
                relative_path,
                data,
            } => {
                let mut e = Enc::new(4);
                e.u64(*request_id);
                e.str(relative_path);
                e.bytes(data);
                e.finish()
            }
            Self::ActionAck {
                request_id,
                ok,
                summary,
            } => {
                let mut e = Enc::new(5);
                e.u64(*request_id);
                e.bool(*ok);
                e.str(summary);
                e.finish()
            }
            Self::SafetyViolation {
                category_code,
                matched_rule,
                detail,
                auto_locked,
            } => {
                let mut e = Enc::new(6);
                e.u8(*category_code);
                e.str(matched_rule);
                e.str(detail);
                e.bool(*auto_locked);
                e.finish()
            }
            Self::StudentCheckIn {
                student_name,
                class_name,
            } => {
                let mut e = Enc::new(7);
                e.str(student_name);
                e.str(class_name);
                e.finish()
            }
            Self::StudentEvent { kind, text } => {
                let mut e = Enc::new(8);
                e.u8(*kind);
                e.str(text);
                e.finish()
            }
            Self::UsbLockStatus { locked, error } => {
                let mut e = Enc::new(9);
                e.bool(*locked);
                e.str(error);
                e.finish()
            }
            Self::PairingClaim {
                claim_id,
                client_nonce,
                proof,
            } => {
                let mut e = Enc::new(10);
                e.str(claim_id);
                e.str(client_nonce);
                e.str(proof);
                e.finish()
            }
            Self::UpdateStatus {
                request_id,
                state,
                percent,
                version,
                message,
            } => {
                let mut e = Enc::new(11);
                e.u64(*request_id);
                e.u8(*state);
                e.u8(*percent);
                e.str(version);
                e.str(message);
                e.finish()
            }
            Self::ExamAnswer {
                session_id,
                seq,
                answers,
                submitted,
                focus_warnings,
            } => {
                let mut e = Enc::new(12);
                e.str(session_id);
                e.u64(*seq);
                e.str(answers);
                e.bool(*submitted);
                e.u32(*focus_warnings);
                e.finish()
            }
            Self::ExamReadiness {
                probe_id,
                agent_version,
                exam_active,
                session_id,
                payload_images,
                payload_image_bytes,
                webview_ok,
                clock_unix,
                user_name,
                hostname,
                internet_locked,
                usb_locked,
                screen_locked,
            } => {
                let mut e = Enc::new(13);
                e.str(probe_id);
                e.str(agent_version);
                e.bool(*exam_active);
                e.str(session_id);
                e.u32(*payload_images);
                e.u32(*payload_image_bytes);
                e.bool(*webview_ok);
                e.u64(*clock_unix as u64);
                e.str(user_name);
                e.str(hostname);
                e.bool(*internet_locked);
                e.bool(*usb_locked);
                e.bool(*screen_locked);
                e.finish()
            }
            Self::ExamViolation {
                session_id,
                kind_code,
                detail,
                active_app,
                window_title,
            } => {
                let mut e = Enc::new(14);
                e.str(session_id);
                e.u8(*kind_code);
                e.str(detail);
                e.str(active_app);
                e.str(window_title);
                e.finish()
            }
            Self::ExamPracticalFileChunk {
                session_id,
                transfer_id,
                relative_path,
                offset,
                total_size,
                sha256_hex,
                data,
            } => {
                let mut e = Enc::new(15);
                e.str(session_id);
                e.str(transfer_id);
                e.str(relative_path);
                e.u64(*offset);
                e.u64(*total_size);
                e.str(sha256_hex);
                e.bytes(data);
                e.finish()
            }
            Self::ExamPracticalManifest {
                session_id,
                transfer_id,
                kind,
                complete,
                files_text,
                message,
            } => {
                let mut e = Enc::new(16);
                e.str(session_id);
                e.str(transfer_id);
                e.u8(*kind);
                e.bool(*complete);
                e.str(files_text);
                e.str(message);
                e.finish()
            }
            Self::ExamLobbyClaim {
                session_id,
                student_id,
            } => {
                let mut e = Enc::new(17);
                e.str(session_id);
                e.str(student_id);
                e.finish()
            }
        }
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let mut d = Dec::new(bytes);
        match d.u8()? {
            1 => Ok(Self::Hello {
                machine_id: d.str()?,
                hostname: d.str()?,
                student_name: d.str()?,
                mac_address: d.str()?,
                agent_nonce: d.str()?,
                proof: d.str()?,
            }),
            2 => Ok(Self::Heartbeat {
                active_app: d.str()?,
                window_title: d.str()?,
                cpu_pct: d.u8()?,
                ram_pct: d.u8()?,
                locked: d.bool()?,
                running_apps: d.vec_str()?,
            }),
            3 => Ok(Self::ScreenThumb {
                width: d.u16()?,
                height: d.u16()?,
                format: d.str()?,
                image_bytes: d.bytes()?,
            }),
            4 => Ok(Self::FileCollected {
                request_id: d.u64()?,
                relative_path: d.str()?,
                data: d.bytes()?,
            }),
            5 => Ok(Self::ActionAck {
                request_id: d.u64()?,
                ok: d.bool()?,
                summary: d.str()?,
            }),
            6 => Ok(Self::SafetyViolation {
                category_code: d.u8()?,
                matched_rule: d.str()?,
                detail: d.str()?,
                auto_locked: d.bool()?,
            }),
            7 => Ok(Self::StudentCheckIn {
                student_name: d.str()?,
                class_name: d.str()?,
            }),
            8 => {
                let kind = d.u8()?;
                if !(STUDENT_EVENT_RAISE_HAND..=STUDENT_EVENT_CLEAR).contains(&kind) {
                    return Err(format!("StudentEvent.kind không hợp lệ: {kind}"));
                }
                Ok(Self::StudentEvent {
                    kind,
                    text: d.str_limit("StudentEvent.text", MAX_STUDENT_EVENT_TEXT_CHARS)?,
                })
            }
            9 => {
                let packet = Self::UsbLockStatus {
                    locked: d.bool_strict("UsbLockStatus.locked")?,
                    error: d.str_limit("UsbLockStatus.error", MAX_USB_LOCK_ERROR_CHARS)?,
                };
                d.finish("UsbLockStatus")?;
                Ok(packet)
            }
            10 => {
                let packet = Self::PairingClaim {
                    claim_id: d.str_limit("PairingClaim.claim_id", 64)?,
                    client_nonce: d.str_limit("PairingClaim.client_nonce", 128)?,
                    proof: d.str_limit("PairingClaim.proof", 128)?,
                };
                d.finish("PairingClaim")?;
                Ok(packet)
            }
            11 => {
                let packet = Self::UpdateStatus {
                    request_id: d.u64()?,
                    state: d.u8()?,
                    percent: d.u8()?,
                    version: d.str_limit("UpdateStatus.version", 32)?,
                    message: d.str_limit("UpdateStatus.message", 512)?,
                };
                if packet_percent_invalid(&packet) {
                    return Err("UpdateStatus.percent > 100".into());
                }
                d.finish("UpdateStatus")?;
                Ok(packet)
            }
            12 => {
                let packet = Self::ExamAnswer {
                    session_id: d.str_limit("ExamAnswer.session_id", MAX_EXAM_SESSION_CHARS)?,
                    seq: d.u64()?,
                    answers: d.str_bytes_limit("ExamAnswer.answers", MAX_EXAM_ANSWERS_BYTES)?,
                    submitted: d.bool_strict("ExamAnswer.submitted")?,
                    focus_warnings: d.u32()?,
                };
                if let Self::ExamAnswer { session_id, .. } = &packet {
                    if session_id.trim().is_empty() {
                        return Err("ExamAnswer.session_id không được rỗng".to_string());
                    }
                }
                d.finish("ExamAnswer")?;
                Ok(packet)
            }
            13 => {
                let packet = Self::ExamReadiness {
                    probe_id: d.str_limit("ExamReadiness.probe_id", MAX_EXAM_PROBE_CHARS)?,
                    agent_version: d.str_limit("ExamReadiness.agent_version", 32)?,
                    exam_active: d.bool_strict("ExamReadiness.exam_active")?,
                    session_id: d.str_limit("ExamReadiness.session_id", MAX_EXAM_SESSION_CHARS)?,
                    payload_images: d.u32()?,
                    payload_image_bytes: d.u32()?,
                    webview_ok: d.bool_strict("ExamReadiness.webview_ok")?,
                    clock_unix: d.u64()? as i64,
                    user_name: d.str_limit("ExamReadiness.user_name", MAX_EXAM_NAME_CHARS)?,
                    hostname: d.str_limit("ExamReadiness.hostname", MAX_EXAM_NAME_CHARS)?,
                    internet_locked: d.bool_strict("ExamReadiness.internet_locked")?,
                    usb_locked: d.bool_strict("ExamReadiness.usb_locked")?,
                    screen_locked: d.bool_strict("ExamReadiness.screen_locked")?,
                };
                if let Self::ExamReadiness { probe_id, .. } = &packet {
                    if probe_id.trim().is_empty() {
                        return Err("ExamReadiness.probe_id không được rỗng".to_string());
                    }
                }
                d.finish("ExamReadiness")?;
                Ok(packet)
            }
            14 => {
                let packet = Self::ExamViolation {
                    session_id: d.str_limit("ExamViolation.session_id", MAX_EXAM_SESSION_CHARS)?,
                    kind_code: d.u8()?,
                    detail: d.str_limit("ExamViolation.detail", MAX_EXAM_DETAIL_CHARS)?,
                    active_app: d.str_limit("ExamViolation.active_app", MAX_EXAM_DETAIL_CHARS)?,
                    window_title: d
                        .str_limit("ExamViolation.window_title", MAX_EXAM_DETAIL_CHARS)?,
                };
                if let Self::ExamViolation {
                    session_id,
                    kind_code,
                    ..
                } = &packet
                {
                    if session_id.trim().is_empty() {
                        return Err("ExamViolation.session_id không được rỗng".to_string());
                    }
                    if *kind_code == 0 || *kind_code > EXAM_VIOLATION_PRACTICAL_FILE {
                        return Err(format!("ExamViolation.kind_code không hợp lệ: {kind_code}"));
                    }
                }
                d.finish("ExamViolation")?;
                Ok(packet)
            }
            15 => {
                let packet = Self::ExamPracticalFileChunk {
                    session_id: d
                        .str_limit("ExamPracticalFileChunk.session_id", MAX_EXAM_SESSION_CHARS)?,
                    transfer_id: d
                        .str_limit("ExamPracticalFileChunk.transfer_id", MAX_EXAM_SESSION_CHARS)?,
                    relative_path: d.str_limit(
                        "ExamPracticalFileChunk.relative_path",
                        MAX_PRACTICAL_PATH_CHARS,
                    )?,
                    offset: d.u64()?,
                    total_size: d.u64()?,
                    sha256_hex: d.str_limit("ExamPracticalFileChunk.sha256_hex", 64)?,
                    data: d.bytes()?,
                };
                if let Self::ExamPracticalFileChunk {
                    session_id,
                    transfer_id,
                    relative_path,
                    offset,
                    total_size,
                    sha256_hex,
                    data,
                } = &packet
                {
                    if session_id.trim().is_empty()
                        || transfer_id.trim().is_empty()
                        || relative_path.trim().is_empty()
                        || sha256_hex.len() != 64
                        || data.len() > MAX_PRACTICAL_CHUNK_BYTES
                        || offset.saturating_add(data.len() as u64) > *total_size
                        || *total_size > crate::practical::MAX_PRACTICAL_FILE_BYTES
                    {
                        return Err("ExamPracticalFileChunk không hợp lệ".to_string());
                    }
                }
                d.finish("ExamPracticalFileChunk")?;
                Ok(packet)
            }
            16 => {
                let packet = Self::ExamPracticalManifest {
                    session_id: d
                        .str_limit("ExamPracticalManifest.session_id", MAX_EXAM_SESSION_CHARS)?,
                    transfer_id: d
                        .str_limit("ExamPracticalManifest.transfer_id", MAX_EXAM_SESSION_CHARS)?,
                    kind: d.u8()?,
                    complete: d.bool_strict("ExamPracticalManifest.complete")?,
                    files_text: d.str_bytes_limit(
                        "ExamPracticalManifest.files_text",
                        MAX_PRACTICAL_MANIFEST_BYTES,
                    )?,
                    message: d
                        .str_limit("ExamPracticalManifest.message", MAX_EXAM_MESSAGE_CHARS)?,
                };
                if let Self::ExamPracticalManifest {
                    session_id,
                    transfer_id,
                    kind,
                    ..
                } = &packet
                {
                    if session_id.trim().is_empty()
                        || transfer_id.trim().is_empty()
                        || !(1..=3).contains(kind)
                    {
                        return Err("ExamPracticalManifest không hợp lệ".to_string());
                    }
                }
                d.finish("ExamPracticalManifest")?;
                Ok(packet)
            }
            17 => {
                let packet = Self::ExamLobbyClaim {
                    session_id: d.str_limit("ExamLobbyClaim.session_id", MAX_EXAM_SESSION_CHARS)?,
                    student_id: d
                        .str_limit("ExamLobbyClaim.student_id", MAX_EXAM_STUDENT_ID_CHARS)?,
                };
                if let Self::ExamLobbyClaim {
                    session_id,
                    student_id,
                } = &packet
                {
                    if session_id.trim().is_empty() || student_id.trim().is_empty() {
                        return Err("ExamLobbyClaim không hợp lệ".to_string());
                    }
                }
                d.finish("ExamLobbyClaim")?;
                Ok(packet)
            }
            tag => Err(format!("Mã gói AgentPacket không hợp lệ: {tag}")),
        }
    }

    pub fn write_to<W: Write>(&self, w: &mut W) -> Result<(), String> {
        write_frame(w, &self.encode())
    }

    pub fn read_from<R: Read>(r: &mut R) -> Result<Self, String> {
        let raw = read_frame(r)?;
        Self::decode(&raw)
    }
}

/// Mã hóa `Hello` kèm cờ khả năng nối cuối khung (xem
/// `AGENT_CAP_DELETE_COLLECTED_CHECKS`). Trả `None` nếu gói không phải
/// Hello. Agent mới gửi khung này thay cho `Hello::encode`/`write_to`;
/// proof giữ nguyên công thức cũ để teacher cũ vẫn xác thực được.
pub fn encode_hello_with_capabilities(packet: &AgentPacket, capabilities: u32) -> Option<Vec<u8>> {
    if !matches!(packet, AgentPacket::Hello { .. }) {
        return None;
    }
    let mut frame = packet.encode();
    frame.extend_from_slice(&capabilities.to_be_bytes());
    Some(frame)
}

/// Đọc cờ khả năng từ khung Hello thô. Khung cũ (không có 4 byte cuối),
/// khung không phải Hello hoặc byte thừa không đúng 4 byte đều cho 0
/// (coi như agent cũ) thay vì lỗi, để teacher mới vẫn phục vụ được
/// agent cũ và chỉ xuống cấp gói xóa bài về dạng cũ.
pub fn hello_capabilities(frame: &[u8]) -> u32 {
    let Ok(packet @ AgentPacket::Hello { .. }) = AgentPacket::decode(frame) else {
        return 0;
    };
    let base_len = packet.encode().len();
    match frame.get(base_len..base_len + 4) {
        Some([a, b, c, d]) => u32::from_be_bytes([*a, *b, *c, *d]),
        _ => 0,
    }
}

/// Hello kèm khóa thiết bị riêng (hex 64 ký tự) nối sau cờ khả năng:
/// `[capabilities u32][len u16][token bytes]`. Teacher cũ bỏ qua byte
/// thừa; teacher mới dùng token để đăng ký/thu hồi từng máy. Token là
/// bí mật của riêng máy đó, sinh mới mỗi lần cài lại.
pub fn encode_hello_with_device(
    packet: &AgentPacket,
    capabilities: u32,
    device_token: &str,
) -> Option<Vec<u8>> {
    let mut frame = encode_hello_with_capabilities(packet, capabilities)?;
    let token = device_token.trim();
    if token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
        frame.extend_from_slice(&(token.len() as u16).to_be_bytes());
        frame.extend_from_slice(token.as_bytes());
    }
    Some(frame)
}

pub fn hello_device_token(frame: &[u8]) -> String {
    let Ok(packet @ AgentPacket::Hello { .. }) = AgentPacket::decode(frame) else {
        return String::new();
    };
    let base_len = packet.encode().len();
    let Some(rest) = frame.get(base_len + 4..) else {
        return String::new();
    };
    if rest.len() < 2 {
        return String::new();
    }
    let len = u16::from_be_bytes([rest[0], rest[1]]) as usize;
    if len != 64 || rest.len() < 2 + len {
        return String::new();
    }
    let token = String::from_utf8_lossy(&rest[2..2 + len]).into_owned();
    if token.bytes().all(|b| b.is_ascii_hexdigit()) {
        token.to_ascii_lowercase()
    } else {
        String::new()
    }
}

/// Hello kèm phiên bản agent sau khóa thiết bị: `[len u16][version]`.
/// Teacher cũ bỏ qua byte thừa.
pub fn encode_hello_with_device_version(
    packet: &AgentPacket,
    capabilities: u32,
    device_token: &str,
    version: &str,
) -> Option<Vec<u8>> {
    let mut frame = encode_hello_with_device(packet, capabilities, device_token)?;
    let v = version.trim();
    if !v.is_empty() && v.len() <= 32 {
        // Chỉ nối khi đã có khóa thiết bị để vị trí đọc xác định.
        if device_token.trim().len() == 64 {
            frame.extend_from_slice(&(v.len() as u16).to_be_bytes());
            frame.extend_from_slice(v.as_bytes());
        }
    }
    Some(frame)
}

pub fn hello_agent_version(frame: &[u8]) -> String {
    let Ok(packet @ AgentPacket::Hello { .. }) = AgentPacket::decode(frame) else {
        return String::new();
    };
    let base = packet.encode().len();
    let Some(rest) = frame.get(base + 4..) else {
        return String::new();
    };
    if rest.len() < 2 {
        return String::new();
    }
    let tlen = u16::from_be_bytes([rest[0], rest[1]]) as usize;
    if tlen != 64 || rest.len() < 2 + tlen + 2 {
        return String::new();
    }
    let vrest = &rest[2 + tlen..];
    let vlen = u16::from_be_bytes([vrest[0], vrest[1]]) as usize;
    if vlen == 0 || vlen > 32 || vrest.len() < 2 + vlen {
        return String::new();
    }
    let v = String::from_utf8_lossy(&vrest[2..2 + vlen]).into_owned();
    if crate::update::parse_version(&v).is_some() {
        v
    } else {
        String::new()
    }
}

impl TeacherPacket {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Self::Challenge { server_nonce } => {
                let mut e = Enc::new(100);
                e.str(server_nonce);
                e.finish()
            }
            Self::Welcome {
                accepted,
                message,
                thumb_interval_ms,
                server_nonce,
                proof,
            } => {
                let mut e = Enc::new(101);
                e.bool(*accepted);
                e.str(message);
                e.u32(*thumb_interval_ms);
                e.str(server_nonce);
                e.str(proof);
                e.finish()
            }
            Self::RequestThumb { request_id } => {
                let mut e = Enc::new(102);
                e.u64(*request_id);
                e.finish()
            }
            Self::LaunchApp {
                request_id,
                program,
                args,
                maximize,
            } => {
                let mut e = Enc::new(103);
                e.u64(*request_id);
                e.str(program);
                e.vec_str(args);
                e.bool(*maximize);
                e.finish()
            }
            Self::CloseApp {
                request_id,
                process_name,
                force,
            } => {
                let mut e = Enc::new(104);
                e.u64(*request_id);
                e.str(process_name);
                e.bool(*force);
                e.finish()
            }
            Self::CloseAllStudentApps {
                request_id,
                extra_preserve,
                force,
            } => {
                let mut e = Enc::new(105);
                e.u64(*request_id);
                e.vec_str(extra_preserve);
                e.bool(*force);
                e.finish()
            }
            Self::ClearDesktop {
                request_id,
                archive_first,
                preserve_shortcuts,
            } => {
                let mut e = Enc::new(106);
                e.u64(*request_id);
                e.bool(*archive_first);
                e.bool(*preserve_shortcuts);
                e.finish()
            }
            Self::PushFile {
                request_id,
                dest_subdir,
                filename,
                data,
                open_mode,
                open_subdir,
            } => {
                let mut e = Enc::new(107);
                e.u64(*request_id);
                e.str(dest_subdir);
                e.str(filename);
                e.bytes(data);
                e.u8(*open_mode);
                e.str(open_subdir);
                e.finish()
            }
            Self::CollectFiles {
                request_id,
                source_dir,
                max_bytes,
            } => {
                let mut e = Enc::new(108);
                e.u64(*request_id);
                e.str(source_dir);
                e.u64(*max_bytes);
                e.finish()
            }
            Self::Power {
                request_id,
                mode,
                delay_secs,
                reason,
            } => {
                let mut e = Enc::new(109);
                e.u64(*request_id);
                e.u8(*mode);
                e.u32(*delay_secs);
                e.str(reason);
                e.finish()
            }
            Self::SetHardInternetLock {
                request_id,
                enabled,
                teacher_lan_subnet,
            } => {
                let mut e = Enc::new(110);
                e.u64(*request_id);
                e.bool(*enabled);
                e.str(teacher_lan_subnet);
                e.finish()
            }
            Self::SetScreenLock {
                request_id,
                locked,
                message,
            } => {
                let mut e = Enc::new(111);
                e.u64(*request_id);
                e.bool(*locked);
                e.str(message);
                e.finish()
            }
            Self::SetStreamMode {
                request_id,
                hd,
                width,
                height,
                interval_ms,
                quality,
            } => {
                let mut e = Enc::new(112);
                e.u64(*request_id);
                e.bool(*hd);
                e.u16(*width);
                e.u16(*height);
                e.u32(*interval_ms);
                e.u8(*quality);
                e.finish()
            }
            Self::RequestCheckIn { request_id, prompt } => {
                let mut e = Enc::new(113);
                e.u64(*request_id);
                e.str(prompt);
                e.finish()
            }
            Self::CancelCheckIn { request_id } => {
                let mut e = Enc::new(114);
                e.u64(*request_id);
                e.finish()
            }
            Self::RemoteInput {
                request_id,
                kind,
                x,
                y,
                button,
                wheel,
                key_code,
                modifiers,
                text,
            } => {
                let mut e = Enc::new(115);
                e.u64(*request_id);
                e.u8(*kind);
                e.u16(*x);
                e.u16(*y);
                e.u8(*button);
                e.i16(*wheel);
                e.u16(*key_code);
                e.u8(*modifiers);
                e.str(text);
                e.finish()
            }
            Self::SetBubble {
                request_id,
                enabled,
                locked,
                machine_number,
                chat_enabled,
            } => {
                let mut e = Enc::new(116);
                e.u64(*request_id);
                e.bool(*enabled);
                e.bool(*locked);
                e.str(machine_number);
                e.bool(*chat_enabled);
                e.finish()
            }
            Self::ShowMessage {
                request_id,
                title,
                text,
            } => {
                let mut e = Enc::new(117);
                e.u64(*request_id);
                e.str(title);
                e.str(text);
                e.finish()
            }
            Self::SetRules {
                request_id,
                internet_lock,
                app_lock,
                sensitive_keywords,
                coccoc_lock,
            } => {
                let mut e = Enc::new(118);
                e.u64(*request_id);
                e.bool(*internet_lock);
                e.bool(*app_lock);
                e.bool(*sensitive_keywords);
                e.bool(*coccoc_lock);
                e.finish()
            }
            Self::SetUsbLock { request_id, locked } => {
                let mut e = Enc::new(119);
                e.u64(*request_id);
                e.bool(*locked);
                e.finish()
            }
            Self::DeleteCollectedFiles {
                request_id,
                source_dir,
                relative_paths,
                checks,
            } => {
                let mut e = Enc::new(120);
                e.u64(*request_id);
                e.str(source_dir);
                e.vec_str(relative_paths);
                // checks rỗng = gói dạng cũ cho agent chưa quảng bá
                // AGENT_CAP_DELETE_COLLECTED_CHECKS: kết thúc ngay sau
                // relative_paths, KHÔNG ghi cả số lượng 0. Agent cũ
                // kiểm tra byte thừa sẽ ngắt phiên nếu còn 4 byte đó;
                // agent mới decode checks rỗng và từ chối xóa
                // (fail-closed) thay vì xóa theo đường dẫn.
                if !checks.is_empty() {
                    e.u32(checks.len() as u32);
                    for (size, sha256_hex) in checks {
                        e.u64(*size);
                        e.str(sha256_hex);
                    }
                }
                e.finish()
            }
            Self::BroadcastStart {
                request_id,
                mode,
                label,
                fps,
            } => {
                let mut e = Enc::new(121);
                e.u64(*request_id);
                e.u8(*mode);
                e.str(label);
                e.u8(*fps);
                e.finish()
            }
            Self::BroadcastFrame {
                seq,
                width,
                height,
                jpeg_bytes,
            } => {
                let mut e = Enc::new(122);
                e.u64(*seq);
                e.u16(*width);
                e.u16(*height);
                e.bytes(jpeg_bytes);
                e.finish()
            }
            Self::BroadcastStop { request_id } => {
                let mut e = Enc::new(123);
                e.u64(*request_id);
                e.finish()
            }
            Self::BroadcastAudioStart {
                request_id,
                sample_rate,
                channels,
            } => {
                let mut e = Enc::new(124);
                e.u64(*request_id);
                e.u16(*sample_rate);
                e.u8(*channels);
                e.finish()
            }
            Self::BroadcastAudio {
                seq,
                timestamp_ms,
                pcm_bytes,
            } => {
                let mut e = Enc::new(125);
                e.u64(*seq);
                e.u64(*timestamp_ms);
                e.bytes(pcm_bytes);
                e.finish()
            }
            Self::BroadcastAudioStop { request_id } => {
                let mut e = Enc::new(126);
                e.u64(*request_id);
                e.finish()
            }
            Self::PairingResult {
                accepted,
                reason_code,
                attempts_left,
                message,
                server_nonce,
                sealed_password_hash,
            } => {
                let mut e = Enc::new(127);
                e.bool(*accepted);
                e.u8(*reason_code);
                e.u8(*attempts_left);
                e.str(message);
                e.str(server_nonce);
                e.bytes(sealed_password_hash);
                e.finish()
            }
            Self::SetTeacherPasswordHash {
                request_id,
                password_hash,
            } => {
                let mut e = Enc::new(128);
                e.u64(*request_id);
                e.str(password_hash);
                e.finish()
            }
            Self::BroadcastH264Start {
                request_id,
                width,
                height,
                fps,
                bitrate_kbps,
                sequence_header,
            } => {
                let mut e = Enc::new(129);
                e.u64(*request_id);
                e.u16(*width);
                e.u16(*height);
                e.u8(*fps);
                e.u32(*bitrate_kbps);
                e.bytes(sequence_header);
                e.finish()
            }
            Self::BroadcastH264Frame {
                seq,
                timestamp_ms,
                width,
                height,
                keyframe,
                data,
            } => {
                let mut e = Enc::new(130);
                e.u64(*seq);
                e.u64(*timestamp_ms);
                e.u16(*width);
                e.u16(*height);
                e.bool(*keyframe);
                e.bytes(data);
                e.finish()
            }
            Self::UpdateBegin {
                request_id,
                version,
                total_size,
                sha256_hex,
                signature,
                mode,
                apply_after_unix,
            } => {
                let mut e = Enc::new(131);
                e.u64(*request_id);
                e.str(version);
                e.u64(*total_size);
                e.str(sha256_hex);
                e.str(signature);
                e.u8(*mode);
                e.u64(*apply_after_unix);
                e.finish()
            }
            Self::UpdateChunk {
                request_id,
                offset,
                data,
            } => {
                let mut e = Enc::new(132);
                e.u64(*request_id);
                e.u64(*offset);
                e.bytes(data);
                e.finish()
            }
            Self::UpdateCommit { request_id } => {
                let mut e = Enc::new(133);
                e.u64(*request_id);
                e.finish()
            }
            Self::UpdateCancel { request_id } => {
                let mut e = Enc::new(134);
                e.u64(*request_id);
                e.finish()
            }
            Self::ExamStart {
                request_id,
                session_id,
                student_name,
                class_name,
                remaining_secs,
                show_score,
                payload,
            } => {
                let mut e = Enc::new(135);
                e.u64(*request_id);
                e.str(session_id);
                e.str(student_name);
                e.str(class_name);
                e.u32(*remaining_secs);
                e.bool(*show_score);
                e.str(payload);
                e.finish()
            }
            Self::ExamControl {
                request_id,
                session_id,
                action,
                remaining_secs,
                message,
            } => {
                let mut e = Enc::new(136);
                e.u64(*request_id);
                e.str(session_id);
                e.u8(*action);
                e.u32(*remaining_secs);
                e.str(message);
                e.finish()
            }
            Self::ExamReceipt {
                session_id,
                seq,
                submitted,
                message,
            } => {
                let mut e = Enc::new(137);
                e.str(session_id);
                e.u64(*seq);
                e.bool(*submitted);
                e.str(message);
                e.finish()
            }
            Self::ExamProbe {
                request_id,
                probe_id,
                expected_images,
                expected_image_bytes,
            } => {
                let mut e = Enc::new(138);
                e.u64(*request_id);
                e.str(probe_id);
                e.u32(*expected_images);
                e.u32(*expected_image_bytes);
                e.finish()
            }
            Self::ExamPracticalStart {
                request_id,
                session_id,
                config_text,
                folder_name,
                remaining_secs,
            } => {
                let mut e = Enc::new(139);
                e.u64(*request_id);
                e.str(session_id);
                e.str(config_text);
                e.str(folder_name);
                e.u32(*remaining_secs);
                e.finish()
            }
            Self::ExamPracticalFileChunk {
                request_id,
                session_id,
                transfer_id,
                relative_path,
                offset,
                total_size,
                sha256_hex,
                data,
            } => {
                let mut e = Enc::new(140);
                e.u64(*request_id);
                e.str(session_id);
                e.str(transfer_id);
                e.str(relative_path);
                e.u64(*offset);
                e.u64(*total_size);
                e.str(sha256_hex);
                e.bytes(data);
                e.finish()
            }
            Self::ExamPracticalControl {
                request_id,
                session_id,
                action,
                remaining_secs,
                message,
                payload,
            } => {
                let mut e = Enc::new(141);
                e.u64(*request_id);
                e.str(session_id);
                e.u8(*action);
                e.u32(*remaining_secs);
                e.str(message);
                e.str(payload);
                e.finish()
            }
            Self::ExamLobby {
                request_id,
                session_id,
                action,
                payload,
                message,
            } => {
                let mut e = Enc::new(142);
                e.u64(*request_id);
                e.str(session_id);
                e.u8(*action);
                e.str(payload);
                e.str(message);
                e.finish()
            }
        }
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let mut d = Dec::new(bytes);
        match d.u8()? {
            100 => Ok(Self::Challenge {
                server_nonce: d.str()?,
            }),
            101 => Ok(Self::Welcome {
                accepted: d.bool()?,
                message: d.str()?,
                thumb_interval_ms: d.u32()?,
                server_nonce: d.str()?,
                proof: d.str()?,
            }),
            102 => Ok(Self::RequestThumb {
                request_id: d.u64()?,
            }),
            103 => Ok(Self::LaunchApp {
                request_id: d.u64()?,
                program: d.str()?,
                args: d.vec_str()?,
                maximize: d.bool()?,
            }),
            104 => Ok(Self::CloseApp {
                request_id: d.u64()?,
                process_name: d.str()?,
                force: d.bool()?,
            }),
            105 => Ok(Self::CloseAllStudentApps {
                request_id: d.u64()?,
                extra_preserve: d.vec_str()?,
                force: d.bool()?,
            }),
            106 => Ok(Self::ClearDesktop {
                request_id: d.u64()?,
                archive_first: d.bool()?,
                preserve_shortcuts: d.bool()?,
            }),
            107 => {
                let request_id = d.u64()?;
                let dest_subdir = d.str_limit("PushFile.dest_subdir", MAX_PUSH_SUBDIR_CHARS)?;
                let filename = d.str_limit("PushFile.filename", MAX_PUSH_FILENAME_CHARS)?;
                let data = d.bytes()?;
                let open_mode = d.u8()?;
                if open_mode > PUSH_OPEN_FILE {
                    return Err(format!("PushFile.open_mode không hợp lệ: {open_mode}"));
                }
                let open_subdir = d.str_limit("PushFile.open_subdir", MAX_PUSH_SUBDIR_CHARS)?;
                if dest_subdir.chars().any(|c| c.is_control())
                    || filename.chars().any(|c| c.is_control())
                    || open_subdir.chars().any(|c| c.is_control())
                {
                    return Err(
                        "PushFile chứa ký tự điều khiển trong đường dẫn/tên tệp".to_string()
                    );
                }
                let packet = Self::PushFile {
                    request_id,
                    dest_subdir,
                    filename,
                    data,
                    open_mode,
                    open_subdir,
                };
                d.finish("PushFile")?;
                Ok(packet)
            }
            108 => Ok(Self::CollectFiles {
                request_id: d.u64()?,
                source_dir: d.str()?,
                max_bytes: d.u64()?,
            }),
            109 => Ok(Self::Power {
                request_id: d.u64()?,
                mode: d.u8()?,
                delay_secs: d.u32()?,
                reason: d.str()?,
            }),
            110 => Ok(Self::SetHardInternetLock {
                request_id: d.u64()?,
                enabled: d.bool()?,
                teacher_lan_subnet: d.str()?,
            }),
            111 => Ok(Self::SetScreenLock {
                request_id: d.u64()?,
                locked: d.bool()?,
                message: d.str()?,
            }),
            112 => Ok(Self::SetStreamMode {
                request_id: d.u64()?,
                hd: d.bool()?,
                width: d.u16()?,
                height: d.u16()?,
                interval_ms: d.u32()?,
                quality: d.u8()?,
            }),
            113 => Ok(Self::RequestCheckIn {
                request_id: d.u64()?,
                prompt: d.str()?,
            }),
            114 => Ok(Self::CancelCheckIn {
                request_id: d.u64()?,
            }),
            115 => {
                let request_id = d.u64()?;
                let kind = d.u8()?;
                if !(REMOTE_INPUT_MOVE..=REMOTE_INPUT_TEXT).contains(&kind) {
                    return Err(format!("RemoteInput.kind không hợp lệ: {kind}"));
                }
                let x = d.u16()?;
                let y = d.u16()?;
                if x > 1000 || y > 1000 {
                    return Err(format!(
                        "RemoteInput tọa độ permille ngoài 0..=1000: x={x}, y={y}"
                    ));
                }
                let button = d.u8()?;
                if button > 2 {
                    return Err(format!("RemoteInput.button không hợp lệ: {button}"));
                }
                let wheel = d.i16()?;
                let key_code = d.u16()?;
                let modifiers = d.u8()?;
                if modifiers & !0x0F != 0 {
                    return Err(format!(
                        "RemoteInput.modifiers có bit không hợp lệ: {modifiers:#04x}"
                    ));
                }
                Ok(Self::RemoteInput {
                    request_id,
                    kind,
                    x,
                    y,
                    button,
                    wheel,
                    key_code,
                    modifiers,
                    text: d.str_limit("RemoteInput.text", MAX_REMOTE_INPUT_TEXT_CHARS)?,
                })
            }
            116 => Ok(Self::SetBubble {
                request_id: d.u64()?,
                enabled: d.bool()?,
                locked: d.bool()?,
                machine_number: d
                    .str_limit("SetBubble.machine_number", MAX_MACHINE_NUMBER_CHARS)?,
                chat_enabled: d.bool()?,
            }),
            117 => Ok(Self::ShowMessage {
                request_id: d.u64()?,
                title: d.str_limit("ShowMessage.title", MAX_SHOW_MESSAGE_TITLE_CHARS)?,
                text: d.str_limit("ShowMessage.text", MAX_SHOW_MESSAGE_TEXT_CHARS)?,
            }),
            118 => {
                let packet = Self::SetRules {
                    request_id: d.u64()?,
                    internet_lock: d.bool_strict("SetRules.internet_lock")?,
                    app_lock: d.bool_strict("SetRules.app_lock")?,
                    sensitive_keywords: d.bool_strict("SetRules.sensitive_keywords")?,
                    coccoc_lock: d.bool_strict("SetRules.coccoc_lock")?,
                };
                d.finish("SetRules")?;
                Ok(packet)
            }
            119 => {
                let packet = Self::SetUsbLock {
                    request_id: d.u64()?,
                    locked: d.bool_strict("SetUsbLock.locked")?,
                };
                d.finish("SetUsbLock")?;
                Ok(packet)
            }
            120 => {
                let request_id = d.u64()?;
                let source_dir = d.str_limit("DeleteCollectedFiles.source_dir", 256)?;
                let relative_paths = d.vec_str()?;
                if relative_paths.is_empty() || relative_paths.len() > MAX_DELETE_COLLECTED_FILES {
                    return Err(format!(
                        "DeleteCollectedFiles.relative_paths phải có 1..={MAX_DELETE_COLLECTED_FILES} tệp, nhận {}",
                        relative_paths.len()
                    ));
                }
                for path in &relative_paths {
                    validate_text_limit(
                        "DeleteCollectedFiles.relative_paths[]",
                        path,
                        MAX_DELETE_RELATIVE_PATH_CHARS,
                    )?;
                    if path.trim().is_empty() || path.chars().any(|c| c.is_control()) {
                        return Err(
                            "DeleteCollectedFiles.relative_paths chứa đường dẫn rỗng/ký tự điều khiển"
                                .to_string(),
                        );
                    }
                }
                // Gói cũ (trước H3) kết thúc ngay sau relative_paths:
                // checks rỗng, agent sẽ từ chối xóa vì không kiểm chứng
                // được nội dung. Gói mới mang checks song song từng tệp.
                let checks = if d.pos == d.buf.len() {
                    Vec::new()
                } else {
                    let n = d.u32()? as usize;
                    if n != relative_paths.len() {
                        return Err(format!(
                            "DeleteCollectedFiles.checks phải song song relative_paths ({} mục), nhận {n}",
                            relative_paths.len()
                        ));
                    }
                    let mut checks = Vec::with_capacity(n);
                    for _ in 0..n {
                        let size = d.u64()?;
                        let sha256_hex = d.str()?;
                        if sha256_hex.len() != 64
                            || !sha256_hex.bytes().all(|b| b.is_ascii_hexdigit())
                        {
                            return Err(
                                "DeleteCollectedFiles.checks chứa SHA-256 không hợp lệ (cần 64 ký tự hex)"
                                    .to_string(),
                            );
                        }
                        checks.push((size, sha256_hex.to_ascii_lowercase()));
                    }
                    checks
                };
                let packet = Self::DeleteCollectedFiles {
                    request_id,
                    source_dir,
                    relative_paths,
                    checks,
                };
                d.finish("DeleteCollectedFiles")?;
                Ok(packet)
            }
            121 => {
                let request_id = d.u64()?;
                let mode = d.u8()?;
                if mode != BROADCAST_MODE_LOCKED && mode != BROADCAST_MODE_WINDOW {
                    return Err(format!(
                        "BroadcastStart.mode phải là {BROADCAST_MODE_LOCKED} hoặc {BROADCAST_MODE_WINDOW}, nhận {mode}"
                    ));
                }
                let label = d.str_limit("BroadcastStart.label", MAX_BROADCAST_LABEL_CHARS)?;
                let fps = d.u8()?;
                if !(1..=30).contains(&fps) {
                    return Err(format!("BroadcastStart.fps phải trong 1..=30, nhận {fps}"));
                }
                d.finish("BroadcastStart")?;
                Ok(Self::BroadcastStart {
                    request_id,
                    mode,
                    label,
                    fps,
                })
            }
            122 => {
                let seq = d.u64()?;
                let width = d.u16()?;
                let height = d.u16()?;
                let jpeg_bytes = d.bytes()?;
                if width == 0 || height == 0 {
                    return Err("BroadcastFrame.width/height phải > 0".to_string());
                }
                if jpeg_bytes.is_empty() || jpeg_bytes.len() > MAX_BROADCAST_JPEG_BYTES {
                    return Err(format!(
                        "BroadcastFrame.jpeg_bytes phải có 1..={MAX_BROADCAST_JPEG_BYTES} bytes, nhận {}",
                        jpeg_bytes.len()
                    ));
                }
                d.finish("BroadcastFrame")?;
                Ok(Self::BroadcastFrame {
                    seq,
                    width,
                    height,
                    jpeg_bytes,
                })
            }
            123 => {
                let request_id = d.u64()?;
                d.finish("BroadcastStop")?;
                Ok(Self::BroadcastStop { request_id })
            }
            124 => {
                let request_id = d.u64()?;
                let sample_rate = d.u16()?;
                if !(8_000..=48_000).contains(&sample_rate) {
                    return Err(format!(
                        "BroadcastAudioStart.sample_rate phải trong 8000..=48000, nhận {sample_rate}"
                    ));
                }
                let channels = d.u8()?;
                if !(1..=2).contains(&channels) {
                    return Err(format!(
                        "BroadcastAudioStart.channels phải trong 1..=2, nhận {channels}"
                    ));
                }
                d.finish("BroadcastAudioStart")?;
                Ok(Self::BroadcastAudioStart {
                    request_id,
                    sample_rate,
                    channels,
                })
            }
            125 => {
                let seq = d.u64()?;
                let timestamp_ms = d.u64()?;
                let pcm_bytes = d.bytes()?;
                if pcm_bytes.is_empty()
                    || pcm_bytes.len() % 2 != 0
                    || pcm_bytes.len() > MAX_BROADCAST_AUDIO_PCM_BYTES
                {
                    return Err(format!(
                        "BroadcastAudio.pcm_bytes phải chẵn và có 2..={MAX_BROADCAST_AUDIO_PCM_BYTES} bytes, nhận {}",
                        pcm_bytes.len()
                    ));
                }
                d.finish("BroadcastAudio")?;
                Ok(Self::BroadcastAudio {
                    seq,
                    timestamp_ms,
                    pcm_bytes,
                })
            }
            126 => {
                let request_id = d.u64()?;
                d.finish("BroadcastAudioStop")?;
                Ok(Self::BroadcastAudioStop { request_id })
            }
            127 => {
                let accepted = d.bool_strict("PairingResult.accepted")?;
                let reason_code = d.u8()?;
                if reason_code > crate::pairing::PAIRING_PASSWORD_NOT_SET {
                    return Err(format!(
                        "PairingResult.reason_code không hợp lệ: {reason_code}"
                    ));
                }
                if accepted != (reason_code == crate::pairing::PAIRING_OK) {
                    return Err("PairingResult.accepted không khớp reason_code".to_string());
                }
                let attempts_left = d.u8()?;
                if attempts_left > crate::pairing::PAIRING_MAX_ATTEMPTS {
                    return Err(format!(
                        "PairingResult.attempts_left vượt giới hạn: {attempts_left}"
                    ));
                }
                let message = d.str_limit("PairingResult.message", 512)?;
                let server_nonce = d.str_limit("PairingResult.server_nonce", 128)?;
                let sealed_password_hash = d.bytes()?;
                // Hash qlpm3 dài ~140 ký tự + dòng khóa công khai cập
                // nhật ~84 ký tự + thẻ AEAD 16 byte; trần 512 chặn gói
                // rác, và gói từ chối tuyệt đối không mang dữ liệu.
                if sealed_password_hash.len() > 512 {
                    return Err("PairingResult.sealed_password_hash quá dài".to_string());
                }
                if accepted && sealed_password_hash.len() <= AEAD_TAG_BYTES {
                    return Err(
                        "PairingResult được chấp nhận nhưng thiếu hash niêm phong".to_string()
                    );
                }
                if !accepted && !sealed_password_hash.is_empty() {
                    return Err(
                        "PairingResult bị từ chối nhưng vẫn mang dữ liệu niêm phong".to_string()
                    );
                }
                d.finish("PairingResult")?;
                Ok(Self::PairingResult {
                    accepted,
                    reason_code,
                    attempts_left,
                    message,
                    server_nonce,
                    sealed_password_hash,
                })
            }
            128 => {
                let request_id = d.u64()?;
                let password_hash = d.str_limit("SetTeacherPasswordHash.password_hash", 256)?;
                if !crate::password::is_current_password_hash(&password_hash) {
                    return Err(
                        "SetTeacherPasswordHash.password_hash không phải hash qlpm3 hợp lệ"
                            .to_string(),
                    );
                }
                d.finish("SetTeacherPasswordHash")?;
                Ok(Self::SetTeacherPasswordHash {
                    request_id,
                    password_hash,
                })
            }
            129 => {
                let request_id = d.u64()?;
                let width = d.u16()?;
                let height = d.u16()?;
                let fps = d.u8()?;
                let bitrate_kbps = d.u32()?;
                let sequence_header = d.bytes()?;
                if width < 64 || height < 64 || width % 2 != 0 || height % 2 != 0 {
                    return Err(format!(
                        "BroadcastH264Start.width/height phải chẵn và >= 64, nhận {width}x{height}"
                    ));
                }
                if !(1..=30).contains(&fps) {
                    return Err(format!(
                        "BroadcastH264Start.fps phải trong 1..=30, nhận {fps}"
                    ));
                }
                if !(100..=20_000).contains(&bitrate_kbps) {
                    return Err(format!(
                        "BroadcastH264Start.bitrate_kbps phải trong 100..=20000, nhận {bitrate_kbps}"
                    ));
                }
                if sequence_header.len() > MAX_BROADCAST_H264_SEQUENCE_HEADER_BYTES {
                    return Err(format!(
                        "BroadcastH264Start.sequence_header phải có tối đa {MAX_BROADCAST_H264_SEQUENCE_HEADER_BYTES} bytes, nhận {}",
                        sequence_header.len()
                    ));
                }
                d.finish("BroadcastH264Start")?;
                Ok(Self::BroadcastH264Start {
                    request_id,
                    width,
                    height,
                    fps,
                    bitrate_kbps,
                    sequence_header,
                })
            }
            130 => {
                let seq = d.u64()?;
                let timestamp_ms = d.u64()?;
                let width = d.u16()?;
                let height = d.u16()?;
                let keyframe = d.bool_strict("BroadcastH264Frame.keyframe")?;
                let data = d.bytes()?;
                if width < 64 || height < 64 || width % 2 != 0 || height % 2 != 0 {
                    return Err(format!(
                        "BroadcastH264Frame.width/height phải chẵn và >= 64, nhận {width}x{height}"
                    ));
                }
                if data.is_empty() || data.len() > MAX_BROADCAST_H264_BYTES {
                    return Err(format!(
                        "BroadcastH264Frame.data phải có 1..={MAX_BROADCAST_H264_BYTES} bytes, nhận {}",
                        data.len()
                    ));
                }
                d.finish("BroadcastH264Frame")?;
                Ok(Self::BroadcastH264Frame {
                    seq,
                    timestamp_ms,
                    width,
                    height,
                    keyframe,
                    data,
                })
            }
            131 => {
                let packet = Self::UpdateBegin {
                    request_id: d.u64()?,
                    version: d.str_limit("UpdateBegin.version", 32)?,
                    total_size: d.u64()?,
                    sha256_hex: d.str_limit("UpdateBegin.sha256", 64)?,
                    signature: d.str_limit(
                        "UpdateBegin.signature",
                        crate::update::UPDATE_SIGNATURE_HEX_LEN,
                    )?,
                    mode: d.u8()?,
                    apply_after_unix: d.u64()?,
                };
                if let Self::UpdateBegin {
                    total_size, mode, ..
                } = &packet
                {
                    if *total_size == 0
                        || *total_size > crate::update::MAX_UPDATE_BYTES
                        || !(1..=3).contains(mode)
                    {
                        return Err("UpdateBegin không hợp lệ (dung lượng/chế độ)".into());
                    }
                }
                d.finish("UpdateBegin")?;
                Ok(packet)
            }
            132 => {
                let packet = Self::UpdateChunk {
                    request_id: d.u64()?,
                    offset: d.u64()?,
                    data: d.bytes()?,
                };
                if let Self::UpdateChunk { data, .. } = &packet {
                    if data.is_empty() || data.len() > crate::update::UPDATE_CHUNK_BYTES {
                        return Err("UpdateChunk.data vượt giới hạn".into());
                    }
                }
                d.finish("UpdateChunk")?;
                Ok(packet)
            }
            133 => {
                let id = d.u64()?;
                d.finish("UpdateCommit")?;
                Ok(Self::UpdateCommit { request_id: id })
            }
            134 => {
                let id = d.u64()?;
                d.finish("UpdateCancel")?;
                Ok(Self::UpdateCancel { request_id: id })
            }
            135 => {
                let packet = Self::ExamStart {
                    request_id: d.u64()?,
                    session_id: d.str_limit("ExamStart.session_id", MAX_EXAM_SESSION_CHARS)?,
                    student_name: d.str_limit("ExamStart.student_name", MAX_EXAM_NAME_CHARS)?,
                    class_name: d.str_limit("ExamStart.class_name", MAX_EXAM_NAME_CHARS)?,
                    remaining_secs: d.u32()?,
                    show_score: d.bool_strict("ExamStart.show_score")?,
                    payload: d.str_bytes_limit("ExamStart.payload", MAX_EXAM_PAYLOAD_BYTES)?,
                };
                if let Self::ExamStart {
                    session_id,
                    payload,
                    ..
                } = &packet
                {
                    if session_id.trim().is_empty() {
                        return Err("ExamStart.session_id không được rỗng".to_string());
                    }
                    if payload.is_empty() {
                        return Err("ExamStart.payload không được rỗng".to_string());
                    }
                }
                d.finish("ExamStart")?;
                Ok(packet)
            }
            136 => {
                let packet = Self::ExamControl {
                    request_id: d.u64()?,
                    session_id: d.str_limit("ExamControl.session_id", MAX_EXAM_SESSION_CHARS)?,
                    action: d.u8()?,
                    remaining_secs: d.u32()?,
                    message: d.str_limit("ExamControl.message", MAX_EXAM_MESSAGE_CHARS)?,
                };
                if let Self::ExamControl { session_id, .. } = &packet {
                    if session_id.trim().is_empty() {
                        return Err("ExamControl.session_id không được rỗng".to_string());
                    }
                }
                d.finish("ExamControl")?;
                Ok(packet)
            }
            137 => {
                let packet = Self::ExamReceipt {
                    session_id: d.str_limit("ExamReceipt.session_id", MAX_EXAM_SESSION_CHARS)?,
                    seq: d.u64()?,
                    submitted: d.bool_strict("ExamReceipt.submitted")?,
                    message: d.str_limit("ExamReceipt.message", MAX_EXAM_MESSAGE_CHARS)?,
                };
                if let Self::ExamReceipt { session_id, .. } = &packet {
                    if session_id.trim().is_empty() {
                        return Err("ExamReceipt.session_id không được rỗng".to_string());
                    }
                }
                d.finish("ExamReceipt")?;
                Ok(packet)
            }
            138 => {
                let packet = Self::ExamProbe {
                    request_id: d.u64()?,
                    probe_id: d.str_limit("ExamProbe.probe_id", MAX_EXAM_PROBE_CHARS)?,
                    expected_images: d.u32()?,
                    expected_image_bytes: d.u32()?,
                };
                if let Self::ExamProbe { probe_id, .. } = &packet {
                    if probe_id.trim().is_empty() {
                        return Err("ExamProbe.probe_id không được rỗng".to_string());
                    }
                }
                d.finish("ExamProbe")?;
                Ok(packet)
            }
            139 => {
                let packet = Self::ExamPracticalStart {
                    request_id: d.u64()?,
                    session_id: d
                        .str_limit("ExamPracticalStart.session_id", MAX_EXAM_SESSION_CHARS)?,
                    config_text: d.str_bytes_limit(
                        "ExamPracticalStart.config_text",
                        MAX_PRACTICAL_CONFIG_BYTES,
                    )?,
                    folder_name: d
                        .str_limit("ExamPracticalStart.folder_name", MAX_PRACTICAL_PATH_CHARS)?,
                    remaining_secs: d.u32()?,
                };
                if let Self::ExamPracticalStart {
                    session_id,
                    config_text,
                    folder_name,
                    ..
                } = &packet
                {
                    if session_id.trim().is_empty()
                        || config_text.is_empty()
                        || folder_name.trim().is_empty()
                    {
                        return Err("ExamPracticalStart không hợp lệ".to_string());
                    }
                }
                d.finish("ExamPracticalStart")?;
                Ok(packet)
            }
            140 => {
                let packet = Self::ExamPracticalFileChunk {
                    request_id: d.u64()?,
                    session_id: d
                        .str_limit("ExamPracticalFileChunk.session_id", MAX_EXAM_SESSION_CHARS)?,
                    transfer_id: d
                        .str_limit("ExamPracticalFileChunk.transfer_id", MAX_EXAM_SESSION_CHARS)?,
                    relative_path: d.str_limit(
                        "ExamPracticalFileChunk.relative_path",
                        MAX_PRACTICAL_PATH_CHARS,
                    )?,
                    offset: d.u64()?,
                    total_size: d.u64()?,
                    sha256_hex: d.str_limit("ExamPracticalFileChunk.sha256_hex", 64)?,
                    data: d.bytes()?,
                };
                if let Self::ExamPracticalFileChunk {
                    session_id,
                    transfer_id,
                    relative_path,
                    offset,
                    total_size,
                    sha256_hex,
                    data,
                    ..
                } = &packet
                {
                    if session_id.trim().is_empty()
                        || transfer_id.trim().is_empty()
                        || relative_path.trim().is_empty()
                        || sha256_hex.len() != 64
                        || data.len() > MAX_PRACTICAL_CHUNK_BYTES
                        || offset.saturating_add(data.len() as u64) > *total_size
                        || *total_size > crate::practical::MAX_STARTER_TOTAL_BYTES
                    {
                        return Err("ExamPracticalFileChunk không hợp lệ".to_string());
                    }
                }
                d.finish("ExamPracticalFileChunk")?;
                Ok(packet)
            }
            141 => {
                let packet = Self::ExamPracticalControl {
                    request_id: d.u64()?,
                    session_id: d
                        .str_limit("ExamPracticalControl.session_id", MAX_EXAM_SESSION_CHARS)?,
                    action: d.u8()?,
                    remaining_secs: d.u32()?,
                    message: d.str_limit("ExamPracticalControl.message", MAX_EXAM_MESSAGE_CHARS)?,
                    payload: d.str_bytes_limit(
                        "ExamPracticalControl.payload",
                        MAX_PRACTICAL_MANIFEST_BYTES,
                    )?,
                };
                if let Self::ExamPracticalControl {
                    session_id, action, ..
                } = &packet
                {
                    if session_id.trim().is_empty() || !(1..=7).contains(action) {
                        return Err("ExamPracticalControl không hợp lệ".to_string());
                    }
                }
                d.finish("ExamPracticalControl")?;
                Ok(packet)
            }
            142 => {
                let packet = Self::ExamLobby {
                    request_id: d.u64()?,
                    session_id: d.str_limit("ExamLobby.session_id", MAX_EXAM_SESSION_CHARS)?,
                    action: d.u8()?,
                    payload: d
                        .str_bytes_limit("ExamLobby.payload", MAX_EXAM_LOBBY_PAYLOAD_BYTES)?,
                    message: d.str_limit("ExamLobby.message", MAX_EXAM_MESSAGE_CHARS)?,
                };
                if let Self::ExamLobby {
                    session_id, action, ..
                } = &packet
                {
                    if session_id.trim().is_empty()
                        || !(EXAM_LOBBY_OPEN..=EXAM_LOBBY_CLOSE).contains(action)
                    {
                        return Err("ExamLobby không hợp lệ".to_string());
                    }
                }
                d.finish("ExamLobby")?;
                Ok(packet)
            }
            tag => Err(format!("Mã gói TeacherPacket không hợp lệ: {tag}")),
        }
    }

    pub fn write_to<W: Write>(&self, w: &mut W) -> Result<(), String> {
        write_frame(w, &self.encode())
    }

    pub fn read_from<R: Read>(r: &mut R) -> Result<Self, String> {
        let raw = read_frame(r)?;
        Self::decode(&raw)
    }
}

// ---------------------------------------------------------------------------
// Challenge-response proofs and the encrypted session (C1/C3)
// ---------------------------------------------------------------------------

fn proof_with_label(
    label: &str,
    secret: &str,
    agent_nonce: &str,
    server_nonce: &str,
    machine_id: &str,
) -> String {
    let msg = format!("{label}|{agent_nonce}|{server_nonce}|{machine_id}");
    hex_encode(&hmac_sha256(secret.as_bytes(), msg.as_bytes()))
}

/// Proof an agent sends in `Hello` to show it knows the room secret, bound to
/// both nonces and its machine_id (anti-replay, anti-impersonation).
pub fn agent_proof(
    secret: &str,
    agent_nonce: &str,
    server_nonce: &str,
    machine_id: &str,
) -> String {
    proof_with_label(
        "qlpm-agent-proof",
        secret,
        agent_nonce,
        server_nonce,
        machine_id,
    )
}

/// Proof the teacher sends in `Welcome` so the agent can verify it is talking
/// to the real teacher (distinct label from the agent proof).
pub fn teacher_proof(
    secret: &str,
    agent_nonce: &str,
    server_nonce: &str,
    machine_id: &str,
) -> String {
    proof_with_label(
        "qlpm-teacher-proof",
        secret,
        agent_nonce,
        server_nonce,
        machine_id,
    )
}

fn derive_direction_key(
    secret: &str,
    label: &str,
    agent_nonce: &str,
    server_nonce: &str,
) -> [u8; 32] {
    let msg = format!("{label}|{agent_nonce}|{server_nonce}");
    hmac_sha256(secret.as_bytes(), msg.as_bytes())
}

/// Encrypted, authenticated session after the handshake. Every frame after
/// `Welcome` is sealed with ChaCha20-Poly1305 under a per-direction key
/// derived from the room secret and both handshake nonces. The AEAD nonce is
/// `direction(4 bytes) || counter(u64 BE)`; `open` only accepts the exact next
/// counter, so replayed or reordered frames are rejected.
///
/// Clone the session to split read/write threads: use one clone only for
/// sealing and the other only for opening (each direction has its own key and
/// counter, so the two clones never reuse a nonce).
#[derive(Debug, Clone)]
pub struct SecureSession {
    send_key: [u8; 32],
    recv_key: [u8; 32],
    send_dir: [u8; 4],
    recv_dir: [u8; 4],
    send_counter: u64,
    recv_counter: u64,
}

impl SecureSession {
    pub fn new(secret: &str, agent_nonce: &str, server_nonce: &str, is_teacher: bool) -> Self {
        let t2a = derive_direction_key(secret, "qlpm-key-t2a", agent_nonce, server_nonce);
        let a2t = derive_direction_key(secret, "qlpm-key-a2t", agent_nonce, server_nonce);
        if is_teacher {
            Self {
                send_key: t2a,
                recv_key: a2t,
                send_dir: *b"T2A\0",
                recv_dir: *b"A2T\0",
                send_counter: 0,
                recv_counter: 0,
            }
        } else {
            Self {
                send_key: a2t,
                recv_key: t2a,
                send_dir: *b"A2T\0",
                recv_dir: *b"T2A\0",
                send_counter: 0,
                recv_counter: 0,
            }
        }
    }

    fn nonce_and_aad(dir: &[u8; 4], counter: u64) -> ([u8; 12], Vec<u8>) {
        let mut nonce = [0u8; 12];
        nonce[..4].copy_from_slice(dir);
        nonce[4..].copy_from_slice(&counter.to_be_bytes());
        let mut aad = Vec::with_capacity(24);
        aad.extend_from_slice(b"qlpm-session-v1|");
        aad.extend_from_slice(dir);
        aad.extend_from_slice(&counter.to_be_bytes());
        (nonce, aad)
    }

    /// Seal one plaintext frame. Returns `ciphertext || tag`.
    pub fn seal(&mut self, pt: &[u8]) -> Vec<u8> {
        let counter = self.send_counter;
        self.send_counter = counter
            .checked_add(1)
            .expect("SecureSession send counter overflow: reconnect required");
        let (nonce, aad) = Self::nonce_and_aad(&self.send_dir, counter);
        aead_seal(&self.send_key, &nonce, &aad, pt)
    }

    /// Open one sealed frame. Only the exact next expected counter is
    /// accepted, which rejects replays and out-of-order frames. On failure the
    /// expected counter is left unchanged.
    pub fn open(&mut self, ct: &[u8]) -> Result<Vec<u8>, String> {
        let (nonce, aad) = Self::nonce_and_aad(&self.recv_dir, self.recv_counter);
        let pt = aead_open(&self.recv_key, &nonce, &aad, ct)
            .ok_or_else(|| "Khung mã hóa không xác thực được (sai khóa/phát lại)".to_string())?;
        self.recv_counter = self
            .recv_counter
            .checked_add(1)
            .ok_or_else(|| "SecureSession receive counter overflow".to_string())?;
        Ok(pt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn agent_and_teacher_packets_roundtrip_binary_and_utf8() {
        let ap = AgentPacket::ScreenThumb {
            width: 320,
            height: 180,
            format: "jpeg".into(),
            image_bytes: vec![0xFF, 0xD8, 0xFF, 0xE0, 0xFF, 0xD9],
        };
        let mut buf = Vec::new();
        ap.write_to(&mut buf).unwrap();
        let dec = AgentPacket::read_from(&mut Cursor::new(buf)).unwrap();
        assert_eq!(dec, ap);

        let ci = AgentPacket::StudentCheckIn {
            student_name: "Nguyễn Minh Anh".into(),
            class_name: "7A".into(),
        };
        let mut cbuf = Vec::new();
        ci.write_to(&mut cbuf).unwrap();
        assert_eq!(AgentPacket::read_from(&mut Cursor::new(cbuf)).unwrap(), ci);

        // Gửi cả thư mục: dest_subdir lồng nhau + gói cuối mở thư mục gốc.
        let tp = TeacherPacket::PushFile {
            request_id: 99,
            dest_subdir: "BaiTap/BaiTapTin7/HinhAnh".into(),
            filename: "Đề_Lẻ_Tin7.docx".into(),
            data: vec![0x50, 0x4B, 0x03, 0x04, 0x99],
            open_mode: PUSH_OPEN_FOLDER,
            open_subdir: "BaiTap/BaiTapTin7".into(),
        };
        let mut tbuf = Vec::new();
        tp.write_to(&mut tbuf).unwrap();
        let tdec = TeacherPacket::read_from(&mut Cursor::new(tbuf)).unwrap();
        assert_eq!(tdec, tp);

        for mode in [PUSH_OPEN_NONE, PUSH_OPEN_FOLDER, PUSH_OPEN_FILE] {
            let pkt = TeacherPacket::PushFile {
                request_id: 100,
                dest_subdir: "BaiTap".into(),
                filename: "De.txt".into(),
                data: b"de".to_vec(),
                open_mode: mode,
                open_subdir: String::new(),
            };
            assert_eq!(TeacherPacket::decode(&pkt.encode()).unwrap(), pkt);
        }
        // open_mode lạ bị từ chối khi decode, không đoán mò.
        let bad = TeacherPacket::PushFile {
            request_id: 101,
            dest_subdir: "BaiTap".into(),
            filename: "De.txt".into(),
            data: b"de".to_vec(),
            open_mode: 9,
            open_subdir: String::new(),
        };
        assert!(TeacherPacket::decode(&bad.encode()).is_err());

        let sm = TeacherPacket::SetStreamMode {
            request_id: 100,
            hd: true,
            width: 1280,
            height: 720,
            interval_ms: 700,
            quality: 72,
        };
        let mut sbuf = Vec::new();
        sm.write_to(&mut sbuf).unwrap();
        assert_eq!(
            TeacherPacket::read_from(&mut Cursor::new(sbuf)).unwrap(),
            sm
        );

        let rc = TeacherPacket::RequestCheckIn {
            request_id: 101,
            prompt: "Nhập họ tên và lớp".into(),
        };
        let mut rbuf = Vec::new();
        rc.write_to(&mut rbuf).unwrap();
        assert_eq!(
            TeacherPacket::read_from(&mut Cursor::new(rbuf)).unwrap(),
            rc
        );
    }

    #[test]
    fn hello_challenge_welcome_roundtrip() {
        let hello = AgentPacket::Hello {
            machine_id: "MAY01".into(),
            hostname: "PC-01".into(),
            student_name: "Nguyễn Văn A".into(),
            mac_address: "AA:BB:CC:DD:EE:01".into(),
            agent_nonce: "00112233445566778899aabbccddeeff".into(),
            proof: "ab".repeat(32),
        };
        assert_eq!(AgentPacket::decode(&hello.encode()).unwrap(), hello);

        let challenge = TeacherPacket::Challenge {
            server_nonce: "ffeeddccbbaa99887766554433221100".into(),
        };
        assert_eq!(
            TeacherPacket::decode(&challenge.encode()).unwrap(),
            challenge
        );

        let welcome = TeacherPacket::Welcome {
            accepted: true,
            message: "OK".into(),
            thumb_interval_ms: 2500,
            server_nonce: "ffeeddccbbaa99887766554433221100".into(),
            proof: "cd".repeat(32),
        };
        assert_eq!(TeacherPacket::decode(&welcome.encode()).unwrap(), welcome);
    }

    #[test]
    fn proofs_are_label_separated_and_bound() {
        let secret = "test-room-secret-0123456789abcdef";
        let a = agent_proof(secret, "aa", "bb", "MAY01");
        let t = teacher_proof(secret, "aa", "bb", "MAY01");
        assert_ne!(a, t);
        assert_eq!(a.len(), 64);
        // Bound to machine_id and both nonces.
        assert_ne!(a, agent_proof(secret, "aa", "bb", "MAY02"));
        assert_ne!(a, agent_proof(secret, "aa", "cc", "MAY01"));
        assert_ne!(a, agent_proof(secret, "dd", "bb", "MAY01"));
        assert_ne!(
            a,
            agent_proof("other-secret-0123456789abcdef00", "aa", "bb", "MAY01")
        );
    }

    #[test]
    fn secure_session_roundtrip_replay_and_tamper() {
        let secret = "test-room-secret-0123456789abcdef";
        let mut teacher = SecureSession::new(secret, "agentnonce", "servernonce", true);
        let mut agent = SecureSession::new(secret, "agentnonce", "servernonce", false);

        // Teacher -> agent, two frames in order.
        let c1 = teacher.seal(b"lock");
        let c2 = teacher.seal(b"unlock");
        // Out-of-order frame must be rejected, then in-order still works.
        assert!(agent.open(&c2).is_err());
        assert_eq!(agent.open(&c1).unwrap(), b"lock");
        // Replay of an already-opened frame must be rejected.
        assert!(agent.open(&c1).is_err());
        assert_eq!(agent.open(&c2).unwrap(), b"unlock");

        // Agent -> teacher.
        let h1 = agent.seal(b"heartbeat");
        assert_eq!(teacher.open(&h1).unwrap(), b"heartbeat");
        assert!(teacher.open(&h1).is_err());

        // Tampered frame and wrong-secret session must fail.
        let c3 = teacher.seal(b"power");
        let mut bad = c3.clone();
        bad[0] ^= 1;
        assert!(agent.open(&bad).is_err());
        assert_eq!(agent.open(&c3).unwrap(), b"power");

        let mut impostor = SecureSession::new(
            "wrong-secret-0123456789abcdef00",
            "agentnonce",
            "servernonce",
            true,
        );
        let forged = impostor.seal(b"lock");
        let mut agent2 = SecureSession::new(secret, "agentnonce", "servernonce", false);
        assert!(agent2.open(&forged).is_err());
    }

    #[test]
    fn classroom_interaction_packets_roundtrip_and_tags() {
        for kind in 1..=5u8 {
            let p = AgentPacket::StudentEvent {
                kind,
                text: if kind == 4 {
                    "Thầy ơi, em chưa hiểu bài 2 ạ".into()
                } else {
                    String::new()
                },
            };
            assert_eq!(p.encode()[0], 8);
            assert_eq!(AgentPacket::decode(&p.encode()).unwrap(), p);
        }
        let cancel = TeacherPacket::CancelCheckIn { request_id: 201 };
        assert_eq!(cancel.encode()[0], 114);
        assert_eq!(TeacherPacket::decode(&cancel.encode()).unwrap(), cancel);

        for kind in 1..=7u8 {
            let p = TeacherPacket::RemoteInput {
                request_id: if kind == 1 { 0 } else { 202 },
                kind,
                x: 1000,
                y: 0,
                button: 2,
                wheel: -120,
                key_code: 0x0D,
                modifiers: 0x03,
                text: if kind == 7 {
                    "Xin chào thầy!".into()
                } else {
                    String::new()
                },
            };
            assert_eq!(p.encode()[0], 115);
            assert_eq!(TeacherPacket::decode(&p.encode()).unwrap(), p);
        }
        let bubble = TeacherPacket::SetBubble {
            request_id: 203,
            enabled: true,
            locked: true,
            machine_number: "07".into(),
            chat_enabled: false,
        };
        assert_eq!(bubble.encode()[0], 116);
        assert_eq!(TeacherPacket::decode(&bubble.encode()).unwrap(), bubble);

        let msg = TeacherPacket::ShowMessage {
            request_id: 204,
            title: "Thầy trả lời".into(),
            text: "Em xem lại bước 2 rồi thử lại nhé.".into(),
        };
        assert_eq!(msg.encode()[0], 117);
        assert_eq!(TeacherPacket::decode(&msg.encode()).unwrap(), msg);
    }

    #[test]
    fn classroom_interaction_packets_reject_invalid_kind_coords_and_long_text() {
        let bad_event = AgentPacket::StudentEvent {
            kind: 9,
            text: String::new(),
        };
        assert!(AgentPacket::decode(&bad_event.encode()).is_err());
        let long_event = AgentPacket::StudentEvent {
            kind: 4,
            text: "a".repeat(MAX_STUDENT_EVENT_TEXT_CHARS + 1),
        };
        assert!(AgentPacket::decode(&long_event.encode()).is_err());
        // Exactly at the limit (counted in chars, not bytes) is accepted.
        let at_limit = AgentPacket::StudentEvent {
            kind: 4,
            text: "ế".repeat(MAX_STUDENT_EVENT_TEXT_CHARS),
        };
        assert_eq!(AgentPacket::decode(&at_limit.encode()).unwrap(), at_limit);

        let bad_coord = TeacherPacket::RemoteInput {
            request_id: 1,
            kind: 1,
            x: 1001,
            y: 0,
            button: 0,
            wheel: 0,
            key_code: 0,
            modifiers: 0,
            text: String::new(),
        };
        assert!(TeacherPacket::decode(&bad_coord.encode()).is_err());
        let bad_button = TeacherPacket::RemoteInput {
            request_id: 1,
            kind: 2,
            x: 0,
            y: 0,
            button: 3,
            wheel: 0,
            key_code: 0,
            modifiers: 0,
            text: String::new(),
        };
        assert!(TeacherPacket::decode(&bad_button.encode()).is_err());
        let bad_mod = TeacherPacket::RemoteInput {
            request_id: 1,
            kind: 5,
            x: 0,
            y: 0,
            button: 0,
            wheel: 0,
            key_code: 65,
            modifiers: 0x10,
            text: String::new(),
        };
        assert!(TeacherPacket::decode(&bad_mod.encode()).is_err());
        let long_bubble = TeacherPacket::SetBubble {
            request_id: 1,
            enabled: true,
            locked: false,
            machine_number: "x".repeat(MAX_MACHINE_NUMBER_CHARS + 1),
            chat_enabled: true,
        };
        assert!(TeacherPacket::decode(&long_bubble.encode()).is_err());
        let long_msg = TeacherPacket::ShowMessage {
            request_id: 1,
            title: "t".into(),
            text: "x".repeat(MAX_SHOW_MESSAGE_TEXT_CHARS + 1),
        };
        assert!(TeacherPacket::decode(&long_msg.encode()).is_err());
    }

    #[test]
    fn set_rules_tag_118_roundtrips_every_toggle_combination() {
        for bits in 0..16u8 {
            let packet = TeacherPacket::SetRules {
                request_id: 0x0102_0304_0506_0708,
                internet_lock: bits & 0b0001 != 0,
                app_lock: bits & 0b0010 != 0,
                sensitive_keywords: bits & 0b0100 != 0,
                coccoc_lock: bits & 0b1000 != 0,
            };
            let encoded = packet.encode();
            assert_eq!(encoded.len(), 13, "tag + u64 request_id + 4 bool");
            assert_eq!(encoded[0], 118);
            assert_eq!(&encoded[1..9], &0x0102_0304_0506_0708u64.to_be_bytes());
            assert_eq!(
                &encoded[9..],
                &[
                    u8::from(bits & 0b0001 != 0),
                    u8::from(bits & 0b0010 != 0),
                    u8::from(bits & 0b0100 != 0),
                    u8::from(bits & 0b1000 != 0),
                ],
                "field order must match teacher-core SetRules"
            );
            assert_eq!(TeacherPacket::decode(&encoded).unwrap(), packet);

            let mut framed = Vec::new();
            packet.write_to(&mut framed).unwrap();
            assert_eq!(
                TeacherPacket::read_from(&mut Cursor::new(framed)).unwrap(),
                packet
            );
        }
    }

    #[test]
    fn set_rules_rejects_non_bool_truncated_and_trailing_bytes() {
        let packet = TeacherPacket::SetRules {
            request_id: 42,
            internet_lock: false,
            app_lock: true,
            sensitive_keywords: true,
            coccoc_lock: true,
        };
        let encoded = packet.encode();
        for idx in 9..13 {
            let mut bad = encoded.clone();
            bad[idx] = 2;
            let err = TeacherPacket::decode(&bad).unwrap_err();
            assert!(err.contains("bool 0 hoặc 1"), "byte {idx}: {err}");
        }
        assert!(TeacherPacket::decode(&encoded[..12]).is_err());
        let mut trailing = encoded;
        trailing.push(0);
        assert!(TeacherPacket::decode(&trailing)
            .unwrap_err()
            .contains("byte thừa"));
    }

    #[test]
    fn usb_lock_and_delete_collected_packets_roundtrip_and_validate() {
        let status = AgentPacket::UsbLockStatus {
            locked: true,
            error: String::new(),
        };
        assert_eq!(status.encode()[0], 9);
        assert_eq!(AgentPacket::decode(&status.encode()).unwrap(), status);
        let mut bad_bool = status.encode();
        bad_bool[1] = 2;
        assert!(AgentPacket::decode(&bad_bool).is_err());
        let long_error = AgentPacket::UsbLockStatus {
            locked: false,
            error: "x".repeat(MAX_USB_LOCK_ERROR_CHARS + 1),
        };
        assert!(AgentPacket::decode(&long_error.encode()).is_err());

        for locked in [true, false] {
            let packet = TeacherPacket::SetUsbLock {
                request_id: 1190,
                locked,
            };
            assert_eq!(packet.encode()[0], 119);
            assert_eq!(TeacherPacket::decode(&packet.encode()).unwrap(), packet);
        }
        let delete = TeacherPacket::DeleteCollectedFiles {
            request_id: 1200,
            source_dir: "NopBai".into(),
            relative_paths: vec!["BaiLam.docx".into(), "Nhom1/Bai2.py".into()],
            checks: vec![(3, "a".repeat(64)), (4, "0123456789abcdef".repeat(4))],
        };
        assert_eq!(delete.encode()[0], 120);
        assert_eq!(TeacherPacket::decode(&delete.encode()).unwrap(), delete);

        // Empty list, blank path and trailing bytes are all refused: the
        // agent must never guess what to delete.
        let empty = TeacherPacket::DeleteCollectedFiles {
            request_id: 1,
            source_dir: "NopBai".into(),
            relative_paths: vec![],
            checks: vec![],
        };
        assert!(TeacherPacket::decode(&empty.encode()).is_err());
        let blank = TeacherPacket::DeleteCollectedFiles {
            request_id: 1,
            source_dir: "NopBai".into(),
            relative_paths: vec!["  ".into()],
            checks: vec![(0, "b".repeat(64))],
        };
        assert!(TeacherPacket::decode(&blank.encode()).is_err());
        let mut trailing = delete.encode();
        trailing.push(0);
        assert!(TeacherPacket::decode(&trailing).is_err());
        // checks lệch số lượng / SHA-256 sai định dạng: từ chối decode.
        let mismatched = TeacherPacket::DeleteCollectedFiles {
            request_id: 1,
            source_dir: "NopBai".into(),
            relative_paths: vec!["A.txt".into(), "B.txt".into()],
            checks: vec![(1, "c".repeat(64))],
        };
        assert!(TeacherPacket::decode(&mismatched.encode()).is_err());
        let bad_hash = TeacherPacket::DeleteCollectedFiles {
            request_id: 1,
            source_dir: "NopBai".into(),
            relative_paths: vec!["A.txt".into()],
            checks: vec![(1, "khong-phai-sha256".into())],
        };
        assert!(TeacherPacket::decode(&bad_hash.encode()).is_err());
        // Gói cũ không có checks vẫn decode được (checks rỗng) để agent
        // ack từ chối rõ ràng thay vì đứt phiên; agent không xóa gì cả.
        let mut legacy = delete.encode();
        legacy.truncate(legacy.len() - (4 + 2 * (8 + 4 + 64)));
        match TeacherPacket::decode(&legacy).unwrap() {
            TeacherPacket::DeleteCollectedFiles { checks, .. } => assert!(checks.is_empty()),
            other => panic!("expected DeleteCollectedFiles, got {other:?}"),
        }
    }

    #[test]
    fn delete_collected_without_checks_encodes_legacy_frame_for_old_agents() {
        // Teacher mới gửi cho agent cũ: khung phải kết thúc ngay sau
        // relative_paths (không cả số lượng checks = 0), đúng dạng
        // agent cũ decode được và xóa theo đường dẫn như trước.
        let legacy_packet = TeacherPacket::DeleteCollectedFiles {
            request_id: 7,
            source_dir: "NopBai".into(),
            relative_paths: vec!["A.txt".into()],
            checks: vec![],
        };
        let with_checks = TeacherPacket::DeleteCollectedFiles {
            request_id: 7,
            source_dir: "NopBai".into(),
            relative_paths: vec!["A.txt".into()],
            checks: vec![(1, "a".repeat(64))],
        };
        let mut expected_legacy = with_checks.encode();
        expected_legacy.truncate(expected_legacy.len() - (4 + 8 + 4 + 64));
        assert_eq!(legacy_packet.encode(), expected_legacy);
        assert_eq!(
            TeacherPacket::decode(&legacy_packet.encode()).unwrap(),
            legacy_packet
        );
    }

    #[test]
    fn hello_capabilities_negotiation_is_backward_compatible() {
        let hello = AgentPacket::Hello {
            machine_id: "MAY01".into(),
            hostname: "PC-MAY01".into(),
            student_name: "HS".into(),
            mac_address: "AA:BB:CC:DD:EE:01".into(),
            agent_nonce: "0123456789abcdef".into(),
            proof: "proof".into(),
        };
        // Agent cũ: không có cờ.
        assert_eq!(hello_capabilities(&hello.encode()), 0);
        // Agent mới: cờ đọc được, và decode Hello kiểu cũ vẫn nhận khung
        // (teacher cũ bỏ qua 4 byte cuối, proof không đổi).
        let frame = encode_hello_with_capabilities(&hello, AGENT_CAPABILITIES_CURRENT).unwrap();
        assert_eq!(hello_capabilities(&frame), AGENT_CAPABILITIES_CURRENT);
        assert_eq!(AgentPacket::decode(&frame).unwrap(), hello);
        // Byte thừa lạ / gói khác: coi như agent cũ, không lỗi.
        let mut garbage = hello.encode();
        garbage.extend_from_slice(&[1, 2, 3]);
        assert_eq!(hello_capabilities(&garbage), 0);
        assert_eq!(
            hello_capabilities(
                &AgentPacket::StudentEvent {
                    kind: STUDENT_EVENT_CLEAR,
                    text: String::new(),
                }
                .encode()
            ),
            0
        );
        assert!(encode_hello_with_capabilities(
            &AgentPacket::StudentEvent {
                kind: STUDENT_EVENT_CLEAR,
                text: String::new()
            },
            AGENT_CAPABILITIES_CURRENT,
        )
        .is_none());
    }

    #[test]
    fn broadcast_packets_roundtrip_and_validate() {
        assert_ne!(AGENT_CAPABILITIES_CURRENT & AGENT_CAP_BROADCAST_VIEWER, 0);

        let start = TeacherPacket::BroadcastStart {
            request_id: 42,
            mode: BROADCAST_MODE_LOCKED,
            label: "Màn hình GV — Tin 8".into(),
            fps: 10,
        };
        assert_eq!(TeacherPacket::decode(&start.encode()).unwrap(), start);

        let start_win = TeacherPacket::BroadcastStart {
            request_id: 43,
            mode: BROADCAST_MODE_WINDOW,
            label: "Bài mẫu MAY01".into(),
            fps: 12,
        };
        assert_eq!(
            TeacherPacket::decode(&start_win.encode()).unwrap(),
            start_win
        );

        // Invalid mode / fps / oversized label rejected
        for bad in [
            TeacherPacket::BroadcastStart {
                request_id: 1,
                mode: 0,
                label: "x".into(),
                fps: 10,
            },
            TeacherPacket::BroadcastStart {
                request_id: 1,
                mode: 3,
                label: "x".into(),
                fps: 10,
            },
            TeacherPacket::BroadcastStart {
                request_id: 1,
                mode: 1,
                label: "x".into(),
                fps: 0,
            },
            TeacherPacket::BroadcastStart {
                request_id: 1,
                mode: 1,
                label: "x".into(),
                fps: 31,
            },
            TeacherPacket::BroadcastStart {
                request_id: 1,
                mode: 1,
                label: "a".repeat(MAX_BROADCAST_LABEL_CHARS + 1),
                fps: 10,
            },
        ] {
            assert!(TeacherPacket::decode(&bad.encode()).is_err(), "{bad:?}");
        }

        let frame = TeacherPacket::BroadcastFrame {
            seq: 9,
            width: 1280,
            height: 720,
            jpeg_bytes: vec![0xFF, 0xD8, 0xFF, 0xD9],
        };
        assert_eq!(TeacherPacket::decode(&frame.encode()).unwrap(), frame);
        assert!(TeacherPacket::decode(
            &TeacherPacket::BroadcastFrame {
                seq: 1,
                width: 0,
                height: 720,
                jpeg_bytes: vec![1, 2],
            }
            .encode()
        )
        .is_err());
        assert!(TeacherPacket::decode(
            &TeacherPacket::BroadcastFrame {
                seq: 1,
                width: 1280,
                height: 720,
                jpeg_bytes: Vec::new(),
            }
            .encode()
        )
        .is_err());

        let stop = TeacherPacket::BroadcastStop { request_id: 44 };
        assert_eq!(TeacherPacket::decode(&stop.encode()).unwrap(), stop);
    }

    #[test]
    fn broadcast_audio_packets_roundtrip_and_validate() {
        assert_ne!(AGENT_CAPABILITIES_CURRENT & AGENT_CAP_BROADCAST_AUDIO, 0);
        assert_eq!(AGENT_CAP_BROADCAST_AUDIO, 1 << 2);
        assert_eq!(BROADCAST_AUDIO_SAMPLE_RATE, 22_050);
        assert_eq!(MAX_BROADCAST_AUDIO_PCM_BYTES, 32_768);

        let start = TeacherPacket::BroadcastAudioStart {
            request_id: 50,
            sample_rate: BROADCAST_AUDIO_SAMPLE_RATE,
            channels: 1,
        };
        assert_eq!(start.encode()[0], 124);
        assert_eq!(TeacherPacket::decode(&start.encode()).unwrap(), start);

        // Biên hợp lệ của sample_rate / channels.
        for (sample_rate, channels) in [(8_000, 1), (48_000, 2)] {
            let p = TeacherPacket::BroadcastAudioStart {
                request_id: 51,
                sample_rate,
                channels,
            };
            assert_eq!(TeacherPacket::decode(&p.encode()).unwrap(), p);
        }
        for bad in [
            TeacherPacket::BroadcastAudioStart {
                request_id: 1,
                sample_rate: 7_999,
                channels: 1,
            },
            TeacherPacket::BroadcastAudioStart {
                request_id: 1,
                sample_rate: 48_001,
                channels: 1,
            },
            TeacherPacket::BroadcastAudioStart {
                request_id: 1,
                sample_rate: BROADCAST_AUDIO_SAMPLE_RATE,
                channels: 0,
            },
            TeacherPacket::BroadcastAudioStart {
                request_id: 1,
                sample_rate: BROADCAST_AUDIO_SAMPLE_RATE,
                channels: 3,
            },
        ] {
            assert!(TeacherPacket::decode(&bad.encode()).is_err(), "{bad:?}");
        }

        // Chunk chuẩn ~100 ms mono 22050 Hz = 2205 mẫu = 4410 bytes.
        let chunk = TeacherPacket::BroadcastAudio {
            seq: 7,
            timestamp_ms: 1_700,
            pcm_bytes: vec![0x34, 0x12].repeat(2_205),
        };
        assert_eq!(chunk.encode()[0], 125);
        assert_eq!(TeacherPacket::decode(&chunk.encode()).unwrap(), chunk);

        // Chunk tối đa hợp lệ, và các chunk không hợp lệ bị từ chối.
        let max_chunk = TeacherPacket::BroadcastAudio {
            seq: 8,
            timestamp_ms: 1_800,
            pcm_bytes: vec![0; MAX_BROADCAST_AUDIO_PCM_BYTES],
        };
        assert_eq!(
            TeacherPacket::decode(&max_chunk.encode()).unwrap(),
            max_chunk
        );
        for bad_pcm in [
            Vec::new(),
            vec![0u8; 3],
            vec![0u8; MAX_BROADCAST_AUDIO_PCM_BYTES + 2],
        ] {
            let bad = TeacherPacket::BroadcastAudio {
                seq: 9,
                timestamp_ms: 1_900,
                pcm_bytes: bad_pcm,
            };
            assert!(TeacherPacket::decode(&bad.encode()).is_err());
        }

        let stop = TeacherPacket::BroadcastAudioStop { request_id: 52 };
        assert_eq!(stop.encode()[0], 126);
        assert_eq!(TeacherPacket::decode(&stop.encode()).unwrap(), stop);

        // Byte thừa sau gói âm thanh bị từ chối như các gói chiếu khác.
        let mut trailing = stop.encode();
        trailing.push(0);
        assert!(TeacherPacket::decode(&trailing).is_err());
    }

    #[test]
    fn broadcast_h264_packets_roundtrip_and_validate() {
        assert_eq!(AGENT_CAP_BROADCAST_H264, 1 << 4);
        assert_ne!(AGENT_CAPABILITIES_CURRENT & AGENT_CAP_BROADCAST_H264, 0);

        let start = TeacherPacket::BroadcastH264Start {
            request_id: 60,
            width: 1280,
            height: 720,
            fps: 30,
            bitrate_kbps: 3000,
            sequence_header: vec![0, 0, 0, 1, 0x67, 0x42, 0, 0, 0, 1, 0x68, 0xce],
        };
        assert_eq!(start.encode()[0], 129);
        assert_eq!(TeacherPacket::decode(&start.encode()).unwrap(), start);

        let frame = TeacherPacket::BroadcastH264Frame {
            seq: 12,
            timestamp_ms: 400,
            width: 1280,
            height: 720,
            keyframe: true,
            data: vec![0, 0, 0, 1, 0x65, 0x88],
        };
        assert_eq!(frame.encode()[0], 130);
        assert_eq!(TeacherPacket::decode(&frame.encode()).unwrap(), frame);

        for bad in [
            TeacherPacket::BroadcastH264Start {
                request_id: 1,
                width: 1279,
                height: 720,
                fps: 30,
                bitrate_kbps: 3000,
                sequence_header: Vec::new(),
            },
            TeacherPacket::BroadcastH264Start {
                request_id: 1,
                width: 1280,
                height: 720,
                fps: 31,
                bitrate_kbps: 3000,
                sequence_header: Vec::new(),
            },
            TeacherPacket::BroadcastH264Start {
                request_id: 1,
                width: 1280,
                height: 720,
                fps: 30,
                bitrate_kbps: 99,
                sequence_header: Vec::new(),
            },
            TeacherPacket::BroadcastH264Start {
                request_id: 1,
                width: 1280,
                height: 720,
                fps: 30,
                bitrate_kbps: 3000,
                sequence_header: vec![0; MAX_BROADCAST_H264_SEQUENCE_HEADER_BYTES + 1],
            },
            TeacherPacket::BroadcastH264Frame {
                seq: 1,
                timestamp_ms: 0,
                width: 1280,
                height: 720,
                keyframe: false,
                data: Vec::new(),
            },
            TeacherPacket::BroadcastH264Frame {
                seq: 1,
                timestamp_ms: 0,
                width: 0,
                height: 720,
                keyframe: false,
                data: vec![1, 2, 3],
            },
        ] {
            assert!(TeacherPacket::decode(&bad.encode()).is_err(), "{bad:?}");
        }

        let mut trailing = frame.encode();
        trailing.push(0);
        assert!(TeacherPacket::decode(&trailing).is_err());
    }

    #[test]
    fn pairing_and_password_hash_packets_roundtrip_and_validate() {
        let claim = AgentPacket::PairingClaim {
            claim_id: "PAIR-0123abcd".into(),
            client_nonce: "aa".repeat(16),
            proof: "bb".repeat(32),
        };
        assert_eq!(claim.encode()[0], 10);
        assert_eq!(AgentPacket::decode(&claim.encode()).unwrap(), claim);
        let mut trailing = claim.encode();
        trailing.push(0);
        assert!(AgentPacket::decode(&trailing).is_err());

        let ok = TeacherPacket::PairingResult {
            accepted: true,
            reason_code: crate::pairing::PAIRING_OK,
            attempts_left: 0,
            message: "Ghép nối đạt.".into(),
            server_nonce: "cc".repeat(16),
            sealed_password_hash: vec![7u8; 160],
        };
        assert_eq!(ok.encode()[0], 127);
        assert_eq!(TeacherPacket::decode(&ok.encode()).unwrap(), ok);

        let denied = TeacherPacket::PairingResult {
            accepted: false,
            reason_code: crate::pairing::PAIRING_WRONG_CODE,
            attempts_left: 4,
            message: "Mã ghép nối hoặc mã phòng chưa đúng.".into(),
            server_nonce: "cc".repeat(16),
            sealed_password_hash: Vec::new(),
        };
        assert_eq!(TeacherPacket::decode(&denied.encode()).unwrap(), denied);

        // Gói từ chối mang dữ liệu niêm phong, gói chấp nhận thiếu hash,
        // reason_code lạ và attempts_left quá trần đều bị từ chối.
        for bad in [
            TeacherPacket::PairingResult {
                accepted: false,
                reason_code: crate::pairing::PAIRING_WRONG_CODE,
                attempts_left: 4,
                message: String::new(),
                server_nonce: "cc".repeat(16),
                sealed_password_hash: vec![1u8; 32],
            },
            TeacherPacket::PairingResult {
                accepted: true,
                reason_code: crate::pairing::PAIRING_OK,
                attempts_left: 0,
                message: String::new(),
                server_nonce: "cc".repeat(16),
                sealed_password_hash: Vec::new(),
            },
            TeacherPacket::PairingResult {
                accepted: false,
                reason_code: 99,
                attempts_left: 0,
                message: String::new(),
                server_nonce: "cc".repeat(16),
                sealed_password_hash: Vec::new(),
            },
            TeacherPacket::PairingResult {
                accepted: false,
                reason_code: crate::pairing::PAIRING_NO_ACTIVE_CODE,
                attempts_left: 99,
                message: String::new(),
                server_nonce: "cc".repeat(16),
                sealed_password_hash: Vec::new(),
            },
        ] {
            assert!(TeacherPacket::decode(&bad.encode()).is_err(), "{bad:?}");
        }

        let hash = format!(
            "qlpm3$pbkdf2-hmac-sha256$600000${}${}",
            "00".repeat(16),
            "11".repeat(32)
        );
        let push = TeacherPacket::SetTeacherPasswordHash {
            request_id: 77,
            password_hash: hash,
        };
        assert_eq!(push.encode()[0], 128);
        assert_eq!(TeacherPacket::decode(&push.encode()).unwrap(), push);
        // Hash yếu/cũ/rác không bao giờ được đẩy xuống máy học sinh.
        for bad_hash in [
            "qlpm2$12000$salt$00".to_string(),
            "khong-phai-hash".to_string(),
            format!(
                "qlpm3$pbkdf2-hmac-sha256$1000${}${}",
                "00".repeat(16),
                "11".repeat(32)
            ),
            String::new(),
        ] {
            let bad = TeacherPacket::SetTeacherPasswordHash {
                request_id: 78,
                password_hash: bad_hash,
            };
            assert!(TeacherPacket::decode(&bad.encode()).is_err());
        }
        assert_ne!(
            AGENT_CAPABILITIES_CURRENT & AGENT_CAP_TEACHER_PASSWORD_HASH,
            0
        );
    }

    #[test]
    fn secure_session_clone_split_directions() {
        let secret = "test-room-secret-0123456789abcdef";
        let teacher = SecureSession::new(secret, "an", "sn", true);
        let mut teacher_write = teacher.clone();
        let mut teacher_read = teacher;
        let mut agent = SecureSession::new(secret, "an", "sn", false);
        let cmd = teacher_write.seal(b"cmd1");
        assert_eq!(agent.open(&cmd).unwrap(), b"cmd1");
        let ack = agent.seal(b"ack1");
        assert_eq!(teacher_read.open(&ack).unwrap(), b"ack1");
    }
    #[test]
    fn update_begin_ed25519_signature_length() {
        // Chữ ký Ed25519 hex 128 ký tự đi trọn gói; dài hơn bị từ chối
        // ngay ở decode, không tràn giới hạn gói tin.
        let begin = TeacherPacket::UpdateBegin {
            request_id: 9,
            version: "1.3.1".into(),
            total_size: 123_456,
            sha256_hex: "ab".repeat(32),
            signature: "cd".repeat(64),
            mode: crate::update::UPDATE_MODE_NOW,
            apply_after_unix: 0,
        };
        assert_eq!(begin.encode()[0], 131);
        assert_eq!(TeacherPacket::decode(&begin.encode()).unwrap(), begin);
        let too_long = TeacherPacket::UpdateBegin {
            request_id: 9,
            version: "1.3.1".into(),
            total_size: 123_456,
            sha256_hex: "ab".repeat(32),
            signature: "c".repeat(crate::update::UPDATE_SIGNATURE_HEX_LEN + 1),
            mode: crate::update::UPDATE_MODE_NOW,
            apply_after_unix: 0,
        };
        assert!(TeacherPacket::decode(&too_long.encode()).is_err());
        assert_ne!(
            AGENT_CAPABILITIES_CURRENT & AGENT_CAP_SELF_UPDATE_ED25519,
            0
        );
        assert_eq!(AGENT_CAP_SELF_UPDATE_ED25519, 1 << 6);
    }

    #[test]
    fn exam_packets_roundtrip_and_tags() {
        assert_eq!(AGENT_CAP_EXAM, 1 << 7);
        assert_ne!(AGENT_CAPABILITIES_CURRENT & AGENT_CAP_EXAM, 0);

        assert_eq!(AGENT_CAP_EXAM_V2, 1 << 8);
        assert_ne!(AGENT_CAPABILITIES_CURRENT & AGENT_CAP_EXAM_V2, 0);

        let probe = TeacherPacket::ExamProbe {
            request_id: 902,
            probe_id: "probe-1".into(),
            expected_images: 2,
            expected_image_bytes: 123_456,
        };
        assert_eq!(probe.encode()[0], 138);
        assert_eq!(TeacherPacket::decode(&probe.encode()).unwrap(), probe);

        let readiness = AgentPacket::ExamReadiness {
            probe_id: "probe-1".into(),
            agent_version: "1.5.0".into(),
            exam_active: true,
            session_id: "phien-7a9-001".into(),
            payload_images: 2,
            payload_image_bytes: 123_456,
            webview_ok: true,
            clock_unix: 1_800_000_000,
            user_name: "hs01".into(),
            hostname: "MAY01".into(),
            internet_locked: true,
            usb_locked: false,
            screen_locked: false,
        };
        assert_eq!(readiness.encode()[0], 13);
        assert_eq!(AgentPacket::decode(&readiness.encode()).unwrap(), readiness);

        let violation = AgentPacket::ExamViolation {
            session_id: "phien-7a9-001".into(),
            kind_code: EXAM_VIOLATION_DEVTOOLS_KEY,
            detail: "Thử mở DevTools".into(),
            active_app: "chrome.exe".into(),
            window_title: "Trang web".into(),
        };
        assert_eq!(violation.encode()[0], 14);
        assert_eq!(AgentPacket::decode(&violation.encode()).unwrap(), violation);
        let bad_violation = AgentPacket::ExamViolation {
            session_id: "phien-7a9-001".into(),
            kind_code: 99,
            detail: String::new(),
            active_app: String::new(),
            window_title: String::new(),
        };
        assert!(AgentPacket::decode(&bad_violation.encode()).is_err());

        let answer = AgentPacket::ExamAnswer {
            session_id: "phien-7a9-001".into(),
            seq: 7,
            answers: "QLPM-ANSWERS\t1\na\tq1\t1\tC\t\n".into(),
            submitted: true,
            focus_warnings: 2,
        };
        assert_eq!(answer.encode()[0], 12);
        assert_eq!(AgentPacket::decode(&answer.encode()).unwrap(), answer);

        let start = TeacherPacket::ExamStart {
            request_id: 900,
            session_id: "phien-7a9-001".into(),
            student_name: "Nguyễn Văn A".into(),
            class_name: "7A9".into(),
            remaining_secs: 900,
            show_score: true,
            payload: "{\"exam_id\":\"de1\",\"questions\":[]}".into(),
        };
        assert_eq!(start.encode()[0], 135);
        assert_eq!(TeacherPacket::decode(&start.encode()).unwrap(), start);

        let control = TeacherPacket::ExamControl {
            request_id: 901,
            session_id: "phien-7a9-001".into(),
            action: 1,
            remaining_secs: 600,
            message: "Còn 10 phút".into(),
        };
        assert_eq!(control.encode()[0], 136);
        assert_eq!(TeacherPacket::decode(&control.encode()).unwrap(), control);

        let receipt = TeacherPacket::ExamReceipt {
            session_id: "phien-7a9-001".into(),
            seq: 7,
            submitted: true,
            message: "Đã nhận bài".into(),
        };
        assert_eq!(receipt.encode()[0], 137);
        assert_eq!(TeacherPacket::decode(&receipt.encode()).unwrap(), receipt);

        // Phòng chờ kiểu B đợt 2 (v1.9.0): cờ V4 + tags 17/142.
        assert_eq!(AGENT_CAP_EXAM_V4, 1 << 10);
        assert_ne!(AGENT_CAPABILITIES_CURRENT & AGENT_CAP_EXAM_V4, 0);
        let claim = AgentPacket::ExamLobbyClaim {
            session_id: "phien-7a9-001".into(),
            student_id: "HS01".into(),
        };
        assert_eq!(claim.encode()[0], 17);
        assert_eq!(AgentPacket::decode(&claim.encode()).unwrap(), claim);
        let lobby = TeacherPacket::ExamLobby {
            request_id: 903,
            session_id: "phien-7a9-001".into(),
            action: EXAM_LOBBY_OPEN,
            payload: "{\"class_name\":\"7A9\",\"students\":[]}".into(),
            message: String::new(),
        };
        assert_eq!(lobby.encode()[0], 142);
        assert_eq!(TeacherPacket::decode(&lobby.encode()).unwrap(), lobby);
        for bad_action in [0u8, 5] {
            let bad = TeacherPacket::ExamLobby {
                request_id: 1,
                session_id: "s".into(),
                action: bad_action,
                payload: String::new(),
                message: String::new(),
            };
            assert!(TeacherPacket::decode(&bad.encode()).is_err());
        }
        let big_lobby = TeacherPacket::ExamLobby {
            request_id: 1,
            session_id: "s".into(),
            action: EXAM_LOBBY_OPEN,
            payload: "p".repeat(MAX_EXAM_LOBBY_PAYLOAD_BYTES + 1),
            message: String::new(),
        };
        assert!(TeacherPacket::decode(&big_lobby.encode()).is_err());
        let empty_claim = AgentPacket::ExamLobbyClaim {
            session_id: "s".into(),
            student_id: " ".into(),
        };
        assert!(AgentPacket::decode(&empty_claim.encode()).is_err());
    }

    #[test]
    fn exam_packets_reject_oversized_and_invalid_fields() {
        // answers/payload vượt 2 MiB bị từ chối khi decode.
        let big_answer = AgentPacket::ExamAnswer {
            session_id: "s".into(),
            seq: 1,
            answers: "a".repeat(MAX_EXAM_ANSWERS_BYTES + 1),
            submitted: false,
            focus_warnings: 0,
        };
        assert!(AgentPacket::decode(&big_answer.encode()).is_err());
        let big_start = TeacherPacket::ExamStart {
            request_id: 1,
            session_id: "s".into(),
            student_name: String::new(),
            class_name: String::new(),
            remaining_secs: 60,
            show_score: false,
            payload: "p".repeat(MAX_EXAM_PAYLOAD_BYTES + 1),
        };
        assert!(TeacherPacket::decode(&big_start.encode()).is_err());
        // Đúng giới hạn 2 MiB vẫn qua.
        let at_limit = TeacherPacket::ExamStart {
            request_id: 1,
            session_id: "s".into(),
            student_name: String::new(),
            class_name: String::new(),
            remaining_secs: 60,
            show_score: false,
            payload: "p".repeat(MAX_EXAM_PAYLOAD_BYTES),
        };
        assert_eq!(TeacherPacket::decode(&at_limit.encode()).unwrap(), at_limit);

        // session_id quá 128 ký tự / rỗng bị từ chối ở mọi gói kiểm tra.
        let long_session = "x".repeat(MAX_EXAM_SESSION_CHARS + 1);
        for bad in [
            AgentPacket::ExamAnswer {
                session_id: long_session.clone(),
                seq: 1,
                answers: String::new(),
                submitted: false,
                focus_warnings: 0,
            },
            AgentPacket::ExamAnswer {
                session_id: String::new(),
                seq: 1,
                answers: String::new(),
                submitted: false,
                focus_warnings: 0,
            },
        ] {
            assert!(AgentPacket::decode(&bad.encode()).is_err(), "{bad:?}");
        }
        let bad_control = TeacherPacket::ExamControl {
            request_id: 1,
            session_id: long_session,
            action: 1,
            remaining_secs: 0,
            message: String::new(),
        };
        assert!(TeacherPacket::decode(&bad_control.encode()).is_err());
        let bad_receipt = TeacherPacket::ExamReceipt {
            session_id: "  ".into(),
            seq: 1,
            submitted: false,
            message: String::new(),
        };
        assert!(TeacherPacket::decode(&bad_receipt.encode()).is_err());

        // Byte thừa ở cuối và bool không phải 0/1 bị từ chối.
        let receipt = TeacherPacket::ExamReceipt {
            session_id: "s".into(),
            seq: 1,
            submitted: true,
            message: String::new(),
        };
        let mut trailing = receipt.encode();
        trailing.push(0);
        assert!(TeacherPacket::decode(&trailing).is_err());
        let mut bad_bool = receipt.encode();
        // submitted nằm sau session_id (1 tag + 4 len + 1) và seq (8).
        bad_bool[1 + 4 + 1 + 8] = 2;
        assert!(TeacherPacket::decode(&bad_bool).is_err());
    }
}
