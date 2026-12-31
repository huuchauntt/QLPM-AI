//! Cửa sổ làm bài kiểm tra trên máy học sinh (exam đợt 1 + đợt 2:
//! nhiều đáp án, ghép nối, nhóm câu dùng chung đoạn văn, ảnh nhúng,
//! báo vi phạm chi tiết, mở lại bài đã nộp).
//!
//! Module này CHỈ lo phía hiển thị + lưu niêm phong cục bộ; việc nối
//! gói tin mạng (dispatch) do agent chính đảm nhiệm qua các hàm công
//! khai dưới đây. `start_exam` được gọi từ luồng mạng: trên Windows
//! nó tự mở một luồng giao diện riêng (cửa sổ Win32 toàn màn hình
//! topmost + WebView2 qua `wry`, cùng cách `win_ui` của máy giáo viên
//! dựng WebView), trên hệ điều hành khác nó chỉ giữ trạng thái +
//! niêm phong (không giao diện) để kiểm thử trên Linux chạy được.
//!
//! # Hợp đồng với dispatch
//!
//! - [`start_exam`]: mở bài. `payload_json` là JSON từ
//!   `qlpm_common` (`student_payload_json` dự kiến):
//!   `{exam_id, title, questions:[{id,
//!   kind:"mcq|true_false|fill|essay", text, options:[{id,text}],
//!   points_milli, answer:{values,text}}], prior:[{qid, values:[],
//!   text}]}` (câu điền khuyết mang các chỗ trống làm `options` với
//!   id `"1"`, `"2"`, …). Phía giao diện phân tích linh hoạt
//!   (kind/options/prior lệch dạng vẫn đọc được, xem
//!   `normalizePayload` trong HTML).
//!   `send(answers_encoded, submitted, focus_warnings)` được gọi mỗi
//!   lần tự lưu (debounce 800 ms sau khi học sinh sửa bài), khi đếm
//!   thêm cảnh báo chuyển cửa sổ, và khi nộp bài. Lời gọi `send` chạy
//!   trên một luồng gửi riêng, tuần tự đúng thứ tự phát sinh, nên
//!   callback được phép chặn ngắn (ghi socket) mà không đóng băng
//!   giao diện; nó KHÔNG được gọi ngược vào module này theo cách chờ
//!   giao diện (gọi `control_exam`/`receipt` thì được, hai hàm đó
//!   chỉ xếp hàng lệnh cho luồng giao diện).
//! - [`control_exam`]: lệnh từ máy giáo viên, `action` theo các hằng
//!   `ACTION_*` dưới đây. Action lạ được coi như thông báo (hiện
//!   `message` nếu có) thay vì bỏ qua lặng lẽ.
//! - [`receipt`]: máy giáo viên xác nhận đã nhận một lần gửi
//!   (`seq` do dispatch tự đánh số khi gửi, module này chỉ hiển thị).
//!   `submitted=true` nghĩa là bài nộp đã được chấp nhận: giao diện
//!   khóa bài, hiện `message` (điểm/nhận xét nếu `show_score`) và cho
//!   học sinh đóng cửa sổ. `submitted=false` là xác nhận tự lưu.
//! - [`pending_sealed`]/[`clear_sealed`]: bài đã niêm phong trên máy
//!   này để gửi lại khi kết nối lại; dispatch gọi `clear_sealed` sau
//!   khi máy giáo viên đã xác nhận nhận bài nộp (đóng cửa sổ sau khi
//!   đã có xác nhận nộp cũng tự xóa niêm phong).
//!
//! # Định dạng `answers_encoded`
//!
//! Mỗi câu một dòng `qid<TAB>values<TAB>text`, `values` nối bằng
//! `,`, `text` escape `\\`, `\t`, `\n` (đúng định dạng
//! `encode_answers` dự kiến ở common). Quy ước theo loại câu:
//!
//! - `mcq`: `values = [option_id đã chọn]`, `text` rỗng.
//! - `true_false` (đúng/sai từng ý): `values = ["<option_id>:D" |
//!   "<option_id>:S", ...]` chỉ gồm ý đã chọn, `text` rỗng (khớp
//!   dạng gọn `decode_answers`/`grade` của common hiểu).
//! - `fill` một chỗ trống: `text` là nội dung điền, `values` rỗng.
//!   Nhiều chỗ trống: `values = ["<số chỗ>=<giá trị>", ...]`, giá
//!   trị escape `%`→`%25`, `,`→`%2C`, tab→`%09`, xuống dòng→`%0A`,
//!   `text` rỗng.
//! - `essay` (tự luận): `text` là bài làm, `values` rỗng.
//!
//! Câu chưa làm vẫn có dòng (values/text rỗng) để phía chấm phân
//! biệt "chưa làm" với "thiếu dữ liệu". Đánh dấu phân vân chỉ là
//! trạng thái hiển thị trên máy học sinh, không gửi đi.
//!
//! # Niêm phong cục bộ
//!
//! Mỗi lần tự lưu/nộp, bài được ghi TRƯỚC khi gửi vào
//! `%LOCALAPPDATA%\QLPM-AI\exam_sealed.txt` (ngoài Windows:
//! `$XDG_DATA_HOME/QLPM-AI/` hoặc `~/.local/share/QLPM-AI/`; biến
//! môi trường `QLPM_EXAM_SEALED_PATH` ghi đè đường dẫn, dùng cho
//! kiểm thử). Tệp gồm 4 dòng: `QLPM-EXAM-SEAL-v1`, `session_id`,
//! nonce hex, ciphertext hex. Khóa là
//! `sha256(b"QLPM-EXAM-SEAL-v1" + session_id)`, mã hóa AEAD
//! ChaCha20-Poly1305 của `qlpm_common::crypto` với AAD là
//! `session_id`; bản rõ là `submitted(0/1)<TAB>focus_warnings\n`
//! rồi tới `answers_encoded` nguyên văn. Khóa dẫn xuất từ chính
//! session nên đây là niêm phong chống sửa lén/đọc trộm thông
//! thường trên máy học sinh, không phải bí mật trước người biết
//! session_id. Ghi qua tệp tạm rồi đổi tên để mất điện giữa chừng
//! không làm hỏng bản niêm phong trước.
//!
//! # Chống chuyển cửa sổ (mức đợt 1)
//!
//! Cửa sổ popup toàn màn hình (phủ mọi màn hình), topmost, không
//! biểu tượng taskbar/Alt+Tab (`WS_EX_TOOLWINDOW`), Alt+F4/đóng cửa
//! sổ bị chặn cho tới khi nộp được xác nhận hoặc máy giáo viên đóng.
//! Phía JS chặn menu chuột phải, sao chép/cắt/dán/thả, các phím
//! Alt+F4, phím Windows, Ctrl+W/T/N/P/S/U/R, F5/F12, tổ hợp mở
//! DevTools; Alt+Tab là phím của hệ điều hành, JS không chặn được
//! nên đợt này chỉ ĐẾM cảnh báo khi cửa sổ mất tiêu điểm/ẩn
//! (`blur`/`visibilitychange`) và gửi số lần về máy giáo viên trong
//! mỗi lần tự lưu. Không cài hook bàn phím toàn cục ở đợt này để
//! không xung đột hook khóa màn hình (`screen_lock`).
//!
//! Mất tiêu điểm được chờ ngắn (1,5 giây) trước khi đếm: nếu cửa sổ
//! chiếu/khóa màn hình của chính QLPM-AI chiếm tiêu điểm (nhận diện
//! theo lớp cửa sổ của cùng tiến trình, hoặc trạng thái chiếu/khóa
//! đang bật) thì không ghi vi phạm oan và cửa sổ làm bài nhường
//! topmost cho lớp phủ đó; hết chiếu/khóa, cửa sổ làm bài tự lên
//! trước lại. Giáo viên vẫn nên tránh bật chiếu/khóa giữa giờ lý
//! thuyết (phía máy giáo viên cần chặn/phối hợp riêng).
//!
//! # Mở khóa khẩn cấp cục bộ
//!
//! `Ctrl+Alt+Shift+U` trong cửa sổ làm bài mở hộp nhập mật khẩu
//! giáo viên (kể cả khi máy giáo viên/LAN đã sập): kiểm chứng bằng
//! bản băm đã lưu trên máy học sinh qua `screen_lock` (chung
//! throttle tăng dần/khóa tạm và nhật ký sự kiện, không lưu/ghi mật
//! khẩu gốc). Đúng mật khẩu thì bài đang làm được niêm phong trước,
//! gửi bản mới nhất nếu còn kết nối, rồi mới thoát kiosk; sai thì
//! không thoát. Bài niêm phong giữ nguyên để gửi lại khi nối lại.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Đồng bộ lại đồng hồ: `remaining_secs` là thời gian còn lại đúng
/// tại thời điểm máy giáo viên gửi lệnh.
pub const ACTION_SYNC_TIME: u8 = 0;
/// Tạm dừng: khóa nhập liệu, đóng băng đồng hồ, hiện `message`.
pub const ACTION_PAUSE: u8 = 1;
/// Tiếp tục sau tạm dừng; `remaining_secs` > 0 thì đồng bộ đồng hồ.
pub const ACTION_RESUME: u8 = 2;
/// Thu bài ngay: giao diện nộp bài hiện tại không hỏi xác nhận.
pub const ACTION_FORCE_SUBMIT: u8 = 3;
/// Kết thúc phiên trên máy này: đóng cửa sổ. Niêm phong được giữ
/// (để gửi lại) trừ khi bài nộp đã được xác nhận.
pub const ACTION_CLOSE: u8 = 4;
/// Chỉ hiện thông báo `message` cho học sinh.
pub const ACTION_MESSAGE: u8 = 5;
/// Gia hạn/đổi thời gian: như [`ACTION_SYNC_TIME`] kèm thông báo.
pub const ACTION_EXTEND_TIME: u8 = 6;
/// Mở lại bài đã nộp (đợt 2): bỏ khóa nộp, học sinh sửa và nộp lại.
pub const ACTION_REOPEN: u8 = 7;

type SendFn = Arc<dyn Fn(String, bool, u32) + Send + Sync>;
/// Gửi yêu cầu chọn danh tính phòng chờ (mã học sinh) về máy giáo viên.
pub type LobbyClaimFn = Arc<dyn Fn(String) + Send + Sync>;
/// Báo một vi phạm (mã loại theo `qlpm_common::wire::EXAM_VIOLATION_*`,
/// chi tiết ngắn) về máy giáo viên ngay khi xảy ra.
pub type ViolationFn = Arc<dyn Fn(u8, String) + Send + Sync>;

#[derive(Default)]
struct ExamState {
    active: bool,
    generation: u64,
    session_id: String,
    student_name: String,
    class_name: String,
    show_score: bool,
    payload_json: String,
    practical_enabled: bool,
    send: Option<SendFn>,
    violation_send: Option<ViolationFn>,
    /// Số ảnh/dung lượng base64 trong payload đang giữ (dò sẵn sàng).
    payload_images: u32,
    payload_image_bytes: u32,
    /// Bài mã hóa gần nhất giao diện báo về (rỗng nếu chưa có).
    answers_encoded: String,
    submitted: bool,
    submitted_confirmed: bool,
    /// Đã thoát kiosk bằng mở khóa khẩn cấp cục bộ (mật khẩu giáo
    /// viên đúng): cho phép đóng cửa sổ dù bài chưa được xác nhận
    /// nộp; niêm phong vẫn giữ để gửi lại.
    emergency_unlocked: bool,
    focus_warnings: u32,
    paused: bool,
    /// Thời gian còn lại tại `remaining_at` (để phía không giao diện
    /// và lệnh điều khiển dùng chung một mốc).
    remaining_secs: u32,
    remaining_at: Option<Instant>,
    /// Bản sao niêm phong trong bộ nhớ: dự phòng khi ghi tệp thất
    /// bại, để `pending_sealed` vẫn trả được bài mới nhất.
    sealed_mirror: Option<(String, String, bool, u32)>,
    /// Đang ở màn phòng chờ kiểu B (chưa phát đề): cửa sổ kiosk hiện
    /// danh sách lớp chọn tên/xác nhận danh tính thay vì bài thi.
    lobby: bool,
    lobby_payload_json: String,
    lobby_message: String,
    lobby_claim_send: Option<LobbyClaimFn>,
}

fn state() -> &'static Mutex<ExamState> {
    static STATE: OnceLock<Mutex<ExamState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(ExamState::default()))
}

/// Lệnh xếp hàng cho luồng giao diện Windows, đóng dấu thế hệ phiên
/// để lệnh của phiên cũ (đã bị thay) không chạy vào cửa sổ phiên
/// mới. Ngoài Windows hàng đợi không có người tiêu thụ nên chỉ giữ
/// tối đa vài lệnh rồi bỏ cũ.
#[cfg_attr(not(windows), allow(dead_code))]
enum UiCmd {
    Eval(String),
    BringFront,
    Minimize,
    Close,
}

#[cfg_attr(not(windows), allow(dead_code))]
struct QueuedCmd {
    generation: u64,
    cmd: UiCmd,
}

fn ui_queue() -> &'static Mutex<VecDeque<QueuedCmd>> {
    static QUEUE: OnceLock<Mutex<VecDeque<QueuedCmd>>> = OnceLock::new();
    QUEUE.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn queue_ui(cmd: UiCmd) {
    let generation = state()
        .lock()
        .map(|st| st.generation)
        .unwrap_or_else(|e| e.into_inner().generation);
    queue_ui_for(generation, cmd);
}

/// Xếp lệnh cho đúng thế hệ phiên chỉ định (đóng cửa sổ sau mở
/// khóa khẩn cấp: phiên mới mở trong lúc chờ báo kết quả không bị
/// lệnh đóng của phiên cũ đóng oan).
fn queue_ui_for(generation: u64, cmd: UiCmd) {
    if let Ok(mut queue) = ui_queue().lock() {
        if queue.len() >= 64 {
            queue.pop_front();
        }
        queue.push_back(QueuedCmd { generation, cmd });
    }
    #[cfg(windows)]
    win::poke_ui_thread();
}

/// Luồng gửi tuần tự: `send` của dispatch có thể chặn (ghi mạng)
/// nên không gọi thẳng từ luồng giao diện/luồng mạng.
fn enqueue_send(send: SendFn, answers: String, submitted: bool, focus: u32) {
    static SENDER: OnceLock<Mutex<mpsc::Sender<(SendFn, String, bool, u32)>>> = OnceLock::new();
    let sender = SENDER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<(SendFn, String, bool, u32)>();
        let _ = std::thread::Builder::new()
            .name("qlpm-exam-send".to_string())
            .spawn(move || {
                while let Ok((send, answers, submitted, focus)) = rx.recv() {
                    // Callback của dispatch lỗi/panic không được giết
                    // luồng gửi: các lần tự lưu sau vẫn phải đi.
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        send(answers, submitted, focus)
                    }));
                }
            });
        Mutex::new(tx)
    });
    if let Ok(tx) = sender.lock() {
        let _ = tx.send((send, answers, submitted, focus));
    }
}

/// Đếm ảnh trong payload JSON (mốc `"data_b64":"..."`) mà không cần bộ
/// phân tích JSON đầy đủ: trả (số ảnh, tổng byte base64).
fn payload_image_stats(payload_json: &str) -> (u32, u32) {
    let needle = "\"data_b64\":\"";
    let mut count = 0u32;
    let mut bytes = 0u32;
    let mut rest = payload_json;
    while let Some(at) = rest.find(needle) {
        let after = &rest[at + needle.len()..];
        match after.find('"') {
            Some(end) => {
                count += 1;
                bytes = bytes.saturating_add(end as u32);
                rest = &after[end..];
            }
            None => break,
        }
    }
    (count, bytes)
}

/// Thông tin dò sẵn sàng đợt 2: (đang mở bài, mã ca, số ảnh đã nhận,
/// byte ảnh, WebView2 sẵn sàng). Ngoài Windows không có cửa sổ WebView2
/// nên coi như sẵn sàng (chỉ dùng kiểm thử).
pub fn probe_info() -> (bool, String, u32, u32, bool) {
    let st = state().lock().unwrap_or_else(|e| e.into_inner());
    (
        st.active,
        if st.active {
            st.session_id.clone()
        } else {
            String::new()
        },
        if st.active { st.payload_images } else { 0 },
        if st.active { st.payload_image_bytes } else { 0 },
        webview2_ready(),
    )
}

#[cfg(not(windows))]
fn webview2_ready() -> bool {
    true
}

/// WebView2 Runtime có trên máy không (khóa registry EdgeUpdate, cùng
/// cách máy giáo viên kiểm tra). Chỉ để báo sẵn sàng; lỗi dựng WebView
/// thật vẫn là kết luận cuối khi mở bài.
#[cfg(windows)]
fn webview2_ready() -> bool {
    use std::ffi::c_void;
    use std::ptr::null_mut;
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            key: *mut c_void,
            sub_key: *const u16,
            value: *const u16,
            flags: u32,
            value_type: *mut u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> i32;
    }
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }
    const CLIENT: &str = "Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    let roots: [(isize, String); 3] = [
        (
            0x8000_0002u32 as i32 as isize,
            format!("SOFTWARE\\WOW6432Node\\{CLIENT}"),
        ),
        (
            0x8000_0002u32 as i32 as isize,
            format!("SOFTWARE\\{CLIENT}"),
        ),
        (
            0x8000_0001u32 as i32 as isize,
            format!("Software\\{CLIENT}"),
        ),
    ];
    for (root, sub_key) in roots {
        let mut buf = [0u16; 64];
        let mut size = (buf.len() * 2) as u32;
        // RRF_RT_REG_SZ = 0x00000002
        let rc = unsafe {
            RegGetValueW(
                root as *mut c_void,
                wide(&sub_key).as_ptr(),
                wide("pv").as_ptr(),
                0x0000_0002,
                null_mut(),
                buf.as_mut_ptr() as *mut c_void,
                &mut size,
            )
        };
        if rc == 0 {
            let version = String::from_utf16_lossy(&buf)
                .trim_matches(char::from(0))
                .trim()
                .to_string();
            if !version.is_empty() && version != "0.0.0.0" {
                return true;
            }
        }
    }
    false
}

/// Mở cửa sổ làm bài (Windows) hoặc bắt đầu phiên không giao diện
/// (hệ điều hành khác). Gọi lại với cùng `session_id` khi đang mở
/// (kết nối lại) chỉ đồng bộ đồng hồ + đưa cửa sổ lên trước, không
/// dựng lại giao diện để không mất bài đang làm dở; gọi với phiên
/// khác sẽ thay phiên cũ.
pub fn start_exam(
    session_id: String,
    student_name: String,
    class_name: String,
    remaining_secs: u32,
    show_score: bool,
    payload_json: String,
    send: Arc<dyn Fn(String, bool, u32) + Send + Sync>,
    violation_send: ViolationFn,
) {
    let (payload_images, payload_image_bytes) = payload_image_stats(&payload_json);
    let practical_enabled = payload_json.contains("\"practical\":{\"enabled\":true");
    let (generation, same_session, prev_generation) = {
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        let prev_generation = if st.active { Some(st.generation) } else { None };
        // Đang ở phòng chờ của đúng ca này mà nhận ExamStart nghĩa là
        // giáo viên bắt đầu đồng loạt: dựng cửa sổ làm bài mới thay
        // màn chờ, không coi là khôi phục bài đang làm.
        let same_session = st.active && !st.lobby && st.session_id == session_id;
        if same_session {
            st.send = Some(send);
            st.violation_send = Some(violation_send);
            st.payload_images = payload_images;
            st.payload_image_bytes = payload_image_bytes;
            st.practical_enabled = practical_enabled;
            st.remaining_secs = remaining_secs;
            st.remaining_at = Some(Instant::now());
            // Máy giáo viên chỉ phát lại ExamStart cùng ca khi bài chưa
            // nộp phía giáo viên: nếu máy này đang giữ trạng thái đã
            // nộp/tạm dừng cũ thì đó là mở lại bài/tiếp tục ca trong
            // lúc ngoại tuyến. Xóa trạng thái cũ, nếu ca thật đang tạm
            // dừng lệnh Pause gửi ngay sau sẽ khóa lại.
            st.submitted = false;
            st.submitted_confirmed = false;
            st.emergency_unlocked = false;
            st.paused = false;
            (st.generation, true, prev_generation)
        } else {
            st.generation = st.generation.wrapping_add(1);
            st.active = true;
            st.lobby = false;
            st.lobby_payload_json = String::new();
            st.lobby_message = String::new();
            st.lobby_claim_send = None;
            st.session_id = session_id;
            st.student_name = student_name;
            st.class_name = class_name;
            st.show_score = show_score;
            st.payload_json = payload_json;
            st.practical_enabled = practical_enabled;
            st.send = Some(send);
            st.violation_send = Some(violation_send);
            st.payload_images = payload_images;
            st.payload_image_bytes = payload_image_bytes;
            st.answers_encoded = String::new();
            st.submitted = false;
            st.submitted_confirmed = false;
            st.emergency_unlocked = false;
            st.focus_warnings = 0;
            st.paused = false;
            st.remaining_secs = remaining_secs;
            st.remaining_at = Some(Instant::now());
            (st.generation, false, prev_generation)
        }
    };
    // Kiosk thi mở: hạ bong bóng giao tiếp xuống dưới cửa sổ làm
    // bài ngay, không chờ timer bong bóng.
    crate::classroom_ui::notify_zorder_changed();
    if same_session {
        queue_ui(UiCmd::Eval(format!(
            "window.__examControl&&window.__examControl({ACTION_REOPEN},{remaining_secs},\"\")"
        )));
        queue_ui(UiCmd::BringFront);
        return;
    }
    #[cfg(windows)]
    win::spawn_ui_thread(generation, prev_generation);
    #[cfg(not(windows))]
    {
        let _ = (generation, prev_generation);
        // Không giao diện: niêm phong ngay trạng thái rỗng để
        // `pending_sealed` phản ánh đúng phiên đang mở. (Trên
        // Windows giao diện tự báo bài khôi phục từ `prior` ngay khi
        // sẵn sàng; niêm phong rỗng ở đây có thể ghi đè bài chưa gửi
        // của cùng phiên sau khi agent khởi động lại.)
        seal_current();
    }
}

/// Lệnh điều khiển từ máy giáo viên; xem các hằng `ACTION_*`.
pub fn control_exam(action: u8, remaining_secs: u32, message: String) {
    let (active, submitted_confirmed, answers, focus, send) = {
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        if !st.active {
            return;
        }
        match action {
            ACTION_SYNC_TIME | ACTION_EXTEND_TIME => {
                st.remaining_secs = remaining_secs;
                st.remaining_at = Some(Instant::now());
            }
            ACTION_PAUSE => {
                st.remaining_secs = current_remaining(&st);
                st.remaining_at = Some(Instant::now());
                st.paused = true;
            }
            ACTION_RESUME => {
                st.paused = false;
                if remaining_secs > 0 {
                    st.remaining_secs = remaining_secs;
                }
                st.remaining_at = Some(Instant::now());
            }
            ACTION_FORCE_SUBMIT => {
                st.submitted = true;
                st.paused = false;
            }
            ACTION_CLOSE => {
                st.active = false;
                st.lobby = false;
                st.paused = false;
            }
            ACTION_REOPEN => {
                st.submitted = false;
                st.submitted_confirmed = false;
                st.paused = false;
                if remaining_secs > 0 {
                    st.remaining_secs = remaining_secs;
                    st.remaining_at = Some(Instant::now());
                }
            }
            _ => {}
        }
        (
            st.active,
            st.submitted_confirmed,
            st.answers_encoded.clone(),
            st.focus_warnings,
            st.send.clone(),
        )
    };
    match action {
        ACTION_CLOSE => {
            if submitted_confirmed {
                clear_sealed();
            }
            queue_ui(UiCmd::Close);
            // Kiosk đóng: bong bóng khôi phục topmost như thường.
            crate::classroom_ui::notify_zorder_changed();
        }
        ACTION_FORCE_SUBMIT => {
            #[cfg(windows)]
            {
                // Giao diện nộp bài mới nhất nó đang giữ (có thể mới
                // hơn bản tự lưu gần nhất phía Rust).
                let _ = (answers, focus, send, active);
                queue_ui(UiCmd::Eval(format!(
                    "window.__examControl&&window.__examControl({ACTION_FORCE_SUBMIT},0,{})",
                    js_string(&message)
                )));
                queue_ui(UiCmd::BringFront);
            }
            #[cfg(not(windows))]
            {
                let _ = active;
                seal_current();
                if let Some(send) = send {
                    enqueue_send(send, answers, true, focus);
                }
            }
        }
        ACTION_RESUME | ACTION_REOPEN => {
            queue_ui(UiCmd::Eval(format!(
                "window.__examControl&&window.__examControl({action},{remaining_secs},{})",
                js_string(&message)
            )));
            queue_ui(UiCmd::BringFront);
        }
        _ => {
            queue_ui(UiCmd::Eval(format!(
                "window.__examControl&&window.__examControl({action},{remaining_secs},{})",
                js_string(&message)
            )));
        }
    }
}

/// Mở/cập nhật/đóng phòng chờ kiểu B trên máy này. `action` là hằng
/// `EXAM_LOBBY_*` của wire. Cập nhật danh sách (máy khác vừa chọn
/// tên) chỉ vẽ lại màn hình, không giành tiêu điểm; xác nhận/từ chối
/// của chính máy này mới đưa cửa sổ lên trước. Đang làm bài thi thì
/// bỏ qua gói phòng chờ để không chiếm màn hình làm bài.
pub fn lobby_exam(
    action: u8,
    session_id: String,
    payload_json: String,
    message: String,
    claim_send: LobbyClaimFn,
) {
    use qlpm_common::wire::{
        EXAM_LOBBY_CLOSE, EXAM_LOBBY_CONFIRMED, EXAM_LOBBY_OPEN, EXAM_LOBBY_REJECTED,
    };
    if action == EXAM_LOBBY_CLOSE {
        let should_close = {
            let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
            if st.active && st.lobby && st.session_id == session_id {
                st.active = false;
                st.lobby = false;
                st.lobby_claim_send = None;
                true
            } else {
                false
            }
        };
        if should_close {
            queue_ui(UiCmd::Close);
            crate::classroom_ui::notify_zorder_changed();
        }
        return;
    }
    if !matches!(action, EXAM_LOBBY_OPEN | EXAM_LOBBY_CONFIRMED | EXAM_LOBBY_REJECTED) {
        return;
    }
    let (generation, prev_generation, is_new_window) = {
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        if st.active && !st.lobby {
            // Đang làm bài: gói phòng chờ đến muộn không được đè kiosk thi.
            return;
        }
        if st.active && st.lobby && st.session_id == session_id {
            st.lobby_payload_json = payload_json.clone();
            st.lobby_message = message.clone();
            st.lobby_claim_send = Some(claim_send);
            (st.generation, None, false)
        } else {
            let prev = if st.active { Some(st.generation) } else { None };
            st.generation = st.generation.wrapping_add(1);
            st.active = true;
            st.lobby = true;
            st.session_id = session_id;
            st.student_name = String::new();
            st.class_name = String::new();
            st.payload_json = String::new();
            st.practical_enabled = false;
            st.send = None;
            st.violation_send = None;
            st.payload_images = 0;
            st.payload_image_bytes = 0;
            st.answers_encoded = String::new();
            st.submitted = false;
            st.submitted_confirmed = false;
            st.emergency_unlocked = false;
            st.focus_warnings = 0;
            st.paused = false;
            st.lobby_payload_json = payload_json.clone();
            st.lobby_message = message.clone();
            st.lobby_claim_send = Some(claim_send);
            (st.generation, prev, true)
        }
    };
    crate::classroom_ui::notify_zorder_changed();
    if is_new_window {
        #[cfg(windows)]
        win::spawn_ui_thread(generation, prev_generation);
        #[cfg(not(windows))]
        {
            let _ = (generation, prev_generation);
        }
    } else {
        queue_ui(UiCmd::Eval(format!(
            "window.__lobbyUpdate&&window.__lobbyUpdate({},{},{action})",
            js_string(&payload_json),
            js_string(&message)
        )));
        if action != EXAM_LOBBY_OPEN {
            queue_ui(UiCmd::BringFront);
        }
    }
}

/// Đang ở màn phòng chờ kiểu B hay không (kiểm thử/chẩn đoán).
pub fn is_lobby_active() -> bool {
    let st = state().lock().unwrap_or_else(|e| e.into_inner());
    st.active && st.lobby
}

/// Xác nhận từ máy giáo viên cho một lần gửi. `submitted=true`:
/// bài nộp đã được chấp nhận (hiện `message`, cho đóng cửa sổ).
/// `submitted=false`: đã nhận bản tự lưu số `seq`.
pub fn receipt(seq: u64, submitted: bool, message: String) {
    {
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        if !st.active {
            return;
        }
        if submitted {
            st.submitted = true;
            st.submitted_confirmed = true;
            st.paused = false;
        }
    }
    queue_ui(UiCmd::Eval(format!(
        "window.__examReceipt&&window.__examReceipt({seq},{submitted},{})",
        js_string(&message)
    )));
    if submitted {
        queue_ui(UiCmd::BringFront);
    }
}

/// Khóa tuần tự hóa test dùng trạng thái thi toàn cục với các test
/// phiên mạng (điểm danh bị hoãn khi thi đang mở nên hai nhóm test
/// không được chạy song song).
#[cfg(test)]
pub(crate) fn test_state_guard() -> std::sync::MutexGuard<'static, ()> {
    static TEST_LOCK: Mutex<()> = Mutex::new(());
    TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Đang có phiên làm bài mở trên máy này hay không.
pub fn is_exam_active() -> bool {
    state()
        .lock()
        .map(|st| st.active)
        .unwrap_or_else(|e| e.into_inner().active)
}

/// Bài niêm phong gần nhất `(session_id, answers_encoded, submitted,
/// focus_warnings)` để gửi lại khi kết nối lại, kể cả sau khi agent
/// khởi động lại (đọc từ tệp). `None` khi chưa có gì hoặc tệp hỏng/
/// bị sửa (AEAD không xác thực được).
pub fn pending_sealed() -> Option<(String, String, bool, u32)> {
    if let Some(sealed) = read_sealed_file(&sealed_path()) {
        return Some(sealed);
    }
    state().lock().ok().and_then(|st| st.sealed_mirror.clone())
}

/// Xóa niêm phong (tệp + bản sao bộ nhớ). Không đóng cửa sổ làm bài.
pub fn clear_sealed() {
    if let Ok(mut st) = state().lock() {
        st.sealed_mirror = None;
    }
    let path = sealed_path();
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("tmp"));
}

fn current_remaining(st: &ExamState) -> u32 {
    if st.paused {
        return st.remaining_secs;
    }
    match st.remaining_at {
        Some(at) => st
            .remaining_secs
            .saturating_sub(at.elapsed().as_secs().min(u64::from(u32::MAX)) as u32),
        None => st.remaining_secs,
    }
}

/// Lớp cửa sổ của chính QLPM-AI có thể chiếm tiêu điểm giữa giờ
/// lý thuyết (chiếu màn hình, khóa màn hình, hộp mật khẩu của hai
/// bề mặt đó, điểm danh do giáo viên đẩy, panel nhắn tin/giơ tay
/// của bong bóng giao tiếp). Học sinh bấm bong bóng mở panel chat
/// với giáo viên giữa giờ thi không phải vi phạm chuyển cửa sổ.
/// Nhận diện kèm kiểm tra cùng tiến trình ở phía Windows để ứng
/// dụng khác đặt trùng tên lớp không tự miễn vi phạm được.
const QLPM_OVERLAY_WINDOW_CLASSES: &[&str] = &[
    "QLPM_BroadcastViewerClass",
    "QLPM_BroadcastUnlockClass",
    "QLPM_LockOverlayClass",
    "QLPM_UnlockPromptClass",
    "QLPM_CheckInClass",
    "QLPM_PanelClass",
];

fn is_qlpm_overlay_window_class(class_name: &str) -> bool {
    QLPM_OVERLAY_WINDOW_CLASSES.contains(&class_name.trim())
}

/// Cửa sổ chiếu/khóa của QLPM-AI đang bật trên máy này (trạng thái
/// mong muốn phía agent, không phụ thuộc cửa sổ đã hiện hay chưa).
#[cfg_attr(not(windows), allow(dead_code))]
fn qlpm_overlay_active() -> bool {
    crate::screen_lock::shared_desired_locked()
        || crate::broadcast_viewer::shared_broadcast_active()
}

/// Mất tiêu điểm có phải do chính QLPM-AI gây ra không: cửa sổ
/// tiền cảnh thuộc lớp phủ QLPM, hoặc đang chiếu/khóa và cửa sổ
/// tiền cảnh thuộc cùng tiến trình agent (hộp thoại con, ô nhập…).
/// Tiền cảnh là ứng dụng khác thì vẫn tính vi phạm dù đang chiếu ở
/// chế độ cửa sổ, để học sinh không mượn cớ chiếu mà chuyển ứng
/// dụng. Giới hạn: chỉ phân loại được tại thời điểm kiểm tra; nếu
/// học sinh đã rời cửa sổ làm bài từ trước khi chiếu/khóa bật thì
/// lần rời đó đã được đếm (hoặc đang chờ) theo quy tắc thường.
fn focus_loss_suppressed(
    foreground_class: Option<&str>,
    foreground_own_process: bool,
    overlay_active: bool,
) -> bool {
    foreground_class.is_some_and(is_qlpm_overlay_window_class)
        || (overlay_active && foreground_own_process)
}

/// Kết quả một lần thử mở khóa khẩn cấp kiosk thi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExamEmergencyOutcome {
    Unlocked { generation: u64 },
    Wrong { wait: Duration },
    Throttled { wait: Duration },
    NoPasswordConfigured,
    NotActive,
}

/// Thử mở khóa khẩn cấp với hàm kiểm chứng tiêm vào (để kiểm thử
/// logic không cần controller toàn cục). Chỉ khi mật khẩu đúng mới
/// niêm phong bài, gửi bản mới nhất (nếu còn callback) và xếp hàng
/// đóng cửa sổ; sai/bị chặn thì phiên thi giữ nguyên. Phiên bị thay
/// giữa lúc kiểm chứng (giáo viên mở ca mới) thì không đóng ca mới.
fn attempt_exam_emergency_unlock_with(
    candidate: &str,
    verify: impl FnOnce(&str) -> crate::screen_lock::EmergencyVerify,
) -> ExamEmergencyOutcome {
    use crate::screen_lock::EmergencyVerify;
    let generation = {
        let st = state().lock().unwrap_or_else(|e| e.into_inner());
        if !st.active {
            return ExamEmergencyOutcome::NotActive;
        }
        st.generation
    };
    match verify(candidate) {
        EmergencyVerify::Matched => {
            // Phòng chờ chưa có bài làm: không niêm phong/gửi bài
            // rỗng, chỉ đóng màn chờ. Bài thi thì niêm phong TRƯỚC
            // khi thoát, đúng phiên đã kiểm chứng: mất LAN/máy giáo
            // viên sập vẫn còn bài để gửi lại.
            let in_lobby = state()
                .lock()
                .map(|st| st.active && st.lobby && st.generation == generation)
                .unwrap_or(false);
            if !in_lobby && !seal_current_if_generation(generation) {
                return ExamEmergencyOutcome::NotActive;
            }
            let (answers, submitted, focus, send) = {
                let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
                if !st.active || st.generation != generation {
                    return ExamEmergencyOutcome::NotActive;
                }
                st.active = false;
                st.lobby = false;
                st.paused = false;
                st.emergency_unlocked = true;
                (
                    st.answers_encoded.clone(),
                    st.submitted,
                    st.focus_warnings,
                    st.send.clone(),
                )
            };
            if let Some(send) = send {
                enqueue_send(send, answers, submitted, focus);
            }
            crate::screen_lock::log_unlock_event(
                "Kiosk thi đã thoát bằng mở khóa khẩn cấp cục bộ; bài làm đã niêm phong trên máy học sinh.",
            );
            crate::classroom_ui::notify_zorder_changed();
            // Người gọi xếp hàng đóng cửa sổ sau khi đã báo kết quả
            // vào giao diện (xem nhánh IPC), để giáo viên thấy xác
            // nhận bài đã niêm phong trước khi cửa sổ biến mất.
            ExamEmergencyOutcome::Unlocked { generation }
        }
        EmergencyVerify::Wrong { wait } => ExamEmergencyOutcome::Wrong { wait },
        EmergencyVerify::Throttled { wait } => ExamEmergencyOutcome::Throttled { wait },
        EmergencyVerify::NoPasswordConfigured => ExamEmergencyOutcome::NoPasswordConfigured,
    }
}

/// Mở khóa khẩn cấp kiosk thi bằng bản băm mật khẩu giáo viên đã
/// lưu trên máy học sinh (controller dùng chung của `screen_lock`:
/// chung throttle tăng dần/khóa tạm và nhật ký, không lưu mật khẩu
/// gốc). Chưa có controller/bản băm thì từ chối, không thoát.
fn attempt_exam_emergency_unlock(candidate: &str) -> ExamEmergencyOutcome {
    if !is_exam_active() {
        return ExamEmergencyOutcome::NotActive;
    }
    match crate::screen_lock::existing_shared_controller() {
        Some(ctrl) => attempt_exam_emergency_unlock_with(candidate, |pwd| {
            ctrl.verify_emergency_password_for(pwd, "kiosk thi")
        }),
        None => {
            crate::screen_lock::log_unlock_event(
                "Mở khóa khẩn cấp kiosk thi bị từ chối: chưa cấu hình mật khẩu giáo viên.",
            );
            ExamEmergencyOutcome::NoPasswordConfigured
        }
    }
}

/// Giao diện báo bài mới (tự lưu hoặc nộp) hoặc thêm cảnh báo
/// chuyển cửa sổ. Niêm phong trước, gửi sau; trạng thái lưu được
/// báo ngược vào giao diện qua hàng đợi lệnh.
fn on_answers_from_ui(answers_encoded: String, submitted: bool, focus_warnings: u32) {
    let send = {
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        if !st.active {
            return;
        }
        // Bài nộp rồi thì bản tự lưu đến muộn không được hạ trạng
        // thái xuống chưa nộp.
        let submitted = submitted || st.submitted;
        st.answers_encoded = answers_encoded.clone();
        st.submitted = submitted;
        st.focus_warnings = st.focus_warnings.max(focus_warnings);
        st.send.clone()
    };
    let sealed_ok = seal_current();
    let (answers, submitted, focus) = {
        let st = state().lock().unwrap_or_else(|e| e.into_inner());
        (st.answers_encoded.clone(), st.submitted, st.focus_warnings)
    };
    if let Some(send) = send {
        enqueue_send(send, answers, submitted, focus);
    }
    if submitted {
        let practical = state()
            .lock()
            .map(|st| st.practical_enabled)
            .unwrap_or(false);
        if practical {
            let _ = std::thread::Builder::new()
                .name("qlpm-exam-practical-submit".to_string())
                .spawn(|| {
                    let message = match crate::exam_practical::send_transfer(2) {
                        Ok(message) => format!(
                            "Phần thực hành: {message}. Máy giáo viên kiểm tra đủ file rồi mới xóa bản trên máy này."
                        ),
                        Err(e) => format!(
                            "Phần thực hành chưa gửi được: {e}. Bản trên máy học sinh vẫn được giữ, em báo thầy cô nhé."
                        ),
                    };
                    queue_ui(UiCmd::Eval(format!(
                        "window.__examPracticalStatus&&window.__examPracticalStatus({})",
                        js_string(&message)
                    )));
                });
        }
    }
    queue_ui(UiCmd::Eval(format!(
        "window.__examSaveState&&window.__examSaveState({})",
        js_string(if sealed_ok { "sent" } else { "seal-error" })
    )));
}

fn on_focus_from_ui(focus_warnings: u32) {
    let (answers, submitted, focus, send) = {
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        if !st.active || focus_warnings <= st.focus_warnings {
            return;
        }
        st.focus_warnings = focus_warnings;
        (
            st.answers_encoded.clone(),
            st.submitted,
            st.focus_warnings,
            st.send.clone(),
        )
    };
    seal_current();
    if let Some(send) = send {
        enqueue_send(send, answers, submitted, focus);
    }
}

/// Giao diện báo một vi phạm: chuyển ngay về máy giáo viên qua callback
/// của dispatch. Không tự khóa/hủy bài — giáo viên xem nhật ký xử lí.
fn on_violation_from_ui(kind: u8, detail: String) {
    let send = {
        let st = state().lock().unwrap_or_else(|e| e.into_inner());
        if !st.active || st.submitted_confirmed {
            return;
        }
        st.violation_send.clone()
    };
    if let Some(send) = send {
        let detail: String = detail.chars().take(400).collect();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| send(kind, detail)));
    }
}

/// Học sinh bấm đóng sau khi bài nộp đã được xác nhận.
fn on_close_from_ui() {
    let confirmed = {
        let mut st = state().lock().unwrap_or_else(|e| e.into_inner());
        if !st.active || !st.submitted_confirmed {
            return;
        }
        st.active = false;
        true
    };
    if confirmed {
        clear_sealed();
    }
    queue_ui(UiCmd::Close);
    crate::classroom_ui::notify_zorder_changed();
}

/// Phân tích một thông điệp IPC từ giao diện. Dòng đầu là lệnh,
/// phần còn lại (nếu có) là `answers_encoded` nguyên văn.
fn handle_ipc(body: &str) {
    // Mật khẩu giáo viên mở khóa khẩn cấp: lấy nguyên phần sau tiền
    // tố (mật khẩu có thể chứa tab), kiểm chứng trên luồng riêng vì
    // PBKDF2 chậm, không chặn IPC/giao diện. Không ghi mật khẩu vào
    // nhật ký ở bất kỳ nhánh nào.
    if let Some(candidate) = body.strip_prefix("emergency-unlock\t") {
        let candidate = candidate.to_string();
        let _ = std::thread::Builder::new()
            .name("qlpm-exam-emergency-unlock".to_string())
            .spawn(move || {
                let mut unlocked_generation = None;
                let (ok, message) = match attempt_exam_emergency_unlock(&candidate) {
                    ExamEmergencyOutcome::Unlocked { generation } => {
                        unlocked_generation = Some(generation);
                        (
                            true,
                            "Đã mở khóa khẩn cấp. Bài làm đã được lưu và niêm phong trên máy này."
                                .to_string(),
                        )
                    }
                    ExamEmergencyOutcome::Wrong { wait } => (
                        false,
                        format!(
                            "Mật khẩu chưa đúng. Vui lòng chờ {} giây rồi thử lại.",
                            crate::screen_lock::wait_secs_ceil(wait).max(1)
                        ),
                    ),
                    ExamEmergencyOutcome::Throttled { wait } => (
                        false,
                        format!(
                            "Đang bị khóa tạm do thử sai nhiều lần. Vui lòng chờ {} giây rồi thử lại.",
                            crate::screen_lock::wait_secs_ceil(wait).max(1)
                        ),
                    ),
                    ExamEmergencyOutcome::NoPasswordConfigured => (
                        false,
                        "Máy này chưa cấu hình mật khẩu giáo viên nên chưa mở khóa khẩn cấp được. Em báo thầy cô nhé."
                            .to_string(),
                    ),
                    ExamEmergencyOutcome::NotActive => (
                        false,
                        "Không còn phiên làm bài nào đang mở trên máy này.".to_string(),
                    ),
                };
                queue_ui(UiCmd::Eval(format!(
                    "window.__examEmergencyResult&&window.__examEmergencyResult({ok},{})",
                    js_string(&message)
                )));
                if let Some(generation) = unlocked_generation {
                    std::thread::sleep(Duration::from_millis(1200));
                    queue_ui_for(generation, UiCmd::Close);
                }
            });
        return;
    }
    let (head, rest) = match body.split_once('\n') {
        Some((head, rest)) => (head, rest),
        None => (body, ""),
    };
    let mut parts = head.split('\t');
    match parts.next() {
        Some("answers") => {
            let submitted = parts.next() == Some("1");
            let focus = parts
                .next()
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(0);
            on_answers_from_ui(rest.to_string(), submitted, focus);
        }
        Some("focus") => {
            if let Some(focus) = parts.next().and_then(|v| v.parse::<u32>().ok()) {
                on_focus_from_ui(focus);
            }
        }
        Some("violation") => {
            let kind = parts.next().and_then(|v| v.parse::<u8>().ok()).unwrap_or(9);
            let detail = parts.collect::<Vec<_>>().join(" ");
            on_violation_from_ui(kind, detail);
        }
        Some("practical-open-app") => {
            let app = parts.next().unwrap_or("").to_string();
            let _ = std::thread::Builder::new()
                .name("qlpm-exam-practical-open".to_string())
                .spawn(move || {
                    let message = match crate::exam_practical::open_app(&app) {
                        Ok(message) => message,
                        Err(e) => e,
                    };
                    queue_ui(UiCmd::Eval(format!(
                        "window.__examPracticalStatus&&window.__examPracticalStatus({})",
                        js_string(&message)
                    )));
                    queue_ui(UiCmd::Minimize);
                });
        }
        Some("practical-open-folder") => {
            let _ = std::thread::Builder::new()
                .name("qlpm-exam-practical-folder".to_string())
                .spawn(|| {
                    let message = match crate::exam_practical::open_folder() {
                        Ok(message) => message,
                        Err(e) => e,
                    };
                    queue_ui(UiCmd::Eval(format!(
                        "window.__examPracticalStatus&&window.__examPracticalStatus({})",
                        js_string(&message)
                    )));
                    queue_ui(UiCmd::Minimize);
                });
        }
        Some("lobby-claim") => {
            let student_id = parts.next().unwrap_or("").trim().to_string();
            let claim_send = {
                let st = state().lock().unwrap_or_else(|e| e.into_inner());
                if st.active && st.lobby && !student_id.is_empty() {
                    st.lobby_claim_send.clone()
                } else {
                    None
                }
            };
            if let Some(send) = claim_send {
                // Gửi mạng có thể chặn: chạy luồng riêng, giao diện
                // chờ gói xác nhận/từ chối của máy giáo viên.
                let _ = std::thread::Builder::new()
                    .name("qlpm-exam-lobby-claim".to_string())
                    .spawn(move || {
                        let _ = std::panic::catch_unwind(
                            std::panic::AssertUnwindSafe(|| send(student_id)),
                        );
                    });
            }
        }
        Some("practical-minimize") => queue_ui(UiCmd::Minimize),
        Some("close") => on_close_from_ui(),
        // "ready" và lệnh lạ: không cần làm gì phía Rust, giao diện
        // tự gửi bản tự lưu đầu tiên ngay sau khi sẵn sàng.
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Niêm phong cục bộ
// ---------------------------------------------------------------------------

fn sealed_path() -> PathBuf {
    if let Some(path) = std::env::var_os("QLPM_EXAM_SEALED_PATH") {
        if !path.is_empty() {
            return PathBuf::from(path);
        }
    }
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            if !local.is_empty() {
                return PathBuf::from(local).join("QLPM-AI").join("exam_sealed.txt");
            }
        }
        std::env::temp_dir().join("QLPM-AI").join("exam_sealed.txt")
    }
    #[cfg(not(windows))]
    {
        if let Some(data) = std::env::var_os("XDG_DATA_HOME") {
            if !data.is_empty() {
                return PathBuf::from(data).join("QLPM-AI").join("exam_sealed.txt");
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            if !home.is_empty() {
                return PathBuf::from(home)
                    .join(".local")
                    .join("share")
                    .join("QLPM-AI")
                    .join("exam_sealed.txt");
            }
        }
        std::env::temp_dir().join("QLPM-AI").join("exam_sealed.txt")
    }
}

fn seal_key(session_id: &str) -> [u8; 32] {
    let mut material = b"QLPM-EXAM-SEAL-v1".to_vec();
    material.extend_from_slice(session_id.as_bytes());
    qlpm_common::crypto::sha256(&material)
}

/// Niêm phong trạng thái hiện tại; trả `false` nếu ghi tệp thất bại
/// (bản sao bộ nhớ vẫn được cập nhật để gửi lại trong cùng lần chạy).
fn seal_current() -> bool {
    seal_current_inner(None)
}

/// Niêm phong chỉ khi phiên vẫn là `generation` đã kiểm chứng mở
/// khóa khẩn cấp; phiên đã bị thay thì không ghi đè niêm phong của
/// phiên cũ bằng bài rỗng của phiên mới.
fn seal_current_if_generation(generation: u64) -> bool {
    seal_current_inner(Some(generation))
}

fn seal_current_inner(only_generation: Option<u64>) -> bool {
    let (session_id, answers, submitted, focus) = {
        let st = state().lock().unwrap_or_else(|e| e.into_inner());
        if only_generation.is_some_and(|generation| generation != st.generation || !st.active) {
            return false;
        }
        (
            st.session_id.clone(),
            st.answers_encoded.clone(),
            st.submitted,
            st.focus_warnings,
        )
    };
    if session_id.is_empty() {
        return false;
    }
    if let Ok(mut st) = state().lock() {
        st.sealed_mirror = Some((session_id.clone(), answers.clone(), submitted, focus));
    }
    write_sealed_file(&sealed_path(), &session_id, &answers, submitted, focus)
}

fn write_sealed_file(
    path: &PathBuf,
    session_id: &str,
    answers: &str,
    submitted: bool,
    focus: u32,
) -> bool {
    use qlpm_common::crypto::{aead_seal, hex_encode, random_bytes};
    let nonce_vec = random_bytes(12);
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&nonce_vec);
    let plain = format!("{}\t{focus}\n{answers}", u8::from(submitted));
    let cipher = aead_seal(
        &seal_key(session_id),
        &nonce,
        session_id.as_bytes(),
        plain.as_bytes(),
    );
    let content = format!(
        "QLPM-EXAM-SEAL-v1\n{session_id}\n{}\n{}\n",
        hex_encode(&nonce),
        hex_encode(&cipher)
    );
    if let Some(parent) = path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, content).is_err() {
        return false;
    }
    std::fs::rename(&tmp, path).is_ok()
}

fn read_sealed_file(path: &PathBuf) -> Option<(String, String, bool, u32)> {
    use qlpm_common::crypto::{aead_open, hex_decode};
    let content = std::fs::read_to_string(path).ok()?;
    let mut lines = content.lines();
    if lines.next()? != "QLPM-EXAM-SEAL-v1" {
        return None;
    }
    let session_id = lines.next()?.to_string();
    if session_id.is_empty() {
        return None;
    }
    let nonce_vec = hex_decode(lines.next()?.trim())?;
    let mut nonce = [0u8; 12];
    if nonce_vec.len() != nonce.len() {
        return None;
    }
    nonce.copy_from_slice(&nonce_vec);
    let cipher = hex_decode(lines.next()?.trim())?;
    let plain = aead_open(
        &seal_key(&session_id),
        &nonce,
        session_id.as_bytes(),
        &cipher,
    )?;
    let plain = String::from_utf8(plain).ok()?;
    let (head, answers) = plain.split_once('\n')?;
    let (submitted, focus) = head.split_once('\t')?;
    Some((
        session_id,
        answers.to_string(),
        submitted == "1",
        focus.parse().ok()?,
    ))
}

// ---------------------------------------------------------------------------
// Tiện ích chuỗi cho HTML/JS nhúng
// ---------------------------------------------------------------------------

/// Chuỗi JS/JSON có dấu ngoặc kép, an toàn để nhúng trong thẻ
/// `<script>` (thoát cả `</script>` và ký tự phân dòng U+2028/29).
fn js_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Escape một trường `text` trong `answers_encoded` (phía JS dùng
/// cùng quy ước; hàm này để kiểm thử/đối chiếu và cho phía không
/// giao diện khi cần).
#[cfg_attr(not(test), allow(dead_code))]
fn escape_answer_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// Màn phòng chờ kiểu B trên máy học sinh: chọn mã/tên trong danh
/// sách lớp (gợi ý từ điểm danh đầu tiết), xác nhận họ tên + lớp +
/// số máy, rồi chờ giáo viên bắt đầu ca đồng loạt. Tên đã có máy
/// khác/vắng/miễn thi hiện rõ và không bấm được; máy giáo viên vẫn
/// là nơi khóa trùng cuối cùng khi hai máy bấm cùng lúc.
fn build_lobby_html(st: &ExamState) -> String {
    let payload = js_string(&st.lobby_payload_json);
    let message = js_string(&st.lobby_message);
    format!(
        r##"<!doctype html>
<html lang="vi"><head><meta charset="utf-8">
<title>QLPM-AI — Phòng chờ ca kiểm tra</title>
<style>
*{{box-sizing:border-box}} body{{margin:0;font-family:"Segoe UI",Arial,sans-serif;background:#eef6f8;color:#12303a}}
.wrap{{max-width:980px;margin:0 auto;padding:28px 22px 40px}}
.card{{background:#fff;border:1px solid #cde3e9;border-radius:18px;padding:22px 24px;box-shadow:0 10px 30px rgba(18,48,58,.10)}}
h1{{margin:0 0 6px;font-size:30px}} .sub{{color:#47636d;font-size:17px;margin:0 0 14px}}
.machine{{display:inline-block;background:#0e7490;color:#fff;border-radius:999px;padding:6px 14px;font-weight:800;font-size:17px}}
.msg{{display:none;margin:14px 0;padding:12px 14px;border-radius:12px;background:#fffbeb;border:1px solid #fcd34d;color:#92400e;font-weight:700}}
.msg.ok{{background:#f0fdf4;border-color:#86efac;color:#14532d}}
input[type=search]{{width:100%;font-size:19px;padding:13px 15px;border:2px solid #9fc9d6;border-radius:13px;margin:8px 0 14px}}
.grid{{display:grid;grid-template-columns:repeat(auto-fill,minmax(270px,1fr));gap:10px;max-height:52vh;overflow:auto;padding-right:4px}}
button.student{{text-align:left;border:2px solid #cde3e9;background:#f8fbfc;border-radius:13px;padding:12px 14px;font-size:17px;cursor:pointer;color:#12303a}}
button.student:hover:not(:disabled){{border-color:#0e7490;background:#ecfeff}}
button.student:disabled{{opacity:.55;cursor:not-allowed}}
button.student.suggested{{border-color:#16a34a;background:#f0fdf4}}
button.student.mine{{border-color:#0e7490;background:#ecfeff}}
.name{{font-weight:800}} .meta{{display:block;color:#47636d;font-size:14px;margin-top:3px}}
.badge{{display:inline-block;border-radius:999px;padding:2px 9px;font-size:13px;font-weight:800;margin-top:6px;background:#e2e8f0;color:#334155}}
.badge.ok{{background:#dcfce7;color:#14532d}} .badge.warn{{background:#fef3c7;color:#92400e}} .badge.bad{{background:#fee2e2;color:#991b1b}}
.banner{{margin:14px 0;padding:16px;border-radius:14px;background:#ecfeff;border:2px solid #67e8f9}}
.banner.suggest{{background:#f0fdf4;border-color:#86efac}}
.big{{font-size:34px;font-weight:900;margin:8px 0}} .waiting{{text-align:center;padding:26px 10px}}
.primary{{background:#0e7490;color:#fff;border:0;border-radius:12px;padding:13px 22px;font-size:18px;font-weight:800;cursor:pointer}}
.secondary{{background:#fff;color:#12303a;border:2px solid #9fc9d6;border-radius:12px;padding:12px 20px;font-size:17px;font-weight:700;cursor:pointer}}
.modal{{display:none;position:fixed;inset:0;background:rgba(10,35,45,.55);align-items:center;justify-content:center;padding:20px}}
.modal .box{{background:#fff;border-radius:18px;max-width:560px;width:100%;padding:26px;text-align:center}}
.note{{color:#47636d;margin-top:14px}}
</style></head><body>
<div class="wrap"><div class="card">
<h1>Phòng chờ ca kiểm tra</h1>
<p class="sub" id="subtitle"></p>
<span class="machine" id="machine"></span>
<div class="msg" id="msg"></div>
<div id="main"></div>
<p class="note">Em chọn đúng mã và họ tên của mình. Tên đã có bạn chọn ở máy khác sẽ bị khóa; nếu chọn nhầm, em báo thầy cô mở khóa/chuyển máy. Giáo viên mở khóa khẩn cấp: Ctrl+Alt+Shift+U.</p>
</div></div>
<div class="modal" id="confirmModal"><div class="box">
<h1>Xác nhận danh tính</h1>
<div class="big" id="confirmName"></div>
<p class="sub" id="confirmMeta"></p>
<p>Đây có đúng là em không? Bấm xác nhận xong tên của em sẽ khóa cho máy này và chờ thầy cô bắt đầu ca thi.</p>
<button class="secondary" id="confirmCancel">Chưa đúng, chọn lại</button>
<button class="primary" id="confirmOk">Đúng là em, xác nhận</button>
</div></div>
<div class="modal" id="emergencyModal"><div class="box">
<h1>Mở khóa khẩn cấp</h1>
<p class="sub">Giáo viên nhập mật khẩu để đóng phòng chờ trên máy này.</p>
<input type="password" id="emergencyPassword" autocomplete="off" style="width:100%;font-size:19px;padding:12px;border:2px solid #9fc9d6;border-radius:12px">
<div class="msg" id="emergencyMsg"></div>
<button class="secondary" id="emergencyCancel">Hủy</button>
<button class="primary" id="emergencyOk">Mở khóa</button>
</div></div>
<script>
"use strict";
let payload = JSON.parse({payload});
let pendingStudent = null;
let claimSent = false;
let searchQuery = "";
const $ = id => document.getElementById(id);
function esc(s){{return String(s==null?"":s).replace(/[&<>"']/g,c=>({{"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}}[c]));}}
function fold(s){{return String(s||"").normalize("NFD").replace(/[\u0300-\u036f]/g,"").replace(/đ/g,"d").replace(/Đ/g,"D").toLowerCase().trim();}}
function ipc(body){{if(window.ipc&&window.ipc.postMessage)window.ipc.postMessage(body);}}
function showMsg(text, ok){{const m=$("msg"); if(!text){{m.style.display="none";return;}} m.textContent=text; m.className="msg"+(ok?" ok":""); m.style.display="block";}}
function statusBadge(st){{
  if(st.status==="absent")return '<span class="badge bad">Vắng — không chọn được</span>';
  if(st.status==="exempt")return '<span class="badge bad">Miễn thi — không chọn được</span>';
  if(st.mine&&st.status==="claimed")return '<span class="badge ok">Đã xác nhận ở máy này</span>';
  if(st.mine)return '<span class="badge warn">Giáo viên đã gán máy này — bấm để xác nhận</span>';
  if(st.status==="claimed"||st.status==="teacher_confirmed")return '<span class="badge">Đã chọn ở máy số '+esc(st.taken_machine_number)+'</span>';
  if(st.status==="preassigned"||st.status==="teacher_assigned")return '<span class="badge warn">Đã gán máy số '+esc(st.taken_machine_number)+'</span>';
  return '<span class="badge ok">Chưa ai chọn</span>';
}}
function render(){{
  $("subtitle").textContent = (payload.title||"Ca kiểm tra")+" · Lớp "+(payload.class_name||"")+" · "+(payload.duration_mins||"")+" phút";
  $("machine").textContent = "Máy số "+(payload.machine_number||payload.machine_id||"");
  const main=$("main");
  if(payload.confirmed){{
    main.innerHTML='<div class="waiting"><div class="badge ok" style="font-size:16px">Đã xác nhận danh tính</div>'
      +'<div class="big">'+esc(payload.confirmed.name)+'</div>'
      +'<p class="sub">Mã '+esc(payload.confirmed.student_id)+' · Lớp '+esc(payload.class_name)+' · Máy số '+esc(payload.machine_number)+'</p>'
      +'<p style="font-size:19px">Em ngồi yên chờ thầy cô bắt đầu ca thi nhé. Đề sẽ hiện đồng loạt trên máy này.</p>'
      +'<p class="note">Đã xác nhận '+esc(payload.confirmed_count)+'/'+esc(payload.present_count)+' học sinh có mặt.</p></div>';
    return;
  }}
  let html="";
  if(payload.assigned){{
    html+='<div class="banner"><strong>Giáo viên đã gán máy này cho:</strong><div class="big">'+esc(payload.assigned.name)+'</div>'
      +'<p class="sub">Mã '+esc(payload.assigned.student_id)+' · Lớp '+esc(payload.class_name)+' · Máy số '+esc(payload.machine_number)+'</p>'
      +'<button class="primary" id="assignedConfirm">Đúng là em, xác nhận danh tính</button> '
      +'<span class="note">Nếu không đúng tên em, em báo thầy cô chuyển máy/mở khóa nhé.</span></div>';
  }} else if(payload.suggested_student_id){{
    const sug=(payload.students||[]).find(s=>s.student_id===payload.suggested_student_id);
    if(sug)html+='<div class="banner suggest"><strong>Gợi ý từ điểm danh đầu tiết:</strong> '+esc(sug.name)+' ('+esc(sug.student_id)+') — tên này được tô xanh trong danh sách, em kiểm tra đúng rồi bấm chọn nhé.</div>';
  }}
  html+='<label style="font-weight:800;font-size:17px">Tìm mã hoặc họ tên của em</label>'
    +'<input type="search" id="search" placeholder="Ví dụ: HS01 hoặc Nguyễn Văn A" autocomplete="off">'
    +'<div class="grid" id="grid"></div>'
    +'<p class="note">Đã xác nhận '+esc(payload.confirmed_count)+'/'+esc(payload.present_count)+' học sinh có mặt.</p>';
  main.innerHTML=html;
  const assignedBtn=$("assignedConfirm");
  if(assignedBtn)assignedBtn.onclick=()=>openConfirm(payload.assigned);
  const search=$("search");
  search.value=searchQuery;
  search.oninput=()=>{{searchQuery=search.value;renderGrid(search.value);}};
  renderGrid(searchQuery);
  if(document.activeElement!==search&&!pendingStudent)search.focus();
}}
function renderGrid(query){{
  const grid=$("grid"); if(!grid)return;
  const q=fold(query);
  const rows=(payload.students||[]).filter(st=>!q||fold(st.student_id).includes(q)||fold(st.name).includes(q));
  grid.innerHTML=rows.length?rows.map(st=>
    '<button type="button" class="student'+(st.student_id===payload.suggested_student_id?" suggested":"")+(st.mine?" mine":"")+'" data-id="'+esc(st.student_id)+'" '+(st.selectable&&!claimSent?"":"disabled")+'>'
    +'<span class="name">'+esc(st.name)+'</span><span class="meta">Mã '+esc(st.student_id)+'</span>'+statusBadge(st)+'</button>'
  ).join(""):'<p class="note">Không tìm thấy tên nào khớp. Em xóa bớt chữ tìm kiếm hoặc báo thầy cô nhé.</p>';
  grid.querySelectorAll("button.student").forEach(btn=>{{
    btn.onclick=()=>{{
      const st=(payload.students||[]).find(s=>s.student_id===btn.dataset.id);
      if(st)openConfirm(st);
    }};
  }});
}}
function openConfirm(st){{
  pendingStudent=st;
  $("confirmName").textContent=st.name;
  $("confirmMeta").textContent="Mã "+st.student_id+" · Lớp "+payload.class_name+" · Máy số "+payload.machine_number;
  $("confirmModal").style.display="flex";
  $("confirmOk").focus();
}}
$("confirmCancel").onclick=()=>{{pendingStudent=null;$("confirmModal").style.display="none";}};
$("confirmOk").onclick=()=>{{
  if(!pendingStudent||claimSent)return;
  claimSent=true;
  $("confirmModal").style.display="none";
  showMsg("Đang gửi xác nhận danh tính về máy giáo viên…", true);
  ipc("lobby-claim\t"+pendingStudent.student_id);
  render();
}};
window.__lobbyUpdate=function(payloadJson,message,action){{
  try{{payload=JSON.parse(payloadJson);}}catch(e){{return;}}
  claimSent=false;
  // Máy khác vừa chọn tên làm danh sách cập nhật: giữ chữ đang tìm
  // và hộp xác nhận đang mở nếu tên đó vẫn chọn được, tránh học
  // sinh bị đóng hộp xác nhận giữa chừng khi cả lớp chọn cùng lúc.
  const wasSearching=document.activeElement&&document.activeElement.id==="search";
  let keepConfirm=false;
  if(pendingStudent&&!payload.confirmed){{
    const fresh=(payload.students||[]).find(s=>s.student_id===pendingStudent.student_id);
    if(fresh&&fresh.selectable){{pendingStudent=fresh;keepConfirm=true;}}
  }}
  if(!keepConfirm){{pendingStudent=null;$("confirmModal").style.display="none";}}
  showMsg(message||"", action===2);
  render();
  if(wasSearching){{const search=$("search");if(search){{search.focus();search.setSelectionRange(search.value.length,search.value.length);}}}}
}};
window.__examEmergencyResult=function(ok,message){{
  const m=$("emergencyMsg"); m.textContent=message; m.className="msg"+(ok?" ok":""); m.style.display="block";
  if(ok)setTimeout(()=>{{$("emergencyModal").style.display="none";}},900);
}};
document.addEventListener("keydown",e=>{{
  if(e.ctrlKey&&e.altKey&&e.shiftKey&&(e.key==="U"||e.key==="u")){{
    e.preventDefault();
    $("emergencyModal").style.display="flex";
    $("emergencyPassword").value=""; $("emergencyPassword").focus();
  }}
  if(e.key==="Escape"){{pendingStudent=null;$("confirmModal").style.display="none";$("emergencyModal").style.display="none";}}
}});
$("emergencyCancel").onclick=()=>{{$("emergencyModal").style.display="none";}};
$("emergencyOk").onclick=()=>ipc("emergency-unlock\t"+$("emergencyPassword").value);
$("emergencyPassword").addEventListener("keydown",e=>{{if(e.key==="Enter")$("emergencyOk").click();}});
showMsg({message}, false);
render();
ipc("ready");
</script></body></html>"##
    )
}

fn build_html(st: &ExamState) -> String {
    if st.lobby {
        return build_lobby_html(st);
    }
    let meta = format!(
        "{{\"sessionId\":{},\"studentName\":{},\"className\":{},\"remainingSecs\":{},\"showScore\":{}}}",
        js_string(&st.session_id),
        js_string(&st.student_name),
        js_string(&st.class_name),
        current_remaining(st),
        st.show_score
    );
    EXAM_HTML
        .replace("__EXAM_META_JSON__", &meta)
        .replace("__EXAM_PAYLOAD_JSON__", &js_string(&st.payload_json))
}

/// Giao diện làm bài nhúng thẳng trong chương trình (không tải mạng).
/// Hai mốc `__EXAM_META_JSON__`/`__EXAM_PAYLOAD_JSON__` được thay khi
/// dựng cửa sổ; payload truyền dạng chuỗi JSON để phía JS tự phân
/// tích linh hoạt và báo lỗi rõ nếu đề hỏng.
const EXAM_HTML: &str = r##"<!DOCTYPE html>
<html lang="vi">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Làm bài kiểm tra</title>
<style>
  * { box-sizing: border-box; }
  html, body { margin: 0; padding: 0; }
  body { font-family: "Segoe UI", Arial, sans-serif; background: #eef4f6; color: #17323c; font-size: 17px; }
  header { background: #0e4d64; color: #fff; padding: 10px 18px; display: flex; flex-wrap: wrap; gap: 8px 22px; align-items: center; position: sticky; top: 0; z-index: 20; }
  header .title { font-size: 20px; font-weight: 700; }
  header .who { opacity: .92; }
  header .spacer { flex: 1; }
  #clock { font-size: 26px; font-weight: 800; font-variant-numeric: tabular-nums; background: rgba(255,255,255,.14); padding: 2px 14px; border-radius: 8px; }
  #clock.low { background: #b3261e; }
  #clock.critical { animation: blink 1s steps(2) infinite; }
  @keyframes blink { 50% { background: #7a1610; } }
  #saveState, #saveState2 { font-size: 14px; opacity: .95; }
  #focusBadge { font-size: 14px; background: rgba(255,255,255,.14); padding: 3px 10px; border-radius: 999px; }
  #focusBadge.warn { background: #b3261e; font-weight: 700; }
  button { font: inherit; cursor: pointer; border-radius: 8px; border: 1px solid #b9cdd4; background: #fff; color: #17323c; padding: 8px 16px; }
  button:hover:not(:disabled) { border-color: #0e4d64; }
  button:disabled { opacity: .45; cursor: default; }
  button.primary { background: #f2b33d; border-color: #d99a22; font-weight: 800; color: #3a2a05; }
  button.primary:hover:not(:disabled) { background: #ffc95e; }
  #practicalPanel { background: #fff8e6; border-bottom: 2px solid #e8c96a; padding: 14px 18px; }
  #practicalPanel[hidden] { display: none; }
  #practicalPanel h2 { margin: 0 0 8px; color: #7a5b00; font-size: 20px; }
  #practicalPanel .actions { display: flex; flex-wrap: wrap; gap: 10px; margin-top: 12px; }
  #practicalStatus { margin-top: 10px; font-weight: 700; color: #0e4d64; }
  #warnBanner { background: #fdecea; color: #7a1610; border-bottom: 2px solid #b3261e; padding: 10px 18px; font-weight: 600; }
  #toast { position: fixed; left: 50%; top: 74px; transform: translateX(-50%); background: #17323c; color: #fff; padding: 12px 20px; border-radius: 10px; z-index: 60; max-width: 86vw; box-shadow: 0 8px 28px rgba(0,0,0,.3); }
  main { display: flex; gap: 16px; padding: 16px; align-items: flex-start; max-width: 1500px; margin: 0 auto; }
  #questionPane { flex: 1; min-width: 0; }
  #gridPane { width: 272px; background: #fff; border: 1px solid #d4e2e7; border-radius: 12px; padding: 14px; position: sticky; top: 76px; }
  #gridPane h3 { margin: 0 0 10px; font-size: 16px; }
  #grid { display: grid; grid-template-columns: repeat(5, 1fr); gap: 7px; }
  #grid button { padding: 8px 0; font-weight: 700; position: relative; }
  #grid button.answered { background: #1e7d46; border-color: #1e7d46; color: #fff; }
  #grid button.partial { background: #bfe3cd; border-color: #1e7d46; }
  #grid button.current { outline: 3px solid #0e4d64; outline-offset: 1px; }
  #grid button.flagged::after { content: ""; position: absolute; top: 3px; right: 3px; width: 9px; height: 9px; border-radius: 50%; background: #f28c13; border: 1px solid #fff; }
  .legend { font-size: 13px; color: #4a6570; margin: 12px 0; line-height: 1.7; }
  .legend .dot { display: inline-block; width: 11px; height: 11px; border-radius: 3px; vertical-align: -1px; margin-right: 5px; border: 1px solid #b9cdd4; }
  #summary { font-size: 15px; margin: 10px 0 14px; }
  #gridPane .primary { width: 100%; padding: 12px; font-size: 18px; }
  .card { background: #fff; border: 1px solid #d4e2e7; border-radius: 12px; padding: 22px 26px; }
  .qhead { display: flex; flex-wrap: wrap; gap: 8px 16px; align-items: baseline; border-bottom: 1px solid #e3edf0; padding-bottom: 12px; margin-bottom: 16px; }
  .qhead .qno { font-size: 21px; font-weight: 800; color: #0e4d64; }
  .qhead .kind { background: #e3f0f5; color: #0e4d64; border-radius: 999px; padding: 2px 12px; font-size: 14px; font-weight: 700; }
  .qhead .points { color: #4a6570; font-size: 15px; }
  .qtext { font-size: 19px; line-height: 1.55; margin-bottom: 18px; white-space: normal; word-wrap: break-word; }
  .opt { display: flex; gap: 12px; align-items: flex-start; border: 1.5px solid #d4e2e7; border-radius: 10px; padding: 13px 16px; margin: 10px 0; cursor: pointer; line-height: 1.5; }
  .opt:hover { border-color: #0e4d64; }
  .opt.selected { border-color: #1e7d46; background: #eaf6ee; }
  .opt input { margin-top: 4px; width: 19px; height: 19px; flex: none; }
  .opt .letter { font-weight: 800; color: #0e4d64; flex: none; }
  .dsrow { display: flex; gap: 14px; align-items: center; border: 1.5px solid #d4e2e7; border-radius: 10px; padding: 12px 16px; margin: 10px 0; }
  .dsrow .statement { flex: 1; line-height: 1.5; }
  .dsrow .choices { display: flex; gap: 8px; flex: none; }
  .dsrow .choices button { min-width: 82px; font-weight: 700; }
  .dsrow .choices button.sel-d { background: #1e7d46; border-color: #1e7d46; color: #fff; }
  .dsrow .choices button.sel-s { background: #b3261e; border-color: #b3261e; color: #fff; }
  input[type="text"], textarea { font: inherit; width: 100%; border: 1.5px solid #b9cdd4; border-radius: 10px; padding: 12px 14px; line-height: 1.55; }
  input[type="text"]:focus, textarea:focus { outline: 2px solid #0e4d64; border-color: #0e4d64; }
  textarea { min-height: 220px; resize: vertical; }
  .blankrow { margin: 12px 0; }
  .blankrow label { display: block; font-weight: 700; margin-bottom: 6px; color: #0e4d64; }
  .groupbox { background: #fff8e6; border: 1.5px solid #e8c96a; border-radius: 12px; padding: 16px 20px; margin-bottom: 16px; line-height: 1.6; font-size: 18px; }
  .groupbox .glabel { font-weight: 800; color: #7a5b00; margin-bottom: 8px; font-size: 15px; text-transform: uppercase; letter-spacing: .04em; }
  .qimg { max-width: 100%; max-height: 420px; display: block; margin: 10px auto; border-radius: 8px; border: 1px solid #d4e2e7; }
  .matchrow { display: flex; gap: 14px; align-items: center; border: 1.5px solid #d4e2e7; border-radius: 10px; padding: 12px 16px; margin: 10px 0; }
  .matchrow .left { flex: 1; line-height: 1.5; }
  .matchrow select { font: inherit; max-width: 46%; padding: 9px 10px; border: 1.5px solid #b9cdd4; border-radius: 8px; background: #fff; }
  .matchrow.done { border-color: #1e7d46; background: #eaf6ee; }
  .navrow { display: flex; gap: 12px; margin-top: 16px; align-items: center; }
  .navrow .spacer { flex: 1; }
  #flagBtn.on { background: #fdeeda; border-color: #f28c13; font-weight: 700; }
  .clearchoice { font-size: 14px; padding: 5px 12px; margin-top: 4px; }
  #modal, #overlay, #emergency { position: fixed; inset: 0; background: rgba(10,35,45,.55); z-index: 50; display: flex; align-items: center; justify-content: center; padding: 18px; }
  #emergency { z-index: 70; }
  #modal[hidden], #overlay[hidden], #emergency[hidden], #toast[hidden], #warnBanner[hidden] { display: none; }
  #emergencyPassword { font: inherit; width: 100%; border: 1.5px solid #b9cdd4; border-radius: 10px; padding: 12px 14px; margin-top: 12px; }
  #emergencyPassword:focus { outline: 2px solid #0e4d64; border-color: #0e4d64; }
  #emergencyStatus { margin-top: 12px; font-weight: 700; color: #b3261e; min-height: 24px; }
  #emergencyStatus.ok { color: #1e7d46; }
  .dialog { background: #fff; border-radius: 14px; padding: 26px 30px; max-width: 560px; width: 100%; box-shadow: 0 16px 48px rgba(0,0,0,.35); }
  .dialog h2 { margin: 0 0 14px; color: #0e4d64; }
  .dialog .row { display: flex; gap: 12px; justify-content: flex-end; margin-top: 22px; }
  .dialog .score { font-size: 20px; font-weight: 800; color: #1e7d46; white-space: pre-wrap; }
  @media (max-width: 900px) {
    main { flex-direction: column; }
    #gridPane { width: 100%; position: static; order: -1; }
    #grid { grid-template-columns: repeat(8, 1fr); }
  }
</style>
</head>
<body>
<header>
  <div>
    <div class="title" id="examTitle">Bài kiểm tra</div>
    <div class="who" id="who"></div>
  </div>
  <div class="spacer"></div>
  <div id="saveState">Đang chuẩn bị…</div>
  <div id="focusBadge" title="Số lần chuyển khỏi cửa sổ làm bài">Cảnh báo chuyển cửa sổ: 0</div>
  <div id="saveState2" title="Mở khóa khẩn cấp cục bộ dành cho giáo viên">GV mở khóa khẩn cấp: Ctrl+Alt+Shift+U</div>
  <div id="clock">--:--</div>
  <button class="primary" id="submitTop" type="button">Nộp bài</button>
</header>
<section id="practicalPanel" hidden></section>
<div id="warnBanner" hidden></div>
<div id="toast" hidden></div>
<main>
  <section id="questionPane">
    <div class="card" id="card"></div>
    <div class="navrow">
      <button id="prevBtn" type="button">← Câu trước</button>
      <button id="flagBtn" type="button">⚑ Đánh dấu phân vân</button>
      <div class="spacer"></div>
      <button id="nextBtn" type="button">Câu sau →</button>
    </div>
  </section>
  <aside id="gridPane">
    <h3>Danh sách câu hỏi</h3>
    <div id="grid"></div>
    <div class="legend">
      <span class="dot" style="background:#1e7d46"></span>Đã làm
      <span class="dot" style="background:#bfe3cd"></span>Làm một phần<br>
      <span class="dot" style="background:#fff"></span>Chưa làm
      <span class="dot" style="background:#f28c13;border-radius:50%"></span>Phân vân
    </div>
    <div id="summary"></div>
  </aside>
</main>
<div id="modal" hidden>
  <div class="dialog">
    <h2>Nộp bài?</h2>
    <div id="modalBody"></div>
    <div class="row">
      <button id="modalCancel" type="button">Làm tiếp</button>
      <button id="modalOk" class="primary" type="button">Nộp bài</button>
    </div>
  </div>
</div>
<div id="overlay" hidden>
  <div class="dialog">
    <h2 id="overlayTitle"></h2>
    <div id="overlayBody"></div>
    <div class="row">
      <button id="overlayClose" class="primary" type="button" hidden>Đóng cửa sổ</button>
    </div>
  </div>
</div>
<div id="emergency" hidden>
  <div class="dialog">
    <h2>Mở khóa khẩn cấp — mật khẩu giáo viên</h2>
    <div>Chỉ dành cho giáo viên khi máy giáo viên/mạng LAN gặp sự cố. Bài đang làm sẽ được lưu và niêm phong trên máy này trước khi thoát; file thực hành (nếu có) được giữ nguyên.</div>
    <input id="emergencyPassword" type="password" autocomplete="off" placeholder="Nhập mật khẩu giáo viên">
    <div id="emergencyStatus"></div>
    <div class="row">
      <button id="emergencyCancel" type="button">Hủy</button>
      <button id="emergencyOk" class="primary" type="button">Mở khóa</button>
    </div>
  </div>
</div>
<script>
"use strict";
const META = __EXAM_META_JSON__;
const PAYLOAD_RAW = __EXAM_PAYLOAD_JSON__;

function esc(s) {
  return String(s == null ? "" : s)
    .replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;").replace(/'/g, "&#39;");
}
function rich(s) { return esc(s).replace(/\r\n|\r|\n/g, "<br>"); }
function richImg(s) {
  // Mốc [[IMG:id]] -> thẻ ảnh dữ liệu nhúng trong payload (không tải mạng).
  return rich(s).replace(/\[\[IMG:([A-Za-z0-9_-]+)\]\]/g, function (m, id) {
    const src = EXAM.images[id];
    return src ? "<img class='qimg' alt='Hình minh họa' src='" + src + "'>" : "";
  });
}
function asArray(v) { return Array.isArray(v) ? v : []; }
function str(v) { return v == null ? "" : String(v); }

function normalizeKind(raw) {
  const k = str(raw).toLowerCase().trim();
  if (["ds", "dung_sai", "dungsai", "dung-sai", "true_false", "truefalse", "tf"].includes(k)) return "ds"; // common: "true_false"
  if (["dien", "dien_khuyet", "dienkhuyet", "fill", "fill_blank", "blank", "cloze"].includes(k)) return "dien"; // common: "fill"
  if (["tl", "tu_luan", "tuluan", "tu-luan", "essay", "free_text", "text"].includes(k)) return "tl"; // common: "essay"
  if (["multi", "nhieu", "chon_nhieu", "multiple"].includes(k)) return "multi"; // common đợt 2
  if (["matching", "match", "ghep", "ghep_noi"].includes(k)) return "match"; // common đợt 2
  return "mcq";
}
function normalizeOptions(raw) {
  if (Array.isArray(raw)) {
    return raw.map(function (o, i) {
      if (o && typeof o === "object") {
        return { id: str(o.id != null ? o.id : i), text: str(o.text != null ? o.text : (o.label != null ? o.label : o.content)) };
      }
      return { id: String(i), text: str(o) };
    });
  }
  if (raw && typeof raw === "object") {
    return Object.keys(raw).map(function (key) { return { id: key, text: str(raw[key]) }; });
  }
  return [];
}
function normalizePayload() {
  let p = {};
  try { p = JSON.parse(PAYLOAD_RAW) || {}; } catch (e) { p = {}; }
  const questions = asArray(p.questions || p.items).map(function (q, i) {
    q = (q && typeof q === "object") ? q : {};
    let points = null;
    if (typeof q.points_milli === "number") points = q.points_milli / 1000;
    else if (typeof q.points === "number") points = q.points;
    return {
      id: str(q.id != null ? q.id : (q.qid != null ? q.qid : i)),
      kind: normalizeKind(q.kind || q.type),
      text: str(q.text != null ? q.text : (q.question != null ? q.question : q.content)),
      options: normalizeOptions(q.options || q.choices),
      rightOptions: normalizeOptions(q.right_options || q.rightOptions),
      groupId: str(q.group_id || q.groupId),
      points: points,
      // Bài làm trước gắn trong từng câu (common cũng gửi kèm dạng
      // này bên cạnh prior cấp trên cùng).
      answerRaw: (q.answer && typeof q.answer === "object")
        ? { values: asArray(q.answer.values).map(str), text: str(q.answer.text) }
        : null
    };
  });
  const prior = {};
  if (Array.isArray(p.prior)) {
    p.prior.forEach(function (a) {
      if (a && typeof a === "object") {
        prior[str(a.qid != null ? a.qid : a.id)] = {
          values: asArray(a.values).map(str),
          text: str(a.text)
        };
      }
    });
  } else if (p.prior && typeof p.prior === "object") {
    Object.keys(p.prior).forEach(function (qid) {
      const a = p.prior[qid] || {};
      prior[qid] = { values: asArray(a.values).map(str), text: str(a.text) };
    });
  }
  const groups = {};
  asArray(p.groups).forEach(function (g) {
    if (g && typeof g === "object") groups[str(g.id)] = str(g.text);
  });
  const images = {};
  asArray(p.images).forEach(function (img) {
    if (img && typeof img === "object" && img.data_b64) {
      images[str(img.id)] = "data:" + str(img.mime || "image/png") + ";base64," + str(img.data_b64);
    }
  });
  return { title: str(p.title || p.name), questions: questions, prior: prior, groups: groups, images: images,
    practical: (p.practical && typeof p.practical === "object") ? p.practical : null };
}

const EXAM = normalizePayload();
const answers = {};   // qid -> {choice, ds:{}, blanks:{}, text}
const flagged = new Set();
let current = 0;
let submitted = false;
let confirmed = false;
let paused = false;
let focusWarnings = 0;
let away = false;
let hadFocus = false;
let readyAt = Date.now();
let deadline = Date.now() + Math.max(0, META.remainingSecs || 0) * 1000;
let pausedRemainingMs = Math.max(0, META.remainingSecs || 0) * 1000;
let saveTimer = null;
let toastTimer = null;
let warnTimer = null;
let overlaySuppress = false; // cửa sổ chiếu/khóa của QLPM-AI đang chiếm tiêu điểm
let pendingFocusTimer = null;
let emergencyBusy = false;

function blankAnswer() { return { choice: "", choices: [], ds: {}, blanks: {}, match: {}, text: "" }; }
function pctDecode(s) {
  return s.replace(/%09/gi, "\t").replace(/%0A/gi, "\n").replace(/%2C/gi, ",").replace(/%25/gi, "%");
}
function pctEncode(s) {
  return s.replace(/%/g, "%25").replace(/,/g, "%2C").replace(/\t/g, "%09").replace(/\r?\n/g, "%0A");
}
function restorePrior() {
  EXAM.questions.forEach(function (q) {
    const a = blankAnswer();
    const prior = EXAM.prior[q.id] || q.answerRaw;
    if (prior) {
      if (q.kind === "multi") {
        a.choices = prior.values.filter(function (v) {
          return q.options.some(function (o) { return o.id === v; });
        });
      } else if (q.kind === "match") {
        prior.values.forEach(function (v) {
          const eq = v.indexOf("=");
          if (eq > 0) a.match[v.slice(0, eq)] = v.slice(eq + 1);
        });
      } else if (q.kind === "mcq") {
        const v = prior.values[0] || "";
        const byId = q.options.find(function (o) { return o.id === v; });
        const byText = q.options.find(function (o) { return o.text === v && v !== ""; });
        const byLetter = /^[A-Ha-h]$/.test(v) ? q.options[v.toUpperCase().charCodeAt(0) - 65] : null;
        a.choice = byId ? byId.id : (byText ? byText.id : (byLetter ? byLetter.id : v));
      } else if (q.kind === "ds") {
        prior.values.forEach(function (v, i) {
          const m = v.match(/^(.*)[:=]([DdSs]|true|false|dung|sai)$/i);
          if (m) {
            a.ds[m[1]] = /^[Dd]|^true$|^dung$/i.test(m[2]) ? "D" : "S";
          } else if (/^[DdSs10]$/.test(v) && q.options[i]) {
            a.ds[q.options[i].id] = (v === "1" || v.toUpperCase() === "D") ? "D" : "S";
          }
        });
      } else if (q.kind === "dien") {
        let sawValue = false;
        prior.values.forEach(function (v, i) {
          const eq = v.indexOf("=");
          if (eq > 0) { a.blanks[v.slice(0, eq)] = pctDecode(v.slice(eq + 1)); sawValue = true; }
          else if (q.options[i]) { a.blanks[q.options[i].id] = v; sawValue = true; }
        });
        if (sawValue && q.options.length <= 1) {
          // Một chỗ trống: giao diện dùng một ô nhập gắn với text.
          const only = q.options[0];
          a.text = only ? str(a.blanks[only.id]) : str(prior.values[0]);
        }
        if (!sawValue && prior.text) {
          if (q.options.length > 1) {
            const lines = prior.text.split(/\r?\n/);
            q.options.forEach(function (o, i) { a.blanks[o.id] = lines[i] || ""; });
          } else {
            a.text = prior.text;
          }
        }
      } else {
        a.text = prior.text || prior.values.join(", ");
      }
    }
    answers[q.id] = a;
  });
}
restorePrior();

function questionState(q) {
  const a = answers[q.id] || blankAnswer();
  if (q.kind === "mcq") return a.choice ? "answered" : "empty";
  if (q.kind === "multi") return a.choices.length ? "answered" : "empty";
  if (q.kind === "match") {
    const done = q.options.filter(function (o) { return a.match[o.id]; }).length;
    return done === 0 ? "empty" : (done >= q.options.length ? "answered" : "partial");
  }
  if (q.kind === "ds") {
    const total = Math.max(1, q.options.length);
    const done = q.options.length
      ? q.options.filter(function (o) { return a.ds[o.id]; }).length
      : (a.ds["1"] ? 1 : 0);
    return done === 0 ? "empty" : (done >= total ? "answered" : "partial");
  }
  if (q.kind === "dien") {
    if (q.options.length > 1) {
      const done = q.options.filter(function (o) { return str(a.blanks[o.id]).trim() !== ""; }).length;
      return done === 0 ? "empty" : (done >= q.options.length ? "answered" : "partial");
    }
    return a.text.trim() !== "" ? "answered" : "empty";
  }
  return a.text.trim() !== "" ? "answered" : "empty";
}
function escapeText(s) {
  return str(s).replace(/\r/g, "").replace(/\\/g, "\\\\").replace(/\t/g, "\\t").replace(/\n/g, "\\n");
}
function encodeAnswers() {
  return EXAM.questions.map(function (q) {
    const a = answers[q.id] || blankAnswer();
    let values = [];
    let text = "";
    if (q.kind === "mcq") {
      if (a.choice) values = [a.choice];
    } else if (q.kind === "multi") {
      values = a.choices.slice();
    } else if (q.kind === "match") {
      q.options.forEach(function (o) { if (a.match[o.id]) values.push(o.id + "=" + a.match[o.id]); });
    } else if (q.kind === "ds") {
      const opts = q.options.length ? q.options : [{ id: "1", text: "" }];
      opts.forEach(function (o) { if (a.ds[o.id]) values.push(o.id + ":" + a.ds[o.id]); });
    } else if (q.kind === "dien") {
      if (q.options.length > 1) {
        values = q.options.map(function (o) { return o.id + "=" + pctEncode(str(a.blanks[o.id])); });
      } else {
        text = a.text;
      }
    } else {
      text = a.text;
    }
    return q.id + "\t" + values.join(",") + "\t" + escapeText(text);
  }).join("\n");
}

function setSaveState(text) { document.getElementById("saveState").textContent = text; }
function ipc(body) {
  if (window.ipc && typeof window.ipc.postMessage === "function") {
    window.ipc.postMessage(body);
    return true;
  }
  return false;
}
function sendAnswers(isSubmit) {
  if (saveTimer) { clearTimeout(saveTimer); saveTimer = null; }
  setSaveState(isSubmit ? "Đang nộp bài…" : "Đang lưu trên máy này…");
  const ok = ipc("answers\t" + (isSubmit ? "1" : "0") + "\t" + focusWarnings + "\n" + encodeAnswers());
  if (!ok) setSaveState("Đã lưu trên máy này (chưa gửi được tới máy giáo viên)");
}
function scheduleSave() {
  if (submitted) return;
  setSaveState("Đang sửa bài…");
  if (saveTimer) clearTimeout(saveTimer);
  saveTimer = setTimeout(function () { sendAnswers(false); }, 800);
}
window.__examSaveState = function (kind) {
  if (confirmed) return;
  if (kind === "seal-error") {
    setSaveState("⚠ Chưa lưu được trên máy này — em báo thầy cô ngay nhé");
  } else if (!submitted) {
    setSaveState("Đã lưu trên máy này • đang gửi tới máy giáo viên…");
  } else {
    setSaveState("Đã nộp • đang chờ máy giáo viên xác nhận…");
  }
};
function openEmergency() {
  const box = document.getElementById("emergency");
  if (!box.hidden) return;
  document.getElementById("emergencyStatus").textContent = "";
  document.getElementById("emergencyStatus").className = "";
  document.getElementById("emergencyPassword").value = "";
  box.hidden = false;
  document.getElementById("emergencyPassword").focus();
}
function closeEmergency() {
  if (emergencyBusy) return;
  document.getElementById("emergency").hidden = true;
  document.getElementById("emergencyPassword").value = "";
}
function submitEmergency() {
  if (emergencyBusy) return;
  const pwd = document.getElementById("emergencyPassword").value;
  if (!pwd) {
    document.getElementById("emergencyStatus").textContent = "Vui lòng nhập mật khẩu giáo viên.";
    return;
  }
  emergencyBusy = true;
  document.getElementById("emergencyOk").disabled = true;
  document.getElementById("emergencyCancel").disabled = true;
  const status = document.getElementById("emergencyStatus");
  status.className = "";
  status.textContent = "Đang kiểm tra mật khẩu…";
  // Lưu bản bài mới nhất trước, rồi mới gửi mật khẩu: thứ tự IPC
  // được giữ nên phía Rust niêm phong đúng bản mới nhất.
  sendAnswers(false);
  ipc("emergency-unlock\t" + pwd);
  document.getElementById("emergencyPassword").value = "";
}
window.__examEmergencyResult = function (ok, message) {
  emergencyBusy = false;
  document.getElementById("emergencyOk").disabled = false;
  document.getElementById("emergencyCancel").disabled = false;
  const status = document.getElementById("emergencyStatus");
  status.textContent = message || "";
  status.className = ok ? "ok" : "";
  if (!ok) document.getElementById("emergencyPassword").focus();
};
window.__examOverlaySuppress = function (v) {
  overlaySuppress = !!v;
  if (overlaySuppress && pendingFocusTimer) {
    // Chiếu/khóa của QLPM-AI vừa chiếm tiêu điểm: hủy cảnh báo
    // chuyển cửa sổ đang chờ, không ghi vi phạm oan.
    clearTimeout(pendingFocusTimer);
    pendingFocusTimer = null;
    away = false;
  }
};
window.__examReceipt = function (seq, isSubmitted, message) {
  if (isSubmitted) {
    submitted = true;
    confirmed = true;
    paused = false;
    setSaveState("Máy giáo viên đã nhận bài nộp ✓");
    showOverlay("Đã nộp bài ✓",
      message
        ? (META.showScore ? "Kết quả của em:\n" : "") + message
        : "Máy giáo viên đã nhận bài của em. Em có thể đóng cửa sổ này.",
      true);
    renderAll();
    return;
  }
  const now = new Date();
  const hh = String(now.getHours()).padStart(2, "0");
  const mm = String(now.getMinutes()).padStart(2, "0");
  const ss = String(now.getSeconds()).padStart(2, "0");
  setSaveState("Máy giáo viên đã nhận bản lưu (lần " + seq + ") lúc " + hh + ":" + mm + ":" + ss + " ✓");
  if (message) toast(message);
};
window.__examControl = function (action, remainingSecs, message) {
  if (action === 0 || action === 6) {
    if (!submitted) {
      if (paused) pausedRemainingMs = Math.max(0, remainingSecs) * 1000;
      else deadline = Date.now() + Math.max(0, remainingSecs) * 1000;
      tickClock();
    }
    toast(message || (action === 6 ? "Thầy cô đã cập nhật thời gian làm bài." : ""));
  } else if (action === 1) {
    if (!submitted && !paused) {
      paused = true;
      pausedRemainingMs = Math.max(0, deadline - Date.now());
    }
    showOverlay("Tạm dừng làm bài", message || "Thầy cô đang tạm dừng bài kiểm tra. Em chờ hướng dẫn tiếp theo nhé.", false);
    renderAll();
  } else if (action === 2) {
    paused = false;
    if (remainingSecs > 0) pausedRemainingMs = remainingSecs * 1000;
    deadline = Date.now() + pausedRemainingMs;
    hideOverlay();
    toast(message || "Tiếp tục làm bài nhé!");
    renderAll();
  } else if (action === 3) {
    hideOverlay();
    paused = false;
    if (!submitted) {
      toast(message || "Thầy cô thu bài ngay bây giờ.");
      submitNow();
    }
  } else if (action === 7) {
    // Giáo viên mở lại bài đã nộp: bỏ khóa, làm tiếp từ bài đã lưu.
    submitted = false;
    confirmed = false;
    paused = false;
    if (remainingSecs > 0) deadline = Date.now() + remainingSecs * 1000;
    hideOverlay();
    if (message) toast(message);
    renderAll();
  } else if (action === 4) {
    showOverlay("Kết thúc bài kiểm tra", message || "Thầy cô đã kết thúc phiên làm bài trên máy này.", false);
  } else {
    toast(message || "");
  }
};

window.__examPracticalStatus = function (message) {
  const el = document.getElementById("practicalStatus");
  if (el) el.textContent = message || "";
  toast(message || "");
};
function renderPractical() {
  const panel = document.getElementById("practicalPanel");
  const p = EXAM.practical;
  if (!p || !p.enabled) { panel.hidden = true; return; }
  const apps = asArray(p.allowed_apps).map(function (app) {
    return "<button type='button' data-practical-app='" + esc(app.code) + "' title='Mở " + esc(app.label) + " để làm phần thực hành'>" + esc(app.label) + "</button>";
  }).join("");
  panel.innerHTML = "<h2>Phần thực hành</h2>"
    + "<div>" + rich(p.instructions || "Em làm bài thực hành trong thư mục ca thi.") + "</div>"
    + "<div><b>Thư mục ca thi:</b> Desktop\\" + esc(p.folder || "") + "</div>"
    + "<div><b>Điểm:</b> lý thuyết " + fmtPoints((p.theory_points_milli || 0) / 1000)
    + " • thực hành " + fmtPoints((p.practical_points_milli || 0) / 1000) + "</div>"
    + (asArray(p.starter_files).length ? "<div><b>File dữ liệu ban đầu:</b> " + asArray(p.starter_files).map(esc).join(", ") + "</div>" : "")
    + (asArray(p.required_files).length ? "<div><b>File bắt buộc nộp đúng tên:</b> " + asArray(p.required_files).map(esc).join(", ") + "</div>" : "")
    + "<div>Tự sao lưu file đang làm về máy giáo viên mỗi " + esc(p.autosave_secs || 60) + " giây. Khi nộp, cả lý thuyết và thực hành được thu; máy giáo viên kiểm tra đủ file rồi mới xóa bản trên máy này.</div>"
    + "<div class='actions'><button type='button' id='practicalFolder' title='Mở thư mục riêng của ca thi trên Desktop'>Mở thư mục ca thi</button>"
    + apps
    + "<button type='button' id='practicalMinimize' title='Thu nhỏ cửa sổ lý thuyết để chuyển sang ứng dụng thực hành được phép'>Thu nhỏ để làm thực hành</button></div>"
    + "<div id='practicalStatus'></div>";
  panel.hidden = false;
  document.getElementById("practicalFolder").addEventListener("click", function () { ipc("practical-open-folder"); });
  document.getElementById("practicalMinimize").addEventListener("click", function () { ipc("practical-minimize"); });
  panel.querySelectorAll("[data-practical-app]").forEach(function (btn) {
    btn.addEventListener("click", function () { ipc("practical-open-app\t" + btn.getAttribute("data-practical-app")); });
  });
}
function toast(message) {
  if (!message) return;
  const el = document.getElementById("toast");
  el.textContent = message;
  el.hidden = false;
  if (toastTimer) clearTimeout(toastTimer);
  toastTimer = setTimeout(function () { el.hidden = true; }, 6000);
}
function showOverlay(title, body, canClose) {
  document.getElementById("overlayTitle").textContent = title;
  const bodyEl = document.getElementById("overlayBody");
  bodyEl.textContent = body;
  bodyEl.className = confirmed && META.showScore ? "score" : "";
  bodyEl.style.whiteSpace = "pre-wrap";
  document.getElementById("overlayClose").hidden = !canClose;
  document.getElementById("overlay").hidden = false;
}
function hideOverlay() { document.getElementById("overlay").hidden = true; }

function kindLabel(kind) {
  return { mcq: "Trắc nghiệm", multi: "Nhiều đáp án — chọn tất cả đáp án đúng", match: "Ghép nối", ds: "Đúng / Sai", dien: "Điền khuyết", tl: "Tự luận" }[kind] || "Câu hỏi";
}
function fmtPoints(p) {
  if (p == null || !isFinite(p)) return "";
  const s = (Math.round(p * 100) / 100).toString().replace(".", ",");
  return s + " điểm";
}
function locked() { return submitted || paused; }

function renderQuestion() {
  const card = document.getElementById("card");
  const q = EXAM.questions[current];
  if (!q) {
    card.innerHTML = "<div class='qtext'>Chưa nhận được câu hỏi nào. Em báo thầy cô giúp nhé.</div>";
    return;
  }
  const a = answers[q.id];
  const dis = locked() ? " disabled" : "";
  let html = "";
  if (q.groupId && EXAM.groups[q.groupId]) {
    html += "<div class='groupbox'><div class='glabel'>Đoạn văn / dữ kiện dùng chung</div>"
      + richImg(EXAM.groups[q.groupId]) + "</div>";
  }
  html += "<div class='qhead'><span class='qno'>Câu " + (current + 1) + "/" + EXAM.questions.length + "</span>"
    + "<span class='kind'>" + kindLabel(q.kind) + "</span>"
    + (q.points != null ? "<span class='points'>" + fmtPoints(q.points) + "</span>" : "")
    + "</div><div class='qtext'>" + richImg(q.text) + "</div>";
  if (q.kind === "mcq" || q.kind === "multi") {
    q.options.forEach(function (o, i) {
      const letter = String.fromCharCode(65 + i);
      const sel = q.kind === "multi" ? a.choices.includes(o.id) : a.choice === o.id;
      html += "<label class='opt" + (sel ? " selected" : "") + "'>"
        + "<input type='" + (q.kind === "multi" ? "checkbox" : "radio") + "' name='mcq' value='" + esc(o.id) + "'" + (sel ? " checked" : "") + dis + ">"
        + "<span class='letter'>" + letter + ".</span><span>" + richImg(o.text) + "</span></label>";
    });
    if ((a.choice || a.choices.length) && !locked()) {
      html += "<button type='button' class='clearchoice' id='clearChoice'>Xóa lựa chọn</button>";
    }
  } else if (q.kind === "match") {
    q.options.forEach(function (o, i) {
      const chosen = a.match[o.id] || "";
      html += "<div class='matchrow" + (chosen ? " done" : "") + "'><div class='left'><b>"
        + (i + 1) + ".</b> " + richImg(o.text) + "</div>"
        + "<select data-match='" + esc(o.id) + "'" + dis + ">"
        + "<option value=''>— chọn mục ghép đúng —</option>"
        + q.rightOptions.map(function (r, ri) {
            return "<option value='" + esc(r.id) + "'" + (chosen === r.id ? " selected" : "") + ">"
              + String.fromCharCode(97 + ri) + ". " + esc(r.text.replace(/\[\[IMG:[^\]]+\]\]/g, "(hình)")) + "</option>";
          }).join("")
        + "</select></div>";
    });
    q.rightOptions.forEach(function (r, ri) {
      if (/\[\[IMG:/.test(r.text)) {
        html += "<div class='matchrow'><div class='left'><b>" + String.fromCharCode(97 + ri)
          + ".</b> " + richImg(r.text) + "</div></div>";
      }
    });
  } else if (q.kind === "ds") {
    const opts = q.options.length ? q.options : [{ id: "1", text: "Ý trên đúng hay sai?" }];
    opts.forEach(function (o, i) {
      const v = a.ds[o.id] || "";
      html += "<div class='dsrow'><div class='statement'><b>" + String.fromCharCode(97 + i) + ")</b> " + richImg(o.text) + "</div>"
        + "<div class='choices'>"
        + "<button type='button' data-ds='" + esc(o.id) + "' data-v='D' class='" + (v === "D" ? "sel-d" : "") + "'" + dis + ">Đúng</button>"
        + "<button type='button' data-ds='" + esc(o.id) + "' data-v='S' class='" + (v === "S" ? "sel-s" : "") + "'" + dis + ">Sai</button>"
        + "</div></div>";
    });
  } else if (q.kind === "dien") {
    if (q.options.length > 1) {
      q.options.forEach(function (o, i) {
        html += "<div class='blankrow'><label>" + esc(o.text || ("Chỗ trống " + (i + 1))) + "</label>"
          + "<input type='text' data-blank='" + esc(o.id) + "' value='" + esc(a.blanks[o.id] || "") + "' autocomplete='off'" + dis + "></div>";
      });
    } else {
      html += "<input type='text' id='dienText' value='" + esc(a.text) + "' placeholder='Điền câu trả lời của em vào đây' autocomplete='off'" + dis + ">";
    }
  } else {
    html += "<textarea id='tlText' placeholder='Viết bài làm của em vào đây…'" + dis + ">" + esc(a.text) + "</textarea>";
  }
  card.innerHTML = html;

  card.querySelectorAll("input[name='mcq']").forEach(function (input) {
    input.addEventListener("change", function () {
      if (q.kind === "multi") {
        if (input.checked) { if (!a.choices.includes(input.value)) a.choices.push(input.value); }
        else a.choices = a.choices.filter(function (v) { return v !== input.value; });
      } else {
        a.choice = input.value;
      }
      renderAll();
      scheduleSave();
    });
  });
  card.querySelectorAll("select[data-match]").forEach(function (sel) {
    sel.addEventListener("change", function () {
      const id = sel.getAttribute("data-match");
      if (sel.value) a.match[id] = sel.value; else delete a.match[id];
      renderAll();
      scheduleSave();
    });
  });
  const clearBtn = document.getElementById("clearChoice");
  if (clearBtn) clearBtn.addEventListener("click", function () {
    a.choice = "";
    a.choices = [];
    renderAll();
    scheduleSave();
  });
  card.querySelectorAll("button[data-ds]").forEach(function (btn) {
    btn.addEventListener("click", function () {
      const id = btn.getAttribute("data-ds");
      const v = btn.getAttribute("data-v");
      if (a.ds[id] === v) delete a.ds[id]; else a.ds[id] = v;
      renderAll();
      scheduleSave();
    });
  });
  card.querySelectorAll("input[data-blank]").forEach(function (input) {
    input.addEventListener("input", function () {
      a.blanks[input.getAttribute("data-blank")] = input.value;
      renderGrid();
      scheduleSave();
    });
  });
  const dienText = document.getElementById("dienText");
  if (dienText) dienText.addEventListener("input", function () {
    a.text = dienText.value;
    renderGrid();
    scheduleSave();
  });
  const tlText = document.getElementById("tlText");
  if (tlText) tlText.addEventListener("input", function () {
    a.text = tlText.value;
    renderGrid();
    scheduleSave();
  });
}
function renderGrid() {
  const grid = document.getElementById("grid");
  grid.innerHTML = "";
  let answered = 0, partial = 0;
  EXAM.questions.forEach(function (q, i) {
    const st = questionState(q);
    if (st === "answered") answered++;
    if (st === "partial") partial++;
    const btn = document.createElement("button");
    btn.type = "button";
    btn.textContent = String(i + 1);
    btn.title = "Câu " + (i + 1) + (st === "answered" ? " — đã làm" : st === "partial" ? " — làm một phần" : " — chưa làm")
      + (flagged.has(q.id) ? " — phân vân" : "");
    btn.className = (st === "answered" ? "answered" : st === "partial" ? "partial" : "")
      + (i === current ? " current" : "") + (flagged.has(q.id) ? " flagged" : "");
    btn.addEventListener("click", function () { current = i; renderAll(); });
    grid.appendChild(btn);
  });
  document.getElementById("summary").textContent =
    "Đã làm " + answered + "/" + EXAM.questions.length + " câu"
    + (partial ? " • làm một phần " + partial + " câu" : "")
    + (flagged.size ? " • phân vân " + flagged.size + " câu" : "");
}
function renderNav() {
  const q = EXAM.questions[current];
  document.getElementById("prevBtn").disabled = current <= 0;
  document.getElementById("nextBtn").disabled = current >= EXAM.questions.length - 1;
  const flagBtn = document.getElementById("flagBtn");
  const on = q ? flagged.has(q.id) : false;
  flagBtn.className = on ? "on" : "";
  flagBtn.textContent = on ? "⚑ Đang phân vân (bấm để bỏ)" : "⚑ Đánh dấu phân vân";
  flagBtn.disabled = !q || locked();
  document.getElementById("submitTop").disabled = submitted || EXAM.questions.length === 0;
}
function renderAll() { renderQuestion(); renderGrid(); renderNav(); }

function submitNow() {
  if (submitted) return;
  submitted = true;
  document.getElementById("modal").hidden = true;
  renderAll();
  sendAnswers(true);
  toast("Đã nộp bài. Em chờ máy giáo viên xác nhận nhé.");
}
function askSubmit() {
  if (submitted || paused) return;
  const unanswered = [];
  const partial = [];
  EXAM.questions.forEach(function (q, i) {
    const st = questionState(q);
    if (st === "empty") unanswered.push(i + 1);
    if (st === "partial") partial.push(i + 1);
  });
  let body = "Em đã làm " + (EXAM.questions.length - unanswered.length - partial.length)
    + "/" + EXAM.questions.length + " câu.";
  if (partial.length) body += "\nCâu làm một phần: " + partial.join(", ") + ".";
  if (unanswered.length) body += "\nCâu chưa làm: " + unanswered.join(", ") + ".";
  if (flagged.size) body += "\nCâu đang phân vân: " + EXAM.questions
    .map(function (q, i) { return flagged.has(q.id) ? i + 1 : null; })
    .filter(function (v) { return v != null; }).join(", ") + ".";
  if (EXAM.practical && EXAM.practical.enabled) {
    body += "\n\nPhần thực hành trong thư mục Desktop\\" + str(EXAM.practical.folder)
      + " cũng được thu ngay. File bắt buộc: " + asArray(EXAM.practical.required_files).join(", ")
      + ". Máy giáo viên kiểm tra đủ file rồi mới xóa bản trên máy này; thiếu file thì bản trên máy được giữ."
      + "\n\nTrước khi bấm Nộp bài, em hãy lưu file bài làm và đóng Word/Excel/PowerPoint/LibreOffice. "
      + "Nếu ứng dụng còn mở, phần chưa lưu có thể chưa nằm trong file được thu và file chính sẽ được giữ lại trên máy này.";
  }
  body += "\n\nNộp rồi sẽ không sửa được nữa. Em chắc chắn nộp chứ?";
  const bodyEl = document.getElementById("modalBody");
  bodyEl.textContent = body;
  bodyEl.style.whiteSpace = "pre-wrap";
  document.getElementById("modal").hidden = false;
}

function fmtClock(totalSecs) {
  totalSecs = Math.max(0, totalSecs);
  const h = Math.floor(totalSecs / 3600);
  const m = Math.floor((totalSecs % 3600) / 60);
  const s = totalSecs % 60;
  const mm = String(m).padStart(2, "0");
  const ss = String(s).padStart(2, "0");
  return h > 0 ? h + ":" + mm + ":" + ss : mm + ":" + ss;
}
function tickClock() {
  const remainMs = paused ? pausedRemainingMs : deadline - Date.now();
  const remainSecs = Math.ceil(remainMs / 1000);
  const clock = document.getElementById("clock");
  clock.textContent = fmtClock(remainSecs);
  clock.className = remainSecs <= 60 ? "low critical" : (remainSecs <= 300 ? "low" : "");
  if (remainMs <= 0 && !paused && !submitted && EXAM.questions.length > 0) {
    toast("Hết giờ! Bài của em được tự động nộp.");
    submitNow();
  }
}

const lastViolationAt = {};
function reportViolation(kind, detail) {
  if (submitted || paused) return;
  const now = Date.now();
  if (now - (lastViolationAt[kind] || 0) < 2000) return; // chống ngập nhật ký
  lastViolationAt[kind] = now;
  ipc("violation\t" + kind + "\t" + String(detail || "").replace(/[\t\r\n]+/g, " ").slice(0, 300));
}
function noteFocusLost(kind) {
  if (submitted || paused || away) return;
  if (EXAM.practical && EXAM.practical.enabled) {
    away = true;
    const badge = document.getElementById("focusBadge");
    badge.textContent = "Đang chuyển sang phần thực hành được phép";
    badge.className = "";
    return;
  }
  if (Date.now() - readyAt < 1000) return;
  if (overlaySuppress) return; // chiếu/khóa của QLPM-AI: không ghi oan
  if (pendingFocusTimer) return; // đã có một lần mất tiêu điểm đang chờ phân loại
  // Chờ ngắn trước khi đếm: phía Rust kiểm tra cửa sổ tiền cảnh
  // mỗi 500 ms và báo __examOverlaySuppress nếu chính QLPM-AI
  // (chiếu/khóa) chiếm tiêu điểm; học sinh quay lại ngay trong
  // khoảng chờ (focus/visible) cũng hủy cảnh báo. Hết chờ mà vẫn
  // mất tiêu điểm và không phải lớp phủ QLPM mới đếm đúng một lần.
  const violationKind = kind || 1;
  pendingFocusTimer = setTimeout(function () {
    pendingFocusTimer = null;
    if (submitted || paused || overlaySuppress || document.hasFocus()) return;
    if (EXAM.practical && EXAM.practical.enabled) return;
    away = true;
    focusWarnings++;
    reportViolation(violationKind, violationKind === 2
      ? "Cửa sổ làm bài bị ẩn/thu nhỏ (lần " + focusWarnings + ")"
      : "Chuyển khỏi cửa sổ làm bài (lần " + focusWarnings + ")");
    const badge = document.getElementById("focusBadge");
    badge.textContent = "Cảnh báo chuyển cửa sổ: " + focusWarnings;
    badge.className = "warn";
    const banner = document.getElementById("warnBanner");
    banner.textContent = "⚠ Cảnh báo: em vừa chuyển khỏi cửa sổ làm bài (lần " + focusWarnings
      + "). Số lần này được gửi về máy giáo viên. Em quay lại làm bài ngay nhé!";
    banner.hidden = false;
    if (warnTimer) clearTimeout(warnTimer);
    warnTimer = setTimeout(function () { banner.hidden = true; }, 8000);
    sendAnswers(false);
  }, 1500);
}
function cancelPendingFocus() {
  if (pendingFocusTimer) { clearTimeout(pendingFocusTimer); pendingFocusTimer = null; }
}
window.addEventListener("focus", function () { hadFocus = true; away = false; cancelPendingFocus(); });
window.addEventListener("blur", function () { if (hadFocus) noteFocusLost(1); });
document.addEventListener("visibilitychange", function () {
  if (document.hidden) noteFocusLost(2);
  else { away = false; cancelPendingFocus(); }
});

// Chặn sao chép/dán/menu chuột phải và phím tắt rời bài (mức JS;
// Alt+Tab là phím hệ điều hành nên chỉ đếm cảnh báo ở trên).
document.addEventListener("contextmenu", function (e) {
  e.preventDefault();
  reportViolation(5, "Mở menu chuột phải trong giờ kiểm tra");
});
["copy", "cut", "paste", "drop", "dragstart"].forEach(function (name) {
  document.addEventListener(name, function (e) {
    e.preventDefault();
    if (name === "copy" || name === "cut") reportViolation(3, "Thử sao chép/cắt nội dung đề");
    if (name === "paste" || name === "drop") reportViolation(4, "Thử dán/thả nội dung vào bài làm");
  });
});
document.addEventListener("dragover", function (e) { e.preventDefault(); });
document.addEventListener("selectstart", function (e) {
  const t = e.target;
  if (!(t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA"))) e.preventDefault();
});
document.addEventListener("keydown", function (e) {
  const key = (e.key || "").toLowerCase();
  // Mở khóa khẩn cấp cục bộ cho giáo viên: kiểm tra trước danh
  // sách phím chặn (Ctrl+U nằm trong danh sách đó) và không ghi
  // vi phạm cho tổ hợp này.
  if (e.ctrlKey && e.altKey && e.shiftKey && key === "u") {
    e.preventDefault();
    e.stopPropagation();
    openEmergency();
    return;
  }
  if (!document.getElementById("emergency").hidden) {
    if (e.key === "Escape") { e.preventDefault(); closeEmergency(); }
    return; // giáo viên đang nhập mật khẩu: không chặn/ghi vi phạm phím gõ
  }
  if (e.key === "F5" || e.key === "F12" || e.metaKey
      || (e.altKey && (e.key === "F4" || e.key === "Tab" || e.key === "Escape"))
      || (e.ctrlKey && ["w", "t", "n", "p", "s", "u", "r"].includes(key))
      || (e.ctrlKey && e.shiftKey && ["i", "j", "c"].includes(key))) {
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "F12" || (e.ctrlKey && e.shiftKey)) {
      reportViolation(7, "Thử mở công cụ phát triển (DevTools)");
    } else if (e.altKey && e.key === "F4") {
      reportViolation(8, "Thử đóng cửa sổ làm bài (Alt+F4)");
    } else {
      reportViolation(6, "Phím tắt bị chặn: " + (e.ctrlKey ? "Ctrl+" : "") + (e.altKey ? "Alt+" : "") + e.key);
    }
    return;
  }
  const t = e.target;
  const typing = t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.tagName === "SELECT");
  if (typing || locked()) return;
  if (e.key === "ArrowRight" && current < EXAM.questions.length - 1) { current++; renderAll(); }
  else if (e.key === "ArrowLeft" && current > 0) { current--; renderAll(); }
  else {
    const q = EXAM.questions[current];
    if (q && (q.kind === "mcq" || q.kind === "multi")) {
      let idx = -1;
      if (/^[a-h]$/.test(key)) idx = key.charCodeAt(0) - 97;
      else if (/^[1-8]$/.test(key)) idx = Number(key) - 1;
      if (idx >= 0 && q.options[idx]) {
        const a = answers[q.id];
        if (q.kind === "multi") {
          const id = q.options[idx].id;
          a.choices = a.choices.includes(id)
            ? a.choices.filter(function (v) { return v !== id; })
            : a.choices.concat([id]);
        } else {
          a.choice = q.options[idx].id;
        }
        renderAll();
        scheduleSave();
      }
    }
  }
}, true);
window.addEventListener("beforeunload", function (e) {
  if (!confirmed) { e.preventDefault(); e.returnValue = ""; }
});

document.getElementById("prevBtn").addEventListener("click", function () {
  if (current > 0) { current--; renderAll(); }
});
document.getElementById("nextBtn").addEventListener("click", function () {
  if (current < EXAM.questions.length - 1) { current++; renderAll(); }
});
document.getElementById("flagBtn").addEventListener("click", function () {
  const q = EXAM.questions[current];
  if (!q) return;
  if (flagged.has(q.id)) flagged.delete(q.id); else flagged.add(q.id);
  renderAll();
});
document.getElementById("submitTop").addEventListener("click", askSubmit);
document.getElementById("modalCancel").addEventListener("click", function () {
  document.getElementById("modal").hidden = true;
});
document.getElementById("modalOk").addEventListener("click", submitNow);
document.getElementById("overlayClose").addEventListener("click", function () { ipc("close"); });
document.getElementById("emergencyOk").addEventListener("click", submitEmergency);
document.getElementById("emergencyCancel").addEventListener("click", closeEmergency);
document.getElementById("emergencyPassword").addEventListener("keydown", function (e) {
  if (e.key === "Enter") { e.preventDefault(); submitEmergency(); }
});

document.getElementById("examTitle").textContent = EXAM.title || "Bài kiểm tra";
document.getElementById("who").textContent =
  [META.studentName, META.className ? "Lớp " + META.className : ""].filter(Boolean).join(" • ");
renderPractical();
renderAll();
tickClock();
setInterval(tickClock, 250);
if (EXAM.questions.length === 0) {
  setSaveState("⚠ Chưa nhận được đề — em báo thầy cô nhé");
} else {
  // Gửi ngay bản đầu (bài khôi phục từ prior nếu có) để máy giáo
  // viên biết máy này đã vào bài và có bản lưu dự phòng.
  setTimeout(function () { if (!submitted) sendAnswers(false); }, 300);
}
</script>
</body>
</html>
"##;

// ---------------------------------------------------------------------------
// Windows: cửa sổ toàn màn hình topmost + WebView2 (wry)
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod win {
    use super::{
        build_html, focus_loss_suppressed, handle_ipc, qlpm_overlay_active, sealed_path, state,
        ui_queue, UiCmd,
    };
    use std::cell::Cell;
    use std::cell::RefCell;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};

    type Hwnd = *mut c_void;

    const WM_DESTROY: u32 = 0x0002;
    const WM_CLOSE: u32 = 0x0010;
    const WM_SETFOCUS: u32 = 0x0007;
    const WM_TIMER: u32 = 0x0113;
    const WM_SYSCOMMAND: u32 = 0x0112;
    const WM_DISPLAYCHANGE: u32 = 0x007E;
    const WM_APP: u32 = 0x8000;
    /// Luồng khác báo có lệnh giao diện đang chờ trong hàng đợi.
    const WM_EXAM_CMD: u32 = WM_APP + 41;
    const SC_CLOSE: usize = 0xF060;

    const WS_POPUP: u32 = 0x8000_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    const WS_EX_TOPMOST: u32 = 0x0000_0008;
    /// Không hiện trên taskbar/Alt+Tab.
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
    const SW_SHOW: i32 = 5;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    const SM_CXSCREEN: i32 = 0;
    const SM_CYSCREEN: i32 = 1;
    const SM_XVIRTUALSCREEN: i32 = 76;
    const SM_YVIRTUALSCREEN: i32 = 77;
    const SM_CXVIRTUALSCREEN: i32 = 78;
    const SM_CYVIRTUALSCREEN: i32 = 79;
    const MB_ICONERROR: u32 = 0x0010;
    const MB_SETFOREGROUND: u32 = 0x0001_0000;
    const MB_TOPMOST: u32 = 0x0004_0000;
    const TIMER_ID: usize = 1;
    const EXAM_WINDOW_CLASS: &str = "QLPM_ExamWindowClass";

    /// Cửa sổ làm bài hiện tại (0 nếu chưa mở/đã đóng) để luồng khác
    /// đánh thức luồng giao diện bằng `PostMessageW`.
    static EXAM_HWND: AtomicIsize = AtomicIsize::new(0);
    /// Thế hệ phiên bị buộc đóng (thay phiên mới): `WM_CLOSE` của
    /// cửa sổ thuộc thế hệ này được phép hủy cửa sổ. 0 = không có
    /// (thế hệ phiên bắt đầu từ 1).
    static FORCE_CLOSE_GENERATION: AtomicU64 = AtomicU64::new(0);

    thread_local! {
        static WEBVIEW: RefCell<Option<wry::WebView>> = const { RefCell::new(None) };
        static MY_GENERATION: Cell<u64> = const { Cell::new(0) };
        static ALLOW_CLOSE: Cell<bool> = const { Cell::new(false) };
        static LAST_SIZE: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
        /// Trạng thái miễn vi phạm chuyển cửa sổ đã báo vào JS gần nhất.
        static OVERLAY_SUPPRESS: Cell<bool> = const { Cell::new(false) };
    }

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: *mut c_void,
        h_icon: *mut c_void,
        h_cursor: *mut c_void,
        h_br_background: *mut c_void,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: *mut c_void,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn GetCurrentProcessId() -> u32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassExW(wc: *const WndClassExW) -> u16;
        fn CreateWindowExW(
            ex: u32,
            class: *const u16,
            name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: Hwnd,
            menu: *mut c_void,
            inst: *mut c_void,
            param: *mut c_void,
        ) -> Hwnd;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, wp: usize, lp: isize) -> isize;
        fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
        fn IsIconic(hwnd: Hwnd) -> i32;
        fn UpdateWindow(hwnd: Hwnd) -> i32;
        fn DestroyWindow(hwnd: Hwnd) -> i32;
        fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn PostQuitMessage(code: i32);
        fn PostMessageW(hwnd: Hwnd, msg: u32, wp: usize, lp: isize) -> i32;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
        fn SetWindowPos(
            hwnd: Hwnd,
            insert_after: Hwnd,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
        fn GetSystemMetrics(index: i32) -> i32;
        fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
        fn LoadCursorW(inst: *mut c_void, name: *const u16) -> *mut c_void;
        fn LoadIconW(inst: *mut c_void, name: *const u16) -> *mut c_void;
        fn LoadImageW(
            inst: *mut c_void,
            name: *const u16,
            ty: u32,
            cx: i32,
            cy: i32,
            load: u32,
        ) -> *mut c_void;
        fn SetTimer(hwnd: Hwnd, id: usize, elapse_ms: u32, proc: *mut c_void) -> usize;
        fn KillTimer(hwnd: Hwnd, id: usize) -> i32;
        fn MessageBoxW(hwnd: Hwnd, text: *const u16, caption: *const u16, ty: u32) -> i32;
        fn GetForegroundWindow() -> Hwnd;
        fn GetClassNameW(hwnd: Hwnd, class_name: *mut u16, max_count: i32) -> i32;
        fn GetWindowThreadProcessId(hwnd: Hwnd, process_id: *mut u32) -> u32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn GetStockObject(i: i32) -> *mut c_void;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Tay cầm cửa sổ cho `wry`, cùng cách `win_ui` của máy giáo
    /// viên bọc HWND Win32 thô.
    struct ExamWindowHandle(isize);

    impl wry::raw_window_handle::HasWindowHandle for ExamWindowHandle {
        fn window_handle(
            &self,
        ) -> Result<wry::raw_window_handle::WindowHandle<'_>, wry::raw_window_handle::HandleError>
        {
            let hwnd = std::num::NonZeroIsize::new(self.0)
                .ok_or(wry::raw_window_handle::HandleError::Unavailable)?;
            let handle = wry::raw_window_handle::Win32WindowHandle::new(hwnd);
            // SAFETY: HWND thuộc luồng giao diện này và sống lâu hơn
            // WebView dựng từ nó (WebView bị hủy trước khi luồng kết
            // thúc, cửa sổ chỉ bị hủy trong chính luồng này).
            Ok(unsafe { wry::raw_window_handle::WindowHandle::borrow_raw(handle.into()) })
        }
    }

    /// Đánh thức luồng giao diện để nó tiêu thụ hàng đợi lệnh.
    pub fn poke_ui_thread() {
        let hwnd = EXAM_HWND.load(Ordering::SeqCst);
        if hwnd != 0 {
            unsafe {
                PostMessageW(hwnd as Hwnd, WM_EXAM_CMD, 0, 0);
            }
        }
    }

    /// Mở luồng giao diện cho một phiên mới; phiên cũ còn cửa sổ thì
    /// buộc đóng cửa sổ cũ trước (bài của phiên cũ đã niêm phong).
    pub fn spawn_ui_thread(generation: u64, prev_generation: Option<u64>) {
        if let Some(prev) = prev_generation {
            if prev != generation {
                FORCE_CLOSE_GENERATION.store(prev, Ordering::SeqCst);
                let hwnd = EXAM_HWND.load(Ordering::SeqCst);
                if hwnd != 0 {
                    unsafe {
                        PostMessageW(hwnd as Hwnd, WM_CLOSE, 0, 0);
                    }
                }
            }
        }
        let _ = std::thread::Builder::new()
            .name("qlpm-exam-ui".to_string())
            .spawn(move || run_ui_thread(generation));
    }

    unsafe fn virtual_screen() -> (i32, i32, i32, i32) {
        let (mut x, mut y) = (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
        );
        let (mut w, mut h) = (
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        );
        if w <= 0 || h <= 0 {
            x = 0;
            y = 0;
            w = GetSystemMetrics(SM_CXSCREEN).max(1024);
            h = GetSystemMetrics(SM_CYSCREEN).max(768);
        }
        (x, y, w, h)
    }

    /// Phủ kín mọi màn hình + giữ topmost; đồng bộ kích thước
    /// WebView con khi màn hình đổi. Không giành tiêu điểm (tránh
    /// chống lại hộp thoại mật khẩu khóa màn hình của giáo viên).
    fn practical_enabled() -> bool {
        state()
            .lock()
            .map(|st| st.practical_enabled)
            .unwrap_or(false)
    }

    /// Cửa sổ tiền cảnh có phải lớp phủ chiếu/khóa của chính
    /// QLPM-AI không (lớp cửa sổ + cùng tiến trình agent), để JS
    /// không ghi vi phạm chuyển cửa sổ oan. Cửa sổ làm bài tự nó
    /// là tiền cảnh thì không tính là lớp phủ.
    unsafe fn overlay_suppress_now(hwnd: Hwnd) -> bool {
        let foreground = GetForegroundWindow();
        if foreground.is_null() || foreground == hwnd {
            return false;
        }
        let mut process_id: u32 = 0;
        GetWindowThreadProcessId(foreground, &mut process_id);
        let own_process = process_id != 0 && process_id == GetCurrentProcessId();
        if !own_process {
            // Ứng dụng khác chiếm tiền cảnh: vẫn là chuyển cửa sổ
            // thật, kể cả khi cửa sổ chiếu chế độ cửa sổ đang mở.
            return false;
        }
        let mut buf = [0u16; 128];
        let len = GetClassNameW(foreground, buf.as_mut_ptr(), buf.len() as i32);
        let class_name = if len > 0 {
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        } else {
            None
        };
        focus_loss_suppressed(class_name.as_deref(), own_process, qlpm_overlay_active())
    }

    /// Nhường topmost khi thi thực hành hoặc khi chiếu/khóa màn
    /// hình của QLPM-AI đang bật, tránh hai cửa sổ topmost tranh
    /// nhau mỗi nhịp timer; hết lớp phủ, nhịp timer sau tự giành
    /// lại topmost và đưa cửa sổ làm bài lên trước.
    fn yield_topmost() -> bool {
        practical_enabled() || qlpm_overlay_active()
    }

    fn insert_after() -> Hwnd {
        if yield_topmost() {
            (-2isize) as Hwnd // HWND_NOTOPMOST
        } else {
            (-1isize) as Hwnd // HWND_TOPMOST
        }
    }

    unsafe fn cover_screen(hwnd: Hwnd) {
        // Thi hỗn hợp: học sinh được thu nhỏ/chuyển sang ứng dụng được
        // phép; không kéo cửa sổ lý thuyết lên topmost mỗi nhịp timer.
        if practical_enabled() && IsIconic(hwnd) != 0 {
            return;
        }
        let (x, y, w, h) = virtual_screen();
        SetWindowPos(
            hwnd,
            insert_after(),
            x,
            y,
            w,
            h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        let mut rect = Rect::default();
        if GetClientRect(hwnd, &mut rect) != 0 {
            let size = (rect.right - rect.left, rect.bottom - rect.top);
            if size.0 > 0 && size.1 > 0 && LAST_SIZE.with(|last| last.replace(size)) != size {
                WEBVIEW.with(|slot| {
                    if let Some(webview) = slot.borrow().as_ref() {
                        let _ = webview.set_bounds(wry::Rect {
                            position: wry::dpi::PhysicalPosition::new(0, 0).into(),
                            size: wry::dpi::PhysicalSize::new(size.0, size.1).into(),
                        });
                    }
                });
            }
        }
    }

    unsafe fn bring_front(hwnd: Hwnd) {
        if qlpm_overlay_active() {
            // Chiếu/khóa của giáo viên đang chiếm màn hình: không
            // giành tiêu điểm/topmost lại; hết lớp phủ, timer tự
            // đưa cửa sổ làm bài lên trước (xem WM_TIMER).
            cover_screen(hwnd);
            return;
        }
        SetWindowPos(
            hwnd,
            insert_after(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        WEBVIEW.with(|slot| {
            if let Some(webview) = slot.borrow().as_ref() {
                let _ = webview.focus();
            }
        });
    }

    /// Nhịp timer: đồng bộ miễn-vi-phạm vào JS khi trạng thái lớp
    /// phủ QLPM đổi, phủ màn hình/nhường topmost, và khi lớp phủ
    /// vừa tắt thì đưa cửa sổ làm bài lên trước lại để học sinh
    /// không ở ngoài kiosk mà không bị đếm cảnh báo.
    unsafe fn on_timer(hwnd: Hwnd) {
        let suppress = overlay_suppress_now(hwnd);
        let was_suppress = OVERLAY_SUPPRESS.with(|slot| slot.replace(suppress));
        if suppress != was_suppress {
            WEBVIEW.with(|slot| {
                if let Some(webview) = slot.borrow().as_ref() {
                    let _ = webview.evaluate_script(&format!(
                        "window.__examOverlaySuppress&&window.__examOverlaySuppress({})",
                        u8::from(suppress)
                    ));
                }
            });
            if was_suppress && !suppress && !practical_enabled() {
                bring_front(hwnd);
                return;
            }
        }
        cover_screen(hwnd);
    }

    fn close_allowed() -> bool {
        if ALLOW_CLOSE.with(|allow| allow.get()) {
            return true;
        }
        if FORCE_CLOSE_GENERATION.load(Ordering::SeqCst) == MY_GENERATION.with(|gen| gen.get())
            && MY_GENERATION.with(|gen| gen.get()) != 0
        {
            return true;
        }
        // Bài nộp đã được máy giáo viên xác nhận, hoặc giáo viên đã
        // mở khóa khẩn cấp cục bộ bằng mật khẩu đúng, thì được đóng
        // cửa sổ (Alt+F4/nút đóng) như bấm nút trong giao diện.
        // Niêm phong chỉ xóa ở đường xác nhận nộp, không xóa ở
        // đường mở khóa khẩn cấp.
        state()
            .lock()
            .map(|st| st.submitted_confirmed || st.emergency_unlocked)
            .unwrap_or(false)
    }

    /// Tiêu thụ hàng đợi lệnh của đúng thế hệ phiên này.
    unsafe fn drain_queue(hwnd: Hwnd) {
        let my_generation = MY_GENERATION.with(|gen| gen.get());
        let cmds: Vec<UiCmd> = match ui_queue().lock() {
            Ok(mut queue) => {
                let mut mine = Vec::new();
                let mut rest = std::collections::VecDeque::new();
                while let Some(queued) = queue.pop_front() {
                    if queued.generation == my_generation {
                        mine.push(queued.cmd);
                    } else if queued.generation > my_generation {
                        // Lệnh của phiên mới hơn: giữ lại cho cửa sổ
                        // của phiên đó. Lệnh cũ hơn thì bỏ hẳn.
                        rest.push_back(queued);
                    }
                }
                *queue = rest;
                mine
            }
            Err(_) => Vec::new(),
        };
        for cmd in cmds {
            match cmd {
                UiCmd::Eval(script) => {
                    WEBVIEW.with(|slot| {
                        if let Some(webview) = slot.borrow().as_ref() {
                            let _ = webview.evaluate_script(&script);
                        }
                    });
                }
                UiCmd::BringFront => bring_front(hwnd),
                UiCmd::Minimize => {
                    ShowWindow(hwnd, 6); // SW_MINIMIZE
                }
                UiCmd::Close => {
                    ALLOW_CLOSE.with(|allow| allow.set(true));
                    DestroyWindow(hwnd);
                    return;
                }
            }
        }
    }

    unsafe extern "system" fn exam_proc(hwnd: Hwnd, msg: u32, wp: usize, lp: isize) -> isize {
        match msg {
            WM_EXAM_CMD => {
                drain_queue(hwnd);
                0
            }
            WM_CLOSE => {
                if close_allowed() {
                    DestroyWindow(hwnd);
                } else {
                    // Alt+F4/đóng cửa sổ khi chưa nộp được xác nhận:
                    // chặn và đưa cửa sổ làm bài lên trước.
                    bring_front(hwnd);
                }
                0
            }
            WM_SYSCOMMAND => {
                if wp & 0xFFF0 == SC_CLOSE && !close_allowed() {
                    bring_front(hwnd);
                    0
                } else {
                    DefWindowProcW(hwnd, msg, wp, lp)
                }
            }
            WM_TIMER => {
                if wp == TIMER_ID {
                    on_timer(hwnd);
                }
                0
            }
            WM_DISPLAYCHANGE => {
                cover_screen(hwnd);
                0
            }
            WM_SETFOCUS => {
                WEBVIEW.with(|slot| {
                    if let Some(webview) = slot.borrow().as_ref() {
                        let _ = webview.focus();
                    }
                });
                0
            }
            WM_DESTROY => {
                KillTimer(hwnd, TIMER_ID);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    unsafe fn app_icon(hinst: *mut c_void, small: bool) -> *mut c_void {
        // Biểu tượng QLPM-AI nhúng trong .exe (resource ID 1); thiếu
        // thì dùng biểu tượng mặc định của Windows.
        const IMAGE_ICON: u32 = 1;
        const LR_SHARED: u32 = 0x8000;
        let (cx, cy) = if small {
            (GetSystemMetrics(49), GetSystemMetrics(50))
        } else {
            (GetSystemMetrics(11), GetSystemMetrics(12))
        };
        let icon = LoadImageW(hinst, 1usize as *const u16, IMAGE_ICON, cx, cy, LR_SHARED);
        if !icon.is_null() {
            return icon;
        }
        let icon = LoadIconW(hinst, 1usize as *const u16);
        if !icon.is_null() {
            icon
        } else {
            LoadIconW(null_mut(), 32512usize as *const u16) // IDI_APPLICATION
        }
    }

    unsafe fn error_box(hwnd: Hwnd, text: &str) {
        MessageBoxW(
            hwnd,
            wide(text).as_ptr(),
            wide("QLPM-AI — Bài kiểm tra").as_ptr(),
            MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST,
        );
    }

    fn run_ui_thread(generation: u64) {
        MY_GENERATION.with(|gen| gen.set(generation));
        ALLOW_CLOSE.with(|allow| allow.set(false));
        LAST_SIZE.with(|last| last.set((0, 0)));
        OVERLAY_SUPPRESS.with(|slot| slot.set(false));
        // Chụp HTML từ trạng thái của đúng phiên này; phiên đã bị
        // thay trước khi luồng kịp chạy thì thôi.
        let html = {
            let st = state().lock().unwrap_or_else(|e| e.into_inner());
            if st.generation != generation || !st.active {
                return;
            }
            build_html(&st)
        };
        unsafe {
            let hinst = GetModuleHandleW(null());
            let class_name = wide(EXAM_WINDOW_CLASS);
            let wc = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32,
                style: 0,
                lpfn_wnd_proc: Some(exam_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: hinst,
                h_icon: app_icon(hinst, false),
                h_cursor: LoadCursorW(null_mut(), 32512usize as *const u16),
                h_br_background: GetStockObject(0),
                lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(),
                h_icon_sm: app_icon(hinst, true),
            };
            // Lớp cửa sổ có thể đã đăng ký ở phiên trước trong cùng
            // tiến trình (RegisterClassExW trả 0): vẫn tạo cửa sổ
            // được vì thủ tục cửa sổ không đổi.
            let _ = RegisterClassExW(&wc);
            let (x, y, w, h) = virtual_screen();
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class_name.as_ptr(),
                wide("QLPM-AI — Làm bài kiểm tra").as_ptr(),
                WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN,
                x,
                y,
                w,
                h,
                null_mut(),
                null_mut(),
                hinst,
                null_mut(),
            );
            if hwnd.is_null() {
                error_box(
                    null_mut(),
                    "Em chưa mở được cửa sổ làm bài kiểm tra trên máy này. Em báo thầy cô ngay giúp em nhé.",
                );
                return;
            }
            EXAM_HWND.store(hwnd as isize, Ordering::SeqCst);
            LAST_SIZE.with(|last| last.set((w, h)));

            // Dữ liệu WebView2 để cạnh tệp niêm phong trong
            // %LOCALAPPDATA%\QLPM-AI, không để cạnh .exe.
            let webview_data = sealed_path()
                .parent()
                .map(|dir| dir.join("ExamWebView2"))
                .unwrap_or_else(|| std::env::temp_dir().join("QLPM-AI-ExamWebView2"));
            let _ = std::fs::create_dir_all(&webview_data);
            let mut web_context = wry::WebContext::new(Some(webview_data));
            let webview = wry::WebViewBuilder::new_with_web_context(&mut web_context)
                .with_html(html)
                .with_bounds(wry::Rect {
                    position: wry::dpi::PhysicalPosition::new(0, 0).into(),
                    size: wry::dpi::PhysicalSize::new(w, h).into(),
                })
                .with_clipboard(false)
                .with_devtools(false)
                .with_hotkeys_zoom(false)
                .with_ipc_handler(|request| {
                    handle_ipc(request.body());
                })
                .with_navigation_handler(|url| url == "about:blank")
                .with_new_window_req_handler(|_url, _features| wry::NewWindowResponse::Deny)
                .build_as_child(&ExamWindowHandle(hwnd as isize));
            let webview = match webview {
                Ok(webview) => webview,
                Err(err) => {
                    // Thiếu WebView2 Runtime là trường hợp thường
                    // gặp nhất: báo rõ để thầy cô cài, không mở
                    // trình duyệt thay thế trong giờ kiểm tra.
                    error_box(
                        hwnd,
                        &format!(
                            "Em chưa mở được cửa sổ làm bài kiểm tra ({err}). Máy này có thể chưa có Microsoft Edge WebView2 Runtime. Em báo thầy cô ngay giúp em nhé."
                        ),
                    );
                    EXAM_HWND
                        .compare_exchange(hwnd as isize, 0, Ordering::SeqCst, Ordering::SeqCst)
                        .ok();
                    DestroyWindow(hwnd);
                    return;
                }
            };
            WEBVIEW.with(|slot| *slot.borrow_mut() = Some(webview));
            // 500 ms: đủ nhanh để báo lớp phủ QLPM vào JS trong
            // khoảng chờ phân loại mất tiêu điểm 1,5 giây.
            SetTimer(hwnd, TIMER_ID, 500, null_mut());
            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);
            bring_front(hwnd);
            // Lệnh điều khiển đến trước khi cửa sổ sẵn sàng.
            PostMessageW(hwnd, WM_EXAM_CMD, 0, 0);

            let mut msg = Msg::default();
            loop {
                let rc = GetMessageW(&mut msg, null_mut(), 0, 0);
                if rc <= 0 {
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            WEBVIEW.with(|slot| *slot.borrow_mut() = None);
            EXAM_HWND
                .compare_exchange(hwnd as isize, 0, Ordering::SeqCst, Ordering::SeqCst)
                .ok();
            drop(web_context);
        }
        // Cửa sổ đóng bất ngờ khi phiên vẫn đang mở (không phải lệnh
        // đóng/thay phiên): hạ trạng thái để `is_exam_active` không
        // báo sai; niêm phong vẫn giữ để gửi lại.
        if let Ok(mut st) = state().lock() {
            if st.generation == generation && st.active {
                st.active = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(windows))]
    use std::sync::Mutex as StdMutex;
    #[cfg(not(windows))]
    use std::time::{Duration, Instant as StdInstant};

    #[test]
    fn escape_answer_text_matches_wire_format() {
        assert_eq!(
            escape_answer_text("a\tb\nc\\d\re"),
            "a\\tb\\nc\\\\d e".replace(' ', "")
        );
        assert_eq!(escape_answer_text(""), "");
        assert_eq!(escape_answer_text("tiếng Việt"), "tiếng Việt");
    }

    #[test]
    fn js_string_is_safe_inside_script_tag() {
        let out = js_string("</script><b>\"x\"</b>\n\u{2028}");
        assert!(!out.contains("</script>"));
        assert!(out.starts_with('"') && out.ends_with('"'));
        assert!(out.contains("\\u003c/script\\u003e"));
    }

    #[test]
    fn sealed_file_roundtrip_and_tamper_detection() {
        let dir = std::env::temp_dir().join(format!("qlpm-exam-test-{}", std::process::id()));
        let path = dir.join("exam_sealed.txt");
        let answers = "q1\tA\t\nq2\tq2a:D,q2b:S\t\nq3\t\tdòng 1\\ndòng 2";
        assert!(write_sealed_file(&path, "session-1", answers, true, 3));
        assert_eq!(
            read_sealed_file(&path),
            Some(("session-1".to_string(), answers.to_string(), true, 3))
        );
        // Sửa một ký tự ciphertext: AEAD phải từ chối.
        let content = std::fs::read_to_string(&path).unwrap();
        let mut lines: Vec<String> = content.lines().map(str::to_string).collect();
        let first = lines[3].chars().next().unwrap();
        lines[3].replace_range(..1, if first == '0' { "1" } else { "0" });
        std::fs::write(&path, lines.join("\n")).unwrap();
        assert_eq!(read_sealed_file(&path), None);
        // Tệp không tồn tại / rác: None, không panic.
        assert_eq!(read_sealed_file(&dir.join("khong-co.txt")), None);
        std::fs::write(&path, "rác\n").unwrap();
        assert_eq!(read_sealed_file(&path), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_html_embeds_meta_and_escaped_payload() {
        let mut st = ExamState {
            session_id: "s1".to_string(),
            student_name: "Nguyễn Văn A".to_string(),
            class_name: "7A9".to_string(),
            remaining_secs: 900,
            show_score: true,
            payload_json: "{\"title\":\"</script>\"}".to_string(),
            ..ExamState::default()
        };
        st.remaining_at = Some(Instant::now());
        let html = build_html(&st);
        assert!(!html.contains("__EXAM_META_JSON__"));
        assert!(!html.contains("__EXAM_PAYLOAD_JSON__"));
        assert!(html.contains("Nguyễn Văn A"));
        assert!(html.contains("\\u003c/script\\u003e"));
        // Chỉ còn thẻ đóng script thật của trang.
        assert_eq!(html.matches("</script>").count(), 1);
        // Hộp xác nhận Nộp nhắc lưu file và đóng ứng dụng văn phòng.
        // Ghép nối phải có ô chọn cột phải; chỉ một nút Nộp bài.
        assert!(
            html.contains("data-match="),
            "thiếu giao diện chọn ghép nối"
        );
        assert!(html.contains("chọn mục ghép đúng"));
        assert_eq!(html.matches("id=\"submitTop\"").count(), 1);
        assert!(!html.contains("submitSide"));
        assert!(
            html.contains("lưu file bài làm và đóng Word/Excel/PowerPoint/LibreOffice"),
            "thiếu nhắc lưu/đóng ứng dụng trong hộp xác nhận nộp"
        );
        // Mở khóa khẩn cấp cục bộ + miễn vi phạm khi QLPM chiếu/khóa.
        assert!(html.contains("id=\"emergencyPassword\""));
        assert!(html.contains("Ctrl+Alt+Shift+U"));
        assert!(html.contains("__examOverlaySuppress"));
        assert!(html.contains("__examEmergencyResult"));
    }

    #[test]
    fn focus_loss_classification_suppresses_only_qlpm_overlay() {
        // Cửa sổ chiếu/khóa (và hộp mật khẩu của chúng) của QLPM-AI.
        for class in QLPM_OVERLAY_WINDOW_CLASSES {
            assert!(is_qlpm_overlay_window_class(class));
            assert!(focus_loss_suppressed(Some(class), true, true));
        }
        // Đang chiếu/khóa và tiền cảnh là cửa sổ con cùng tiến trình.
        assert!(focus_loss_suppressed(Some("Edit"), true, true));
        // Ứng dụng khác chiếm tiền cảnh: vẫn tính, dù đang chiếu.
        assert!(!focus_loss_suppressed(
            Some("Chrome_WidgetWin_1"),
            false,
            true
        ));
        assert!(!focus_loss_suppressed(None, false, true));
        // Panel chat của bong bóng: mở giữa giờ thi không tính vi
        // phạm, kể cả khi không chiếu/khóa.
        assert!(is_qlpm_overlay_window_class("QLPM_PanelClass"));
        assert!(focus_loss_suppressed(Some("QLPM_PanelClass"), true, false));
        // Không chiếu/khóa: cửa sổ lạ cùng tiến trình không được miễn.
        assert!(!focus_loss_suppressed(
            Some("QLPM_BubbleClass"),
            true,
            false
        ));
        assert!(!is_qlpm_overlay_window_class("QLPM_ExamWindowClass"));
    }

    /// Toàn bộ vòng đời phiên không giao diện trong một test duy nhất
    /// (trạng thái là toàn cục của tiến trình).
    #[cfg(not(windows))]
    #[test]
    fn session_lifecycle_without_ui() {
        let _guard = test_state_guard();
        let dir = std::env::temp_dir().join(format!("qlpm-exam-life-{}", std::process::id()));
        let sealed = dir.join("exam_sealed.txt");
        std::env::set_var("QLPM_EXAM_SEALED_PATH", &sealed);
        clear_sealed();
        assert!(!is_exam_active());
        assert_eq!(pending_sealed(), None);

        let sent: Arc<StdMutex<Vec<(String, bool, u32)>>> = Arc::new(StdMutex::new(Vec::new()));
        let recorder = Arc::clone(&sent);
        let send: SendFn = Arc::new(move |answers, submitted, focus| {
            recorder.lock().unwrap().push((answers, submitted, focus));
        });
        let violations: Arc<StdMutex<Vec<(u8, String)>>> = Arc::new(StdMutex::new(Vec::new()));
        let vrec = Arc::clone(&violations);
        let violation_send: ViolationFn = Arc::new(move |kind, detail| {
            vrec.lock().unwrap().push((kind, detail));
        });
        let wait_sent = |count: usize| {
            let deadline = StdInstant::now() + Duration::from_secs(5);
            while StdInstant::now() < deadline {
                if sent.lock().unwrap().len() >= count {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            panic!("chờ {count} lần gửi quá lâu: {:?}", sent.lock().unwrap());
        };

        start_exam(
            "session-1".to_string(),
            "Nguyễn Văn A".to_string(),
            "7A9".to_string(),
            600,
            true,
            "{\"exam_id\":\"e1\",\"title\":\"Kiểm tra\",\"questions\":[],\"prior\":[]}".to_string(),
            Arc::clone(&send),
            Arc::clone(&violation_send),
        );
        assert!(is_exam_active());
        assert_eq!(
            pending_sealed(),
            Some(("session-1".to_string(), String::new(), false, 0))
        );

        // Tự lưu từ giao diện: niêm phong trước, gửi sau.
        handle_ipc("answers\t0\t2\nq1\tA\t\nq2\t\tbài làm");
        wait_sent(1);
        assert_eq!(
            sent.lock().unwrap()[0],
            ("q1\tA\t\nq2\t\tbài làm".to_string(), false, 2)
        );
        assert_eq!(
            pending_sealed(),
            Some((
                "session-1".to_string(),
                "q1\tA\t\nq2\t\tbài làm".to_string(),
                false,
                2
            ))
        );

        // Vi phạm chi tiết chuyển ngay qua callback riêng.
        handle_ipc("violation\t3\tSao chép nội dung");
        assert_eq!(
            violations.lock().unwrap().clone(),
            vec![(3, "Sao chép nội dung".to_string())]
        );
        let (active, sid, imgs, _bytes, _wv) = probe_info();
        assert!(active && sid == "session-1" && imgs == 0);

        // Cảnh báo chuyển cửa sổ tăng: gửi lại kèm số mới; số cũ bị bỏ.
        handle_ipc("focus\t3");
        wait_sent(2);
        assert_eq!(sent.lock().unwrap()[1].2, 3);
        handle_ipc("focus\t2");
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(sent.lock().unwrap().len(), 2);

        receipt(1, false, String::new());
        control_exam(ACTION_PAUSE, 0, "Tạm dừng".to_string());
        control_exam(ACTION_RESUME, 540, String::new());
        control_exam(ACTION_SYNC_TIME, 530, String::new());
        control_exam(ACTION_MESSAGE, 0, "Còn 9 phút".to_string());
        control_exam(99, 0, "Lệnh lạ thành thông báo".to_string());
        assert!(is_exam_active());

        // Thu bài ngay khi không có giao diện: gửi bản gần nhất.
        control_exam(ACTION_FORCE_SUBMIT, 0, String::new());
        wait_sent(3);
        assert!(sent.lock().unwrap()[2].1);
        assert_eq!(pending_sealed().map(|s| s.2), Some(true));

        // Xác nhận nộp rồi đóng: niêm phong tự xóa.
        receipt(2, true, "8,5 điểm".to_string());
        control_exam(ACTION_CLOSE, 0, String::new());
        assert!(!is_exam_active());
        assert_eq!(pending_sealed(), None);

        // Đóng khi chưa xác nhận: giữ niêm phong để gửi lại.
        start_exam(
            "session-2".to_string(),
            "Trần Thị B".to_string(),
            "7A9".to_string(),
            300,
            false,
            "{}".to_string(),
            Arc::clone(&send),
            Arc::clone(&violation_send),
        );
        handle_ipc("answers\t1\t0\nq1\tB\t");
        wait_sent(4);
        control_exam(ACTION_CLOSE, 0, String::new());
        assert!(!is_exam_active());
        assert_eq!(
            pending_sealed(),
            Some(("session-2".to_string(), "q1\tB\t".to_string(), true, 0))
        );
        clear_sealed();
        assert_eq!(pending_sealed(), None);

        // Mở khóa khẩn cấp cục bộ: sai/bị chặn/chưa cấu hình thì
        // không thoát; đúng thì niêm phong bài rồi mới thoát, bài
        // vẫn còn để gửi lại khi nối lại được.
        use crate::screen_lock::{EmergencyVerify, ScreenLockController};
        let hash = qlpm_common::password::hash_password("GV_Unlock#1").unwrap();
        start_exam(
            "session-3".to_string(),
            "Lê Văn C".to_string(),
            "7A9".to_string(),
            300,
            false,
            "{}".to_string(),
            Arc::clone(&send),
            Arc::clone(&violation_send),
        );
        handle_ipc("answers\t0\t1\nq1\tC\t");
        wait_sent(5);
        let ctrl = ScreenLockController::new(hash.clone(), false);
        match attempt_exam_emergency_unlock_with("sai-mat-khau", |pwd| {
            ctrl.verify_emergency_password_for(pwd, "kiosk thi")
        }) {
            ExamEmergencyOutcome::Wrong { wait } => {
                assert!(wait >= Duration::from_secs(1))
            }
            other => panic!("sai mật khẩu phải là Wrong, nhận {other:?}"),
        }
        assert!(is_exam_active(), "sai mật khẩu không được thoát kiosk");
        // Đúng mật khẩu nhưng đang trong thời gian chờ throttle.
        match attempt_exam_emergency_unlock_with("GV_Unlock#1", |pwd| {
            ctrl.verify_emergency_password_for(pwd, "kiosk thi")
        }) {
            ExamEmergencyOutcome::Throttled { wait } => assert!(wait > Duration::ZERO),
            other => panic!("thử trong lúc chờ phải là Throttled, nhận {other:?}"),
        }
        assert!(is_exam_active());
        assert_eq!(
            attempt_exam_emergency_unlock_with("bat-ky", |_| {
                EmergencyVerify::NoPasswordConfigured
            }),
            ExamEmergencyOutcome::NoPasswordConfigured
        );
        assert!(is_exam_active());
        // Controller mới chưa bị throttle (tương đương đã chờ hết):
        // đúng mật khẩu thì thoát và bài được niêm phong nguyên vẹn.
        let ctrl = ScreenLockController::new(hash, false);
        // Thế hệ phiên tăng toàn cục qua các test dùng chung trạng
        // thái (kể cả phòng chờ), không chốt cứng một con số.
        assert!(matches!(
            attempt_exam_emergency_unlock_with("GV_Unlock#1", |pwd| {
                ctrl.verify_emergency_password_for(pwd, "kiosk thi")
            }),
            ExamEmergencyOutcome::Unlocked { .. }
        ));
        assert!(!is_exam_active());
        assert_eq!(
            pending_sealed(),
            Some(("session-3".to_string(), "q1\tC\t".to_string(), false, 1)),
            "mở khóa khẩn cấp không được mất/xóa bài đã niêm phong"
        );
        wait_sent(6);
        assert_eq!(
            sent.lock().unwrap()[5],
            ("q1\tC\t".to_string(), false, 1),
            "bản bài mới nhất được gửi đi khi thoát khẩn cấp"
        );
        // Không còn phiên: không kiểm chứng nữa (không đốt throttle).
        assert_eq!(
            attempt_exam_emergency_unlock_with("GV_Unlock#1", |_| {
                panic!("không được kiểm chứng khi không có phiên thi")
            }),
            ExamEmergencyOutcome::NotActive
        );
        clear_sealed();
        assert_eq!(pending_sealed(), None);

        std::env::remove_var("QLPM_EXAM_SEALED_PATH");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lobby_lifecycle_claim_confirm_and_start_transition() {
        let _guard = test_state_guard();
        assert!(!is_exam_active() && !is_lobby_active());
        let claims: Arc<StdMutex<Vec<String>>> = Arc::new(StdMutex::new(Vec::new()));
        let recorder = Arc::clone(&claims);
        let claim_send: LobbyClaimFn = Arc::new(move |student_id| {
            recorder.lock().unwrap().push(student_id);
        });
        let payload = "{\"session_id\":\"lobby-1\",\"title\":\"Kiểm tra\",\"class_name\":\"7A9\",\"duration_mins\":15,\"machine_id\":\"MAY02\",\"machine_number\":\"2\",\"suggested_student_id\":\"HS02\",\"confirmed\":null,\"assigned\":null,\"present_count\":2,\"confirmed_count\":0,\"students\":[{\"student_id\":\"HS02\",\"name\":\"Trần Thị B\",\"attendance_status\":\"present\",\"status\":\"unclaimed\",\"selectable\":true,\"taken_machine_number\":\"\",\"mine\":false},{\"student_id\":\"HS03\",\"name\":\"Vắng Mặt\",\"attendance_status\":\"absent\",\"status\":\"absent\",\"selectable\":false,\"taken_machine_number\":\"\",\"mine\":false}]}";
        lobby_exam(
            qlpm_common::wire::EXAM_LOBBY_OPEN,
            "lobby-1".to_string(),
            payload.to_string(),
            String::new(),
            Arc::clone(&claim_send),
        );
        assert!(is_exam_active() && is_lobby_active());
        // HTML phòng chờ: chọn tên, gợi ý điểm danh, vắng không chọn
        // được, xác nhận họ tên/lớp/số máy, chờ bắt đầu.
        let html = {
            let st = state().lock().unwrap_or_else(|e| e.into_inner());
            build_html(&st)
        };
        for needle in [
            "Phòng chờ ca kiểm tra",
            "Gợi ý từ điểm danh đầu tiết",
            "Vắng — không chọn được",
            "Xác nhận danh tính",
            "Máy số ",
            "lobby-claim",
            "__lobbyUpdate",
        ] {
            assert!(html.contains(needle), "thiếu {needle}");
        }
        // Học sinh bấm xác nhận: mã học sinh gửi về máy giáo viên.
        handle_ipc("lobby-claim\tHS02");
        let deadline = StdInstant::now() + Duration::from_secs(5);
        while claims.lock().unwrap().is_empty() && StdInstant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(claims.lock().unwrap().clone(), vec!["HS02".to_string()]);
        // Máy giáo viên xác nhận: payload mang danh tính đã khóa.
        let confirmed_payload = payload.replace(
            "\"confirmed\":null",
            "\"confirmed\":{\"student_id\":\"HS02\",\"name\":\"Trần Thị B\"}",
        );
        lobby_exam(
            qlpm_common::wire::EXAM_LOBBY_CONFIRMED,
            "lobby-1".to_string(),
            confirmed_payload,
            "Đã xác nhận".to_string(),
            Arc::clone(&claim_send),
        );
        assert!(is_lobby_active());
        // Bắt đầu đồng loạt: ExamStart cùng ca thay màn chờ bằng bài thi.
        let send: SendFn = Arc::new(|_, _, _| {});
        let violation_send: ViolationFn = Arc::new(|_, _| {});
        start_exam(
            "lobby-1".to_string(),
            "Trần Thị B".to_string(),
            "7A9".to_string(),
            900,
            false,
            "{\"exam_id\":\"e1\",\"questions\":[]}".to_string(),
            send,
            violation_send,
        );
        assert!(is_exam_active() && !is_lobby_active());
        // Gói phòng chờ đến muộn không đè màn làm bài.
        lobby_exam(
            qlpm_common::wire::EXAM_LOBBY_OPEN,
            "lobby-1".to_string(),
            payload.to_string(),
            String::new(),
            Arc::clone(&claim_send),
        );
        assert!(is_exam_active() && !is_lobby_active());
        control_exam(ACTION_CLOSE, 0, String::new());
        assert!(!is_exam_active());
        // Đóng phòng chờ theo lệnh giáo viên.
        lobby_exam(
            qlpm_common::wire::EXAM_LOBBY_OPEN,
            "lobby-2".to_string(),
            payload.to_string(),
            String::new(),
            Arc::clone(&claim_send),
        );
        assert!(is_lobby_active());
        lobby_exam(
            qlpm_common::wire::EXAM_LOBBY_CLOSE,
            "lobby-2".to_string(),
            String::new(),
            String::new(),
            claim_send,
        );
        assert!(!is_exam_active() && !is_lobby_active());
    }
}
