//! Giao diện lớp học native Win32 trên máy học sinh (không PowerShell):
//!
//! 1. **Điểm danh bắt buộc**: cửa sổ topmost, không nút đóng/thu nhỏ/phóng to
//!    (không `WS_SYSMENU`), `WM_CLOSE`/`SC_CLOSE` (Alt+F4) bị chặn, timer đưa
//!    lên trước mỗi giây. Bắt buộc họ tên + lớp; cửa sổ chỉ đóng sau khi
//!    callback gửi `StudentCheckIn` qua writer thành công. Giáo viên đóng từ
//!    xa bằng `CancelCheckIn`. Yêu cầu lại khi đang mở chỉ cập nhật prompt và
//!    đưa lên trước (giữ nguyên nội dung học sinh đang gõ). Chạy trên luồng UI
//!    riêng nên không chặn command loop của phiên mạng.
//! 2. **Bong bóng giao tiếp**: nhỏ ở giữa mép trên màn hình, topmost, kéo dời
//!    được, nền trong suốt (chỉ số máy và hình bàn tay hiện rõ, không che nội
//!    dung bài học; vùng bấm vẫn giữ nguyên kích thước cho dễ bấm). Chỉ hiển
//!    thị **số máy** do giáo viên đặt và **hình bàn tay** (bấm để giơ tay,
//!    bấm lại để hạ tay, gửi `StudentEvent` kind 1/5; đang giơ thì bàn tay
//!    xanh lá đậm, chưa giơ thì nhạt). Giáo viên tiếp nhận (hand-clear) thì
//!    bàn tay hạ xuống lặng lẽ, không mở panel "đã ghi nhận" trên máy học sinh. Mặc định không nhắn tin tự
//!    do: chỉ khi giáo viên mở `chat_enabled` cho máy/nhóm/phòng, bong bóng
//!    mới có nút Nhắn tin mở panel ô chat; giáo viên đóng là khóa nhắn tin
//!    ngay (agent từ chối `StudentEvent` tin nhắn khi `chat_enabled=false`).
//!    Giơ tay luôn dùng được. `locked=true` thì học sinh không thu gọn/tắt hẳn
//!    được; không locked thì thu gọn thành tab nhỏ ở mép (nút Thu gọn trong
//!    panel hoặc nhấp đúp vào số máy). Chỉ giáo viên tắt hẳn bằng
//!    `SetBubble{enabled=false}`.
//! 3. **ShowMessage**: hiện panel trả lời của giáo viên gần bong bóng (hoặc ở
//!    giữa mép trên nếu bong bóng đang tắt), topmost, không chặn agent; học
//!    sinh trả lời ngay trong panel.
//!
//! Khi phiên mạng kết thúc, callback bị gỡ và các cửa sổ được ẩn để học sinh
//! không bị kẹt với cửa sổ điểm danh không gửi được; giáo viên kết nối lại sẽ
//! gửi yêu cầu mới. Logic trạng thái/kiểm tra là thuần, test được mọi nền tảng.

use qlpm_common::wire::{
    MAX_MACHINE_NUMBER_CHARS, MAX_SHOW_MESSAGE_TEXT_CHARS, MAX_SHOW_MESSAGE_TITLE_CHARS,
    MAX_STUDENT_EVENT_TEXT_CHARS, STUDENT_EVENT_CLEAR, STUDENT_EVENT_DONE, STUDENT_EVENT_MESSAGE,
    STUDENT_EVENT_NEED_HELP, STUDENT_EVENT_RAISE_HAND,
};
use std::sync::{Arc, Mutex, OnceLock};

/// Gửi StudentCheckIn qua writer của phiên hiện tại; Ok = đã vào hàng đợi ghi.
pub type SubmitCheckIn = Arc<dyn Fn(String, String) -> Result<(), String> + Send + Sync>;
/// Gửi StudentEvent{kind, text} qua writer của phiên hiện tại.
pub type EventSender = Arc<dyn Fn(u8, String) -> Result<(), String> + Send + Sync>;

pub const DEFAULT_MACHINE_NUMBER: &str = "MÁY ?";
pub const DEFAULT_CHECKIN_PROMPT: &str = "Vui lòng nhập Họ và tên + Lớp của em:";

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Kiểm tra họ tên + lớp điểm danh: cả hai bắt buộc, không ký tự điều khiển.
pub fn validate_checkin_input(
    student_name: &str,
    class_name: &str,
) -> Result<(String, String), String> {
    let name = student_name.trim();
    let class = class_name.trim();
    if name.is_empty() {
        return Err("Em chưa nhập Họ và tên.".to_string());
    }
    // Tên tối thiểu hợp lệ: ít nhất 2 từ (họ + tên) hoặc >= 3 ký tự chữ,
    // và phải có chữ thật (không nhận "A", "An", "12 34").
    let word_count = name.split_whitespace().count();
    let alpha_count = name.chars().filter(|c| c.is_alphabetic()).count();
    if alpha_count < 2 || (word_count < 2 && alpha_count < 3) {
        return Err("Em nhập đầy đủ Họ và tên nhé (ví dụ: Nguyễn Minh Anh).".to_string());
    }
    if class.is_empty() {
        return Err("Em chưa nhập Lớp.".to_string());
    }
    if name.chars().count() > 80 {
        return Err("Họ và tên quá dài (tối đa 80 ký tự).".to_string());
    }
    if class.chars().count() > 20 {
        return Err("Tên lớp quá dài (tối đa 20 ký tự).".to_string());
    }
    if name.chars().any(|c| c.is_control()) || class.chars().any(|c| c.is_control()) {
        return Err("Họ tên/Lớp chứa ký tự không hợp lệ.".to_string());
    }
    Ok((name.to_string(), class.to_string()))
}

/// Kiểm tra StudentEvent trước khi gửi: kind 1..=5, tin nhắn (kind 4) bắt
/// buộc có nội dung, mọi text tối đa 500 ký tự.
pub fn validate_student_event(kind: u8, text: &str) -> Result<(u8, String), String> {
    if !(STUDENT_EVENT_RAISE_HAND..=STUDENT_EVENT_CLEAR).contains(&kind) {
        return Err(format!("StudentEvent.kind không hợp lệ: {kind}"));
    }
    let text = text.trim();
    if kind == STUDENT_EVENT_MESSAGE && text.is_empty() {
        return Err("Em chưa nhập nội dung tin nhắn.".to_string());
    }
    if text.chars().count() > MAX_STUDENT_EVENT_TEXT_CHARS {
        return Err(format!(
            "Tin nhắn quá dài (tối đa {MAX_STUDENT_EVENT_TEXT_CHARS} ký tự)."
        ));
    }
    if text.chars().any(|c| c.is_control() && c != '\n') {
        return Err("Tin nhắn chứa ký tự không hợp lệ.".to_string());
    }
    // Xóa trạng thái không mang nội dung.
    let text = if kind == STUDENT_EVENT_CLEAR {
        String::new()
    } else {
        text.to_string()
    };
    Ok((kind, text))
}

pub fn student_event_label(kind: u8) -> &'static str {
    match kind {
        STUDENT_EVENT_RAISE_HAND => "Giơ tay",
        STUDENT_EVENT_DONE => "Đã xong",
        STUDENT_EVENT_NEED_HELP => "Cần hỗ trợ",
        STUDENT_EVENT_MESSAGE => "Tin nhắn",
        STUDENT_EVENT_CLEAR => "Xóa trạng thái",
        _ => "Trạng thái",
    }
}

/// Xác nhận tiếp nhận giơ tay mà máy giáo viên gửi kèm hand-clear
/// (ShowMessage với tiêu đề/nội dung cố định phía teacher-core).
/// Nhận diện theo cả tiêu đề lẫn nội dung để một tin nhắn thường của
/// giáo viên tình cờ chứa vài chữ giống nhau không bị nuốt mất: phải
/// khớp tiêu đề xác nhận, hoặc nội dung xác nhận nguyên văn.
pub fn is_hand_ack_message(title: &str, text: &str) -> bool {
    let title = title.trim();
    let text = text.trim();
    title == "Giáo viên đã ghi nhận"
        || text == "Thầy/cô đã ghi nhận yêu cầu của em."
        || (title.contains("đã ghi nhận") && text.contains("đã ghi nhận yêu cầu"))
}

/// Trạng thái thuần của giao diện lớp học (máy trạng thái test được).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassroomState {
    pub checkin_open: bool,
    pub checkin_prompt: String,
    /// Lần mở mới (xóa ô nhập); yêu cầu lại khi đang mở thì giữ nội dung đang gõ.
    pub checkin_fresh: bool,
    pub bubble_enabled: bool,
    pub bubble_locked: bool,
    pub machine_number: String,
    /// Giáo viên mở nhắn tin cho máy này; mặc định đóng.
    pub chat_enabled: bool,
    pub hand_raised: bool,
    pub bubble_collapsed: bool,
    pub panel_open: bool,
    pub panel_bring_front: bool,
    pub teacher_title: String,
    pub teacher_text: String,
    pub message_from_teacher: bool,
    pub feedback: String,
}

impl Default for ClassroomState {
    fn default() -> Self {
        Self {
            checkin_open: false,
            checkin_prompt: DEFAULT_CHECKIN_PROMPT.to_string(),
            checkin_fresh: false,
            bubble_enabled: false,
            bubble_locked: false,
            machine_number: DEFAULT_MACHINE_NUMBER.to_string(),
            chat_enabled: false,
            hand_raised: false,
            bubble_collapsed: false,
            panel_open: false,
            panel_bring_front: false,
            teacher_title: String::new(),
            teacher_text: String::new(),
            message_from_teacher: false,
            feedback: String::new(),
        }
    }
}

impl ClassroomState {
    /// Trả về true nếu cửa sổ đã mở sẵn (chỉ cập nhật prompt + đưa lên trước).
    pub fn request_checkin(&mut self, prompt: &str) -> bool {
        let refreshed = self.checkin_open;
        self.checkin_open = true;
        self.checkin_fresh = !refreshed;
        let prompt = prompt.trim();
        self.checkin_prompt = if prompt.is_empty() {
            DEFAULT_CHECKIN_PROMPT.to_string()
        } else {
            truncate_chars(prompt, 300)
        };
        refreshed
    }

    /// Trả về true nếu có cửa sổ đang mở để đóng.
    pub fn cancel_checkin(&mut self) -> bool {
        let was_open = self.checkin_open;
        self.checkin_open = false;
        self.checkin_fresh = false;
        was_open
    }

    pub fn complete_checkin(&mut self) {
        self.checkin_open = false;
        self.checkin_fresh = false;
    }

    pub fn set_bubble(
        &mut self,
        enabled: bool,
        locked: bool,
        machine_number: &str,
        chat_enabled: bool,
    ) {
        if enabled && !self.bubble_enabled {
            // Giáo viên bật lại: hiện đầy đủ, không kẹt ở dạng thu gọn cũ.
            self.bubble_collapsed = false;
        }
        self.bubble_enabled = enabled;
        self.bubble_locked = locked;
        let number = truncate_chars(machine_number, MAX_MACHINE_NUMBER_CHARS);
        self.machine_number = if number.is_empty() {
            DEFAULT_MACHINE_NUMBER.to_string()
        } else {
            number
        };
        self.chat_enabled = chat_enabled;
        if !chat_enabled && !self.message_from_teacher {
            // Giáo viên đóng giao tiếp: khóa nhắn tin ngay, đóng panel chat.
            // Panel thông báo của giáo viên (ShowMessage) vẫn hiện nhưng ô
            // nhắn bị vô hiệu (xem apply_sync + ensure_can_send_event).
            self.panel_open = false;
        }
        if !enabled {
            self.panel_open = false;
            self.message_from_teacher = false;
            self.chat_enabled = false;
        }
    }

    /// Agent có được gửi StudentEvent này không: tin nhắn (kind 4) chỉ khi
    /// giáo viên đã mở chat; giơ tay/hạ tay và các trạng thái khác luôn được.
    pub fn ensure_can_send_event(&self, kind: u8) -> Result<(), String> {
        if kind == STUDENT_EVENT_MESSAGE && !self.chat_enabled {
            return Err(
                "Giáo viên chưa mở nhắn tin cho máy này, chưa gửi được tin nhắn.".to_string(),
            );
        }
        Ok(())
    }

    /// Kind sẽ gửi khi bấm nút Giơ tay/Hạ tay tiếp theo.
    pub fn next_hand_event_kind(&self) -> u8 {
        if self.hand_raised {
            STUDENT_EVENT_CLEAR
        } else {
            STUDENT_EVENT_RAISE_HAND
        }
    }

    /// Ghi nhận đã gửi thành công sự kiện giơ/hạ tay (chỉ gọi sau khi gửi Ok).
    pub fn mark_hand_event_sent(&mut self, kind: u8) {
        match kind {
            STUDENT_EVENT_RAISE_HAND => self.hand_raised = true,
            STUDENT_EVENT_CLEAR => self.hand_raised = false,
            _ => {}
        }
    }

    /// Hiện thông báo giáo viên. Trả về true nếu đây là xác nhận tiếp
    /// nhận giơ tay (hand-clear): khi đó chỉ hạ tay lặng lẽ, KHÔNG mở
    /// panel trao đổi — học sinh đang làm bài không bị hộp thoại
    /// "Giáo viên đã ghi nhận" che màn hình/giành focus.
    pub fn show_message(&mut self, title: &str, text: &str) -> bool {
        if is_hand_ack_message(title, text) {
            self.hand_raised = false;
            self.feedback.clear();
            self.panel_bring_front = false;
            return true;
        }
        let title = truncate_chars(title, MAX_SHOW_MESSAGE_TITLE_CHARS);
        self.teacher_title = if title.is_empty() {
            "Thông báo từ giáo viên".to_string()
        } else {
            title
        };
        self.teacher_text = truncate_chars(text, MAX_SHOW_MESSAGE_TEXT_CHARS);
        self.message_from_teacher = true;
        self.panel_open = true;
        self.panel_bring_front = true;
        self.feedback.clear();
        false
    }

    /// Bấm bong bóng: mở/đóng panel. Trả về trạng thái panel sau khi bấm.
    pub fn toggle_panel(&mut self) -> bool {
        if !self.chat_enabled && !self.panel_open {
            return false;
        }
        self.panel_open = !self.panel_open;
        if self.panel_open {
            self.panel_bring_front = true;
            self.message_from_teacher = false;
        }
        self.panel_open
    }

    pub fn close_panel(&mut self) {
        self.panel_open = false;
        self.message_from_teacher = false;
    }

    /// Thu gọn bong bóng thành tab nhỏ. Bị khóa (locked) thì từ chối.
    pub fn collapse_bubble(&mut self) -> Result<(), String> {
        if self.bubble_locked {
            return Err("Bong bóng đang bị giáo viên khóa, em không thu gọn/tắt được.".to_string());
        }
        self.bubble_collapsed = true;
        self.panel_open = false;
        Ok(())
    }

    pub fn expand_bubble(&mut self) {
        self.bubble_collapsed = false;
    }

    /// Phiên mạng kết thúc: ẩn mọi cửa sổ để học sinh không bị kẹt.
    pub fn reset_for_disconnect(&mut self) {
        self.checkin_open = false;
        self.checkin_fresh = false;
        self.bubble_enabled = false;
        self.chat_enabled = false;
        self.hand_raised = false;
        self.panel_open = false;
        self.message_from_teacher = false;
    }
}

/// Chuyển trạng thái khóa màn hình mà giao diện lớp học quan sát được.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenLockTransition {
    None,
    JustLocked,
    JustUnlocked,
}

/// Theo dõi khóa/mở để khôi phục topmost/focus đúng một lần khi mở
/// khóa, thay vì cướp focus mỗi vòng timer.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ScreenLockTracker {
    locked: bool,
}

impl ScreenLockTracker {
    pub fn observe(&mut self, locked: bool) -> ScreenLockTransition {
        let transition = match (self.locked, locked) {
            (false, true) => ScreenLockTransition::JustLocked,
            (true, false) => ScreenLockTransition::JustUnlocked,
            _ => ScreenLockTransition::None,
        };
        self.locked = locked;
        transition
    }
}

/// Cổng khôi phục sau mở khóa dùng CHUNG cho mọi nơi quan sát
/// (apply_sync, timer điểm danh, timer bong bóng/panel). Trước đây
/// mỗi nơi có một [`ScreenLockTracker`] riêng nên cả ba cùng thấy
/// `JustUnlocked` và cùng `SetForegroundWindow`/`SetFocus` sau mở
/// khóa — focus giật hai lần. Nay một tracker duy nhất ghi nhận
/// chuyển trạng thái, và quyền khôi phục foreground/focus của từng
/// cửa sổ (điểm danh, panel) là một cờ pending riêng: nơi nào xử
/// lý cửa sổ đó trước thì lấy cờ đi, nơi còn lại không đặt focus
/// trùng nữa. Pending của cửa sổ đang đóng bị hủy khi có nơi kiểm
/// tra, tránh focus bất ngờ rất lâu sau mở khóa khi cửa sổ mới mở
/// (mở mới đã có đường focus riêng).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct UnlockRestoreGate {
    tracker: ScreenLockTracker,
    pending_checkin: bool,
    pending_panel: bool,
}

impl UnlockRestoreGate {
    pub fn observe(&mut self, locked: bool) -> ScreenLockTransition {
        let transition = self.tracker.observe(locked);
        match transition {
            ScreenLockTransition::JustUnlocked => {
                self.pending_checkin = true;
                self.pending_panel = true;
            }
            ScreenLockTransition::JustLocked => {
                self.pending_checkin = false;
                self.pending_panel = false;
            }
            ScreenLockTransition::None => {}
        }
        transition
    }

    /// Lấy quyền khôi phục focus điểm danh cho lần mở khóa này.
    /// `checkin_open=false` thì hủy pending thay vì để dành.
    pub fn take_checkin_restore(&mut self, checkin_open: bool) -> bool {
        let pending = std::mem::take(&mut self.pending_checkin);
        pending && checkin_open
    }

    /// Lấy quyền khôi phục foreground/focus panel cho lần mở khóa
    /// này. `panel_open=false` thì hủy pending thay vì để dành.
    pub fn take_panel_restore(&mut self, panel_open: bool) -> bool {
        let pending = std::mem::take(&mut self.pending_panel);
        pending && panel_open
    }
}

/// Kế hoạch topmost/foreground/focus cho cửa sổ lớp học theo trạng
/// thái khóa màn hình (logic thuần).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ClassroomZOrderPlan {
    /// Hạ mọi cửa sổ lớp học xuống dưới overlay khóa, không cướp focus.
    pub demote_all: bool,
    pub checkin_topmost: bool,
    pub checkin_foreground: bool,
    pub checkin_focus: bool,
    /// Ẩn phiếu điểm danh đang mở dở xuống dưới kiosk thi lý thuyết
    /// hoặc chiếu khóa Chế độ 1, giữ nguyên nội dung đã nhập trong ô
    /// (chỉ SW_HIDE, không xóa/không đóng phiếu). Trước v1.7.4 chỉ
    /// bong bóng được hạ: phiếu mở sẵn vẫn nổi giữa màn hình chiếu
    /// và nhịp timer 1 giây SetForegroundWindow/SetFocus giật focus
    /// khỏi hộp mật khẩu khẩn cấp Ctrl+Alt+Shift+U.
    pub checkin_demote: bool,
    pub bubble_topmost: bool,
    /// Chủ động hạ bong bóng xuống HWND_NOTOPMOST (kiosk thi lý
    /// thuyết hoặc chiếu khóa đang chiếm màn hình), không chỉ thôi
    /// đẩy topmost: bong bóng có thể đã topmost từ trước khi thi/
    /// chiếu bắt đầu.
    pub bubble_demote: bool,
    pub panel_topmost: bool,
    pub panel_foreground: bool,
    pub panel_focus: bool,
    /// Ẩn panel đang mở khi chiếu khóa chiếm toàn màn hình (giữ nội
    /// dung đang nhắn). Trong kiosk thi panel chat vẫn hiện như
    /// thiết kế cũ (mở panel không tính vi phạm chuyển cửa sổ).
    pub panel_demote: bool,
}

/// Lớp phủ toàn màn hình của chính QLPM-AI đang chiếm máy học sinh:
/// kiosk thi lý thuyết và/hoặc chiếu khóa Chế độ 1. Cửa sổ lớp học
/// phải nhường lớp + focus cho lớp phủ này (và hộp mật khẩu khẩn
/// cấp của nó), khôi phục sau khi lớp phủ đóng.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ClassroomOverlay {
    pub exam_active: bool,
    pub broadcast_locked: bool,
}

impl ClassroomOverlay {
    /// Phiếu điểm danh phải ẩn khi thi hoặc chiếu khóa.
    pub fn demote_checkin(self) -> bool {
        self.exam_active || self.broadcast_locked
    }
    /// Bong bóng phải hạ khi thi hoặc chiếu khóa.
    pub fn demote_bubble(self) -> bool {
        self.exam_active || self.broadcast_locked
    }
    /// Panel chỉ ẩn khi chiếu khóa; trong giờ thi chat vẫn dùng được.
    pub fn demote_panel(self) -> bool {
        self.broadcast_locked
    }
}

pub fn classroom_zorder_plan(
    transition: ScreenLockTransition,
    screen_locked: bool,
    checkin_open: bool,
    bubble_enabled: bool,
    panel_open: bool,
    chat_enabled: bool,
    overlay: ClassroomOverlay,
) -> ClassroomZOrderPlan {
    if screen_locked {
        // Đang khóa: overlay khóa/prompt mật khẩu giữ topmost+focus;
        // điểm danh/bong bóng/panel chỉ hạ xuống, không giành chỗ.
        // Thi/chiếu khóa chồng thêm thì điểm danh/panel ẩn hẳn theo
        // lớp phủ đó (mở khóa màn hình xong vẫn chưa hiện lại).
        return ClassroomZOrderPlan {
            demote_all: true,
            checkin_demote: overlay.demote_checkin(),
            bubble_demote: true,
            panel_demote: overlay.demote_panel(),
            ..Default::default()
        };
    }
    let just_unlocked = transition == ScreenLockTransition::JustUnlocked;
    let checkin_demote = overlay.demote_checkin();
    let bubble_demote = overlay.demote_bubble();
    let panel_demote = overlay.demote_panel();
    // Phiếu đang bị ẩn dưới lớp phủ thì không tính là đang chiếm
    // màn hình: panel (trong giờ thi) được hiện như thường.
    let checkin_visible = checkin_open && !checkin_demote;
    ClassroomZOrderPlan {
        demote_all: false,
        checkin_topmost: checkin_visible,
        // Điểm danh bắt buộc: đưa lên trước định kỳ; focus chỉ khôi
        // phục khi vừa mở khóa (timer còn kiểm tra focus ngoài cửa sổ
        // điểm danh thì mới đặt lại, tránh nhảy con trỏ khi đang gõ).
        // Đang thi/chiếu khóa: tuyệt đối không foreground/focus.
        checkin_foreground: checkin_visible,
        checkin_focus: checkin_visible && just_unlocked,
        checkin_demote,
        // Kiosk thi lý thuyết/chiếu khóa: bong bóng hạ xuống dưới
        // cửa sổ thi/chiếu, không đè topmost lên bài làm/hình chiếu.
        // Panel chat vẫn topmost được trong giờ thi (mở panel không
        // tính vi phạm chuyển cửa sổ, xem QLPM_PanelClass phía
        // exam_ui); chiếu khóa thì panel ẩn theo panel_demote.
        bubble_topmost: bubble_enabled && !bubble_demote,
        bubble_demote,
        panel_topmost: panel_open && !checkin_visible && !panel_demote,
        panel_foreground: panel_open && !checkin_visible && !panel_demote && just_unlocked,
        panel_focus: panel_open
            && !checkin_visible
            && !panel_demote
            && just_unlocked
            && chat_enabled,
        panel_demote,
    }
}

/// Bong bóng phải hạ topmost khi kiosk thi lý thuyết đang mở hoặc
/// chiếu màn hình ở chế độ khóa (logic thuần).
pub fn bubble_should_demote(exam_active: bool, broadcast_locked: bool) -> bool {
    exam_active || broadcast_locked
}

/// Lớp phủ toàn màn hình hiện tại trên máy này.
pub fn classroom_overlay_now() -> ClassroomOverlay {
    ClassroomOverlay {
        exam_active: crate::exam_ui::is_exam_active(),
        broadcast_locked: crate::broadcast_viewer::shared_broadcast_locked(),
    }
}

/// Trạng thái hiện tại trên máy này có buộc hạ bong bóng không.
pub fn bubble_demote_now() -> bool {
    classroom_overlay_now().demote_bubble()
}

/// Điểm danh bị chặn khi đang thi lý thuyết: cửa sổ điểm danh
/// chiếm tiêu điểm kiosk và ghi vi phạm chuyển cửa sổ oan, nên
/// hoãn tới sau ca thi (logic thuần).
pub fn checkin_blocked_by_exam(exam_active: bool) -> bool {
    exam_active
}

/// Vùng bấm trên bong bóng (logic thuần để test hit-test).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BubbleHit {
    MachineNumber,
    HandButton,
    ChatButton,
    Collapsed,
}

/// Bố cục bong bóng: [số máy 0..100][hình bàn tay 100..188][Nhắn tin
/// 188..288 chỉ khi chat_enabled]. Thu gọn: toàn bộ là tab mở rộng.
/// Nền trong suốt nhưng vùng bấm giữ nguyên các mốc này cho dễ bấm.
pub const BUBBLE_MACHINE_W: i32 = 100;
pub const BUBBLE_HAND_W: i32 = 88;
pub const BUBBLE_CHAT_W: i32 = 100;
pub fn bubble_width(chat_enabled: bool, collapsed: bool) -> i32 {
    if collapsed {
        38
    } else if chat_enabled {
        BUBBLE_MACHINE_W + BUBBLE_HAND_W + BUBBLE_CHAT_W
    } else {
        BUBBLE_MACHINE_W + BUBBLE_HAND_W
    }
}
/// Đường viền hình bàn tay giơ lên (logic thuần): một đa giác duy nhất
/// gồm bốn ngón, ngón cái chìa sang trái và lòng bàn tay, vẽ trong ô
/// bàn tay cao 40px với tâm ngang `cx`. Thay cho chữ Giơ tay/Hạ tay:
/// học sinh nhìn hình là hiểu, và nền trong suốt nên không che bài.
pub fn hand_polygon(cx: i32) -> [(i32, i32); 22] {
    [
        (cx - 11, 37), // cổ tay trái
        (cx - 12, 21), // lòng bàn tay trái
        (cx - 20, 15), // ngón cái chìa ra
        (cx - 19, 10), // đầu ngón cái
        (cx - 11, 15), // hõm ngón cái
        (cx - 11, 6),  // ngón trỏ trái
        (cx - 8, 3),   // đầu ngón trỏ
        (cx - 5, 5),   // ngón trỏ phải
        (cx - 4, 12),  // kẽ ngón
        (cx - 3, 4),   // ngón giữa trái
        (cx, 2),       // đầu ngón giữa (cao nhất)
        (cx + 3, 4),   // ngón giữa phải
        (cx + 4, 12),  // kẽ ngón
        (cx + 5, 5),   // ngón áp út trái
        (cx + 8, 3),   // đầu ngón áp út
        (cx + 10, 6),  // ngón áp út phải
        (cx + 11, 13), // kẽ ngón
        (cx + 12, 8),  // ngón út trái
        (cx + 15, 7),  // đầu ngón út
        (cx + 16, 11), // ngón út phải
        (cx + 13, 22), // lòng bàn tay phải
        (cx + 12, 37), // cổ tay phải
    ]
}

pub fn bubble_hit(x: i32, chat_enabled: bool, collapsed: bool) -> BubbleHit {
    if collapsed {
        return BubbleHit::Collapsed;
    }
    if x < BUBBLE_MACHINE_W {
        BubbleHit::MachineNumber
    } else if x < BUBBLE_MACHINE_W + BUBBLE_HAND_W {
        BubbleHit::HandButton
    } else if chat_enabled {
        BubbleHit::ChatButton
    } else {
        BubbleHit::MachineNumber
    }
}

struct Inner {
    state: ClassroomState,
    // Một cổng khôi phục dùng chung cho apply_sync/timer điểm
    // danh/timer bong bóng: JustUnlocked chỉ sinh một lần và mỗi
    // cửa sổ chỉ được khôi phục focus một lần (xem
    // UnlockRestoreGate), không giật focus trùng.
    #[cfg_attr(not(windows), allow(dead_code))]
    unlock_gate: UnlockRestoreGate,
    submit: Option<SubmitCheckIn>,
    event_sender: Option<EventSender>,
    #[cfg(windows)]
    bubble_pos: Option<(i32, i32)>,
    #[cfg(windows)]
    hwnds: win32::Hwnds,
    #[cfg(windows)]
    drag: win32::DragState,
}

fn global() -> &'static Mutex<Inner> {
    static GLOBAL: OnceLock<Mutex<Inner>> = OnceLock::new();
    GLOBAL.get_or_init(|| {
        Mutex::new(Inner {
            state: ClassroomState::default(),
            unlock_gate: UnlockRestoreGate::default(),
            submit: None,
            event_sender: None,
            #[cfg(windows)]
            bubble_pos: None,
            #[cfg(windows)]
            hwnds: win32::Hwnds::default(),
            #[cfg(windows)]
            drag: win32::DragState::default(),
        })
    })
}

fn with_inner<R>(f: impl FnOnce(&mut Inner) -> R) -> R {
    let mut guard = global().lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

fn sync_ui(execute_os: bool) -> Result<(), String> {
    if !execute_os {
        return Ok(());
    }
    #[cfg(windows)]
    {
        win32::ensure_ui_thread_and_sync()
    }
    #[cfg(not(windows))]
    {
        Err("Giao diện điểm danh/bong bóng native chỉ hỗ trợ trên Windows".to_string())
    }
}

/// Mở (hoặc đưa lên trước + cập nhật prompt) cửa sổ điểm danh bắt buộc.
/// Không chặn command loop: cửa sổ sống trên luồng UI riêng.
pub fn request_checkin(
    prompt: &str,
    submit: SubmitCheckIn,
    event_sender: EventSender,
    execute_os: bool,
) -> Result<String, String> {
    // Lớp phòng thủ phía agent (server đã chặn/bỏ qua máy đang thi):
    // lệnh điểm danh tới giữa kiosk thi lý thuyết — kể cả do đua
    // thời gian ca thi vừa bắt đầu — không mở cửa sổ, báo rõ để
    // giáo viên hoãn điểm danh tới sau ca thi.
    if checkin_blocked_by_exam(crate::exam_ui::is_exam_active()) {
        return Err(
            "Máy đang làm bài kiểm tra lý thuyết: đã hoãn điểm danh để không chiếm màn hình làm bài, giáo viên gửi lại sau ca thi nhé"
                .to_string(),
        );
    }
    let refreshed = with_inner(|inner| {
        inner.submit = Some(submit);
        inner.event_sender = Some(event_sender);
        inner.state.request_checkin(prompt)
    });
    sync_ui(execute_os)?;
    // Đang chiếu khóa: phiếu được xếp hàng ẩn dưới màn hình chiếu
    // (kể cả phiếu mở sẵn từ trước, giữ nội dung đã nhập) và tự hiện
    // lại khi hết chiếu; báo đúng trạng thái thay vì "đã mở".
    if classroom_overlay_now().broadcast_locked {
        return Ok(
            "Máy đang chiếu khóa: phiếu điểm danh đã xếp hàng ẩn dưới màn hình chiếu, sẽ hiện lại ngay khi hết chiếu để học sinh nhập tiếp"
                .to_string(),
        );
    }
    Ok(if refreshed {
        "Cửa sổ điểm danh đã mở sẵn: đã cập nhật yêu cầu và đưa lên trước".to_string()
    } else if execute_os {
        "Đã mở cửa sổ điểm danh bắt buộc (họ tên + lớp) trên máy học sinh".to_string()
    } else {
        "Đã ghi nhận yêu cầu điểm danh (chế độ mô phỏng)".to_string()
    })
}

/// Giáo viên đóng cửa sổ điểm danh từ xa (CancelCheckIn).
pub fn cancel_checkin(execute_os: bool) -> Result<String, String> {
    let was_open = with_inner(|inner| inner.state.cancel_checkin());
    sync_ui(execute_os)?;
    Ok(if was_open {
        "Đã đóng cửa sổ điểm danh trên máy học sinh theo yêu cầu giáo viên".to_string()
    } else {
        "Không có cửa sổ điểm danh nào đang mở để đóng".to_string()
    })
}

/// Bật/tắt + khóa bong bóng giao tiếp (SetBubble).
pub fn set_bubble(
    enabled: bool,
    locked: bool,
    machine_number: &str,
    chat_enabled: bool,
    event_sender: EventSender,
    execute_os: bool,
) -> Result<String, String> {
    with_inner(|inner| {
        inner.event_sender = Some(event_sender);
        inner
            .state
            .set_bubble(enabled, locked, machine_number, chat_enabled);
    });
    sync_ui(execute_os)?;
    Ok(if enabled {
        format!(
            "Đã bật bong bóng máy '{}'{}; nhắn tin {}",
            truncate_chars(machine_number, MAX_MACHINE_NUMBER_CHARS),
            if locked {
                " (đã khóa, học sinh không thu gọn được)"
            } else {
                ""
            },
            if chat_enabled {
                "đã mở cho học sinh"
            } else {
                "đang đóng (chỉ giơ tay)"
            }
        )
    } else {
        "Đã tắt bong bóng giao tiếp trên máy học sinh".to_string()
    })
}

/// Kiểm tra quyền gửi StudentEvent theo trạng thái chat hiện tại. Lớp phòng
/// thủ phía agent: kể cả khi UI còn panel cũ, tin nhắn vẫn bị từ chối khi
/// giáo viên đã đóng giao tiếp.
pub fn ensure_can_send_event(kind: u8) -> Result<(), String> {
    with_inner(|inner| inner.state.ensure_can_send_event(kind))
}

/// Hiện thông báo/panel trả lời của giáo viên (ShowMessage), không chặn agent.
pub fn show_message(
    title: &str,
    text: &str,
    event_sender: EventSender,
    execute_os: bool,
) -> Result<String, String> {
    let was_hand_ack = with_inner(|inner| {
        inner.event_sender = Some(event_sender);
        inner.state.show_message(title, text)
    });
    sync_ui(execute_os)?;
    Ok(if was_hand_ack {
        "Giáo viên đã tiếp nhận: đã hạ tay lặng lẽ trên máy học sinh, không mở panel".to_string()
    } else {
        "Đã hiện thông báo của giáo viên trên máy học sinh".to_string()
    })
}

/// Phiên mạng kết thúc: gỡ callback, ẩn cửa sổ (tránh học sinh bị kẹt).
pub fn clear_session_callbacks(execute_os: bool) {
    with_inner(|inner| {
        inner.submit = None;
        inner.event_sender = None;
        inner.state.reset_for_disconnect();
    });
    // Chỉ đồng bộ nếu luồng UI đã chạy; không khởi tạo cửa sổ chỉ để ẩn.
    #[cfg(windows)]
    if execute_os && win32::thread_started() {
        let _ = sync_ui(execute_os);
    }
    #[cfg(not(windows))]
    let _ = execute_os;
}

/// Đánh thức luồng giao diện lớp học ngay khi trạng thái khóa/mở khóa
/// màn hình thay đổi (không tạo luồng mới nếu UI lớp học chưa chạy).
pub fn notify_screen_lock_changed() {
    notify_zorder_changed();
}

/// Đánh thức luồng giao diện lớp học khi thứ tự lớp cửa sổ cần tính
/// lại ngay: khóa/mở khóa màn hình, kiosk thi lý thuyết mở/đóng,
/// chiếu khóa bắt đầu/dừng. Bong bóng hạ topmost, phiếu điểm danh
/// đang mở dở ẩn xuống dưới lớp phủ (giữ nội dung đã nhập), panel ẩn
/// khi chiếu khóa — ngay lập tức thay vì chờ timer; hết lớp phủ thì
/// khôi phục hiện lại + focus. Không tạo luồng mới nếu UI lớp học
/// chưa chạy; timer điểm danh/bong bóng vẫn là lưới an toàn.
pub fn notify_zorder_changed() {
    #[cfg(windows)]
    {
        if win32::thread_started() {
            let _ = win32::post_sync_if_started();
        }
    }
}

#[cfg(windows)]
mod win32 {
    use super::{
        bubble_demote_now, bubble_hit, bubble_width, classroom_overlay_now, classroom_zorder_plan,
        hand_polygon, student_event_label, validate_checkin_input, validate_student_event,
        with_inner, BubbleHit, ScreenLockTransition, BUBBLE_CHAT_W, BUBBLE_HAND_W,
        BUBBLE_MACHINE_W,
    };
    use qlpm_common::wire::STUDENT_EVENT_MESSAGE;
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    type HWND = *mut c_void;
    type HINSTANCE = *mut c_void;
    type HMENU = *mut c_void;
    type HFONT = *mut c_void;
    type HBRUSH = *mut c_void;
    type WndProc = unsafe extern "system" fn(HWND, u32, usize, isize) -> isize;

    const WM_DESTROY: u32 = 0x0002;
    const WM_PAINT: u32 = 0x000F;
    const WM_CLOSE: u32 = 0x0010;
    const WM_TIMER: u32 = 0x0113;
    const WM_COMMAND: u32 = 0x0111;
    const WM_SYSCOMMAND: u32 = 0x0112;
    const WM_SETFONT: u32 = 0x0030;
    const WM_LBUTTONDOWN: u32 = 0x0201;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const CS_DBLCLKS: u32 = 0x0008;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_MOUSEMOVE: u32 = 0x0200;
    const WM_APP: u32 = 0x8000;
    const WM_QLPM_SYNC: u32 = WM_APP + 21;
    const SC_CLOSE: usize = 0xF060;
    const EM_SETCUEBANNER: u32 = 0x1501;

    const WS_POPUP: u32 = 0x8000_0000;
    const WS_CHILD: u32 = 0x4000_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    const WS_CAPTION: u32 = 0x00C0_0000;
    const WS_BORDER: u32 = 0x0080_0000;
    const WS_TABSTOP: u32 = 0x0001_0000;
    const WS_EX_TOPMOST: u32 = 0x0000_0008;
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
    const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
    const WS_EX_LAYERED: u32 = 0x0008_0000;
    const ES_AUTOHSCROLL: u32 = 0x0080;
    const BS_DEFPUSHBUTTON: u32 = 0x0001;

    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;
    const SW_SHOWNOACTIVATE: i32 = 4;
    const HWND_TOPMOST: HWND = (-1isize) as HWND;
    const HWND_NOTOPMOST: HWND = (-2isize) as HWND;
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

    const DT_CENTER: u32 = 0x0001;
    const DT_VCENTER: u32 = 0x0004;
    const DT_SINGLELINE: u32 = 0x0020;
    const DT_END_ELLIPSIS: u32 = 0x8000;
    const TRANSPARENT: i32 = 1;

    const CHECKIN_W: i32 = 460;
    const CHECKIN_H: i32 = 320;
    const BUBBLE_H: i32 = 40;
    const PANEL_W: i32 = 360;
    const PANEL_H: i32 = 260;

    const ID_CHECKIN_PROMPT: usize = 1001;
    const ID_CHECKIN_NAME: usize = 1002;
    const ID_CHECKIN_CLASS: usize = 1003;
    const ID_CHECKIN_ERROR: usize = 1004;
    const ID_CHECKIN_SUBMIT: usize = 1005;

    const ID_PANEL_TITLE: usize = 2009;
    const ID_PANEL_MESSAGE: usize = 2010;
    const ID_PANEL_FEEDBACK: usize = 2011;
    const ID_BTN_SEND: usize = 2004;
    const ID_BTN_COLLAPSE: usize = 2006;
    const ID_BTN_CLOSE_PANEL: usize = 2007;
    const ID_PANEL_EDIT: usize = 2008;

    #[derive(Default, Clone, Copy)]
    pub struct Hwnds {
        checkin: isize,
        bubble: isize,
        panel: isize,
    }

    #[derive(Default)]
    pub struct DragState {
        dragging: bool,
        moved: bool,
        start_cursor: (i32, i32),
        start_window: (i32, i32),
    }

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: WndProc,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: HINSTANCE,
        h_icon: *mut c_void,
        h_cursor: *mut c_void,
        hbr_background: HBRUSH,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: *mut c_void,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: HWND,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt: Point,
        l_private: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct PaintStruct {
        hdc: *mut c_void,
        f_erase: i32,
        rc_paint: Rect,
        f_restore: i32,
        f_inc_update: i32,
        rgb_reserved: [u8; 32],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(module_name: *const u16) -> HINSTANCE;
    }
    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            hwnd_parent: HWND,
            h_menu: HMENU,
            h_instance: HINSTANCE,
            lp_param: *mut c_void,
        ) -> HWND;
        fn DefWindowProcW(hwnd: HWND, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn ShowWindow(hwnd: HWND, n_cmd_show: i32) -> i32;
        fn IsWindowVisible(hwnd: HWND) -> i32;
        fn InvalidateRect(hwnd: HWND, lp_rect: *const Rect, b_erase: i32) -> i32;
        fn SetWindowPos(
            hwnd: HWND,
            hwnd_insert_after: HWND,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            u_flags: u32,
        ) -> i32;
        fn SetForegroundWindow(hwnd: HWND) -> i32;
        fn SetFocus(hwnd: HWND) -> HWND;
        fn GetFocus() -> HWND;
        fn IsChild(hwnd_parent: HWND, hwnd: HWND) -> i32;
        fn GetMessageW(lp_msg: *mut Msg, hwnd: HWND, min: u32, max: u32) -> i32;
        fn TranslateMessage(lp_msg: *const Msg) -> i32;
        fn DispatchMessageW(lp_msg: *const Msg) -> isize;
        fn IsDialogMessageW(h_dlg: HWND, lp_msg: *mut Msg) -> i32;
        fn PostMessageW(hwnd: HWND, msg: u32, w_param: usize, l_param: isize) -> i32;
        fn SendMessageW(hwnd: HWND, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn GetSystemMetrics(index: i32) -> i32;
        fn BeginPaint(hwnd: HWND, lp_paint: *mut PaintStruct) -> *mut c_void;
        fn EndPaint(hwnd: HWND, lp_paint: *const PaintStruct) -> i32;
        fn FillRect(hdc: *mut c_void, lprc: *const Rect, hbr: HBRUSH) -> i32;
        fn DrawTextW(
            hdc: *mut c_void,
            lpch_text: *const u16,
            cch_text: i32,
            lprc: *mut Rect,
            format: u32,
        ) -> i32;
        fn GetClientRect(hwnd: HWND, lp_rect: *mut Rect) -> i32;
        fn GetWindowRect(hwnd: HWND, lp_rect: *mut Rect) -> i32;
        fn GetWindowTextW(hwnd: HWND, lp_string: *mut u16, n_max_count: i32) -> i32;
        fn SetWindowTextW(hwnd: HWND, lp_string: *const u16) -> i32;
        fn GetDlgItem(hwnd_dlg: HWND, n_id_dlg_item: i32) -> HWND;
        fn EnableWindow(hwnd: HWND, b_enable: i32) -> i32;
        fn SetTimer(
            hwnd: HWND,
            n_id_event: usize,
            u_elapse: u32,
            lp_timer_func: *mut c_void,
        ) -> usize;
        fn SetCapture(hwnd: HWND) -> HWND;
        fn ReleaseCapture() -> i32;
        fn GetCursorPos(lp_point: *mut Point) -> i32;
        fn LoadCursorW(h_instance: HINSTANCE, lp_cursor_name: *const u16) -> *mut c_void;
        fn GetDC(hwnd: HWND) -> *mut c_void;
        fn ReleaseDC(hwnd: HWND, hdc: *mut c_void) -> i32;
        fn ValidateRect(hwnd: HWND, lp_rect: *const Rect) -> i32;
        fn UpdateLayeredWindow(
            hwnd: HWND,
            hdc_dst: *mut c_void,
            ppt_dst: *const Point,
            psize: *const Size,
            hdc_src: *mut c_void,
            ppt_src: *const Point,
            cr_key: u32,
            pblend: *const BlendFunction,
            dw_flags: u32,
        ) -> i32;
        fn SetLayeredWindowAttributes(hwnd: HWND, cr_key: u32, b_alpha: u8, dw_flags: u32) -> i32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn CreateSolidBrush(color: u32) -> HBRUSH;
        fn DeleteObject(ho: *mut c_void) -> i32;
        fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
        fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
        fn CreateFontW(
            c_height: i32,
            c_width: i32,
            c_escapement: i32,
            c_orientation: i32,
            c_weight: i32,
            b_italic: u32,
            b_underline: u32,
            b_strike_out: u32,
            i_char_set: u32,
            i_out_precision: u32,
            i_clip_precision: u32,
            i_quality: u32,
            i_pitch_and_family: u32,
            psz_face_name: *const u16,
        ) -> HFONT;
        fn SelectObject(hdc: *mut c_void, h: *mut c_void) -> *mut c_void;
        fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
        fn DeleteDC(hdc: *mut c_void) -> i32;
        fn CreateDIBSection(
            hdc: *mut c_void,
            pbmi: *const BitmapInfo,
            usage: u32,
            ppv_bits: *mut *mut c_void,
            h_section: *mut c_void,
            offset: u32,
        ) -> *mut c_void;
        fn CreatePen(style: i32, width: i32, color: u32) -> *mut c_void;
        fn Polygon(hdc: *mut c_void, apt: *const Point, cpt: i32) -> i32;
        fn MoveToEx(hdc: *mut c_void, x: i32, y: i32, lppt: *mut Point) -> i32;
        fn LineTo(hdc: *mut c_void, x: i32, y: i32) -> i32;
        fn RoundRect(
            hdc: *mut c_void,
            left: i32,
            top: i32,
            right: i32,
            bottom: i32,
            width: i32,
            height: i32,
        ) -> i32;
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Size {
        cx: i32,
        cy: i32,
    }

    #[repr(C)]
    struct BlendFunction {
        blend_op: u8,
        blend_flags: u8,
        source_constant_alpha: u8,
        alpha_format: u8,
    }

    #[repr(C)]
    struct BitmapInfoHeader {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[repr(C)]
    struct BitmapInfo {
        header: BitmapInfoHeader,
        colors: [u32; 1],
    }

    static THREAD_STARTED: AtomicBool = AtomicBool::new(false);

    pub fn thread_started() -> bool {
        THREAD_STARTED.load(Ordering::SeqCst)
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn set_text(hwnd: HWND, text: &str) {
        let wide = to_wide(text);
        SetWindowTextW(hwnd, wide.as_ptr());
    }

    unsafe fn get_text(hwnd: HWND) -> String {
        let mut buf = [0u16; 1024];
        let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), 1023).max(0) as usize;
        String::from_utf16_lossy(&buf[..len])
    }

    fn virtual_screen() -> (i32, i32, i32, i32) {
        unsafe {
            let (mut x, mut y, mut w, mut h) = (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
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
    }

    fn primary_screen() -> (i32, i32) {
        unsafe {
            (
                GetSystemMetrics(SM_CXSCREEN).max(800),
                GetSystemMetrics(SM_CYSCREEN).max(600),
            )
        }
    }

    fn hwnds() -> Hwnds {
        with_inner(|inner| inner.hwnds)
    }

    fn post_sync() {
        let bubble = hwnds().bubble;
        if bubble != 0 {
            unsafe {
                PostMessageW(bubble as HWND, WM_QLPM_SYNC, 0, 0);
            }
        }
    }

    /// Bảo đảm luồng UI đang chạy rồi yêu cầu đồng bộ cửa sổ theo trạng thái.
    /// Chờ tối đa ~3 giây khi khởi tạo lần đầu; sau đó chỉ PostMessage.
    pub fn ensure_ui_thread_and_sync() -> Result<(), String> {
        if !THREAD_STARTED.swap(true, Ordering::SeqCst) {
            let (tx, rx) = mpsc::channel::<isize>();
            let spawn = thread::Builder::new()
                .name("qlpm-classroom-ui".to_string())
                .spawn(move || ui_thread_main(tx));
            if spawn.is_err() {
                THREAD_STARTED.store(false, Ordering::SeqCst);
                return Err("Không tạo được luồng giao diện lớp học".to_string());
            }
            match rx.recv_timeout(Duration::from_secs(3)) {
                Ok(anchor) if anchor != 0 => {}
                _ => {
                    return Err("Không tạo được cửa sổ giao diện lớp học trên Windows".to_string());
                }
            }
        }
        let bubble = hwnds().bubble;
        if bubble == 0 {
            return Err("Cửa sổ giao diện lớp học chưa sẵn sàng".to_string());
        }
        let ok = unsafe { PostMessageW(bubble as HWND, WM_QLPM_SYNC, 0, 0) };
        if ok == 0 {
            return Err("Không gửi được yêu cầu hiển thị giao diện lớp học".to_string());
        }
        Ok(())
    }

    pub fn post_sync_if_started() -> bool {
        if !thread_started() {
            return false;
        }
        let bubble = hwnds().bubble;
        if bubble == 0 {
            return false;
        }
        unsafe { PostMessageW(bubble as HWND, WM_QLPM_SYNC, 0, 0) != 0 }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn create_control(
        class: &str,
        text: &str,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: HWND,
        id: usize,
        hinst: HINSTANCE,
        font: HFONT,
    ) -> HWND {
        let cls = to_wide(class);
        let txt = to_wide(text);
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            txt.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            w,
            h,
            parent,
            id as HMENU,
            hinst,
            null_mut(),
        );
        if !hwnd.is_null() && !font.is_null() {
            SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
        }
        hwnd
    }

    unsafe fn register_class(name: &str, proc: WndProc, bg: HBRUSH, hinst: HINSTANCE) {
        register_class_styled(name, proc, bg, hinst, 0)
    }

    unsafe fn register_class_styled(
        name: &str,
        proc: WndProc,
        bg: HBRUSH,
        hinst: HINSTANCE,
        style: u32,
    ) {
        let cls = to_wide(name);
        let wc = WndClassExW {
            cb_size: std::mem::size_of::<WndClassExW>() as u32,
            style,
            lpfn_wnd_proc: proc,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: hinst,
            h_icon: null_mut(),
            // IDC_ARROW = 32512
            h_cursor: LoadCursorW(null_mut(), 32512usize as *const u16),
            hbr_background: bg,
            lpsz_menu_name: null(),
            lpsz_class_name: cls.as_ptr(),
            h_icon_sm: null_mut(),
        };
        RegisterClassExW(&wc);
    }

    fn ui_thread_main(ready_tx: mpsc::Sender<isize>) {
        unsafe {
            let hinst = GetModuleHandleW(null());
            let font_name = to_wide("Segoe UI");
            let font = CreateFontW(19, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 0, 0, font_name.as_ptr());
            let title_font =
                CreateFontW(23, 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 0, 0, font_name.as_ptr());
            let bg = CreateSolidBrush(0x00F9_F7F3); // #F3F7F9 (BGR)

            register_class("QLPM_CheckInClass", checkin_wnd_proc, bg, hinst);
            register_class_styled(
                "QLPM_BubbleClass",
                bubble_wnd_proc,
                null_mut(),
                hinst,
                CS_DBLCLKS,
            );
            register_class("QLPM_PanelClass", panel_wnd_proc, bg, hinst);

            let (sw, sh) = primary_screen();

            // --- Cửa sổ điểm danh: WS_CAPTION nhưng KHÔNG WS_SYSMENU nên
            // không có nút đóng/thu nhỏ/phóng to. ---
            let checkin_cls = to_wide("QLPM_CheckInClass");
            let checkin_title = to_wide("QLPM-AI — Điểm danh đầu tiết");
            let checkin = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                checkin_cls.as_ptr(),
                checkin_title.as_ptr(),
                WS_POPUP | WS_CAPTION,
                (sw - CHECKIN_W) / 2,
                (sh - CHECKIN_H) / 2,
                CHECKIN_W,
                CHECKIN_H,
                null_mut(),
                null_mut(),
                hinst,
                null_mut(),
            );
            if !checkin.is_null() {
                create_control(
                    "STATIC",
                    "ĐIỂM DANH ĐẦU TIẾT",
                    0,
                    24,
                    16,
                    412,
                    30,
                    checkin,
                    0,
                    hinst,
                    title_font,
                );
                create_control(
                    "STATIC",
                    "",
                    0,
                    24,
                    52,
                    412,
                    44,
                    checkin,
                    ID_CHECKIN_PROMPT,
                    hinst,
                    font,
                );
                create_control(
                    "STATIC",
                    "Họ và tên:",
                    0,
                    24,
                    110,
                    110,
                    24,
                    checkin,
                    0,
                    hinst,
                    font,
                );
                let name_edit = create_control(
                    "EDIT",
                    "",
                    WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL,
                    140,
                    106,
                    296,
                    30,
                    checkin,
                    ID_CHECKIN_NAME,
                    hinst,
                    font,
                );
                let cue = to_wide("Ví dụ: Nguyễn Minh Anh");
                SendMessageW(name_edit, EM_SETCUEBANNER, 1, cue.as_ptr() as isize);
                create_control(
                    "STATIC", "Lớp:", 0, 24, 152, 110, 24, checkin, 0, hinst, font,
                );
                let class_edit = create_control(
                    "EDIT",
                    "",
                    WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL,
                    140,
                    148,
                    160,
                    30,
                    checkin,
                    ID_CHECKIN_CLASS,
                    hinst,
                    font,
                );
                let cue = to_wide("Ví dụ: 7A9");
                SendMessageW(class_edit, EM_SETCUEBANNER, 1, cue.as_ptr() as isize);
                create_control(
                    "STATIC",
                    "Nhập đầy đủ họ tên và lớp rồi bấm Xác nhận. Cửa sổ chỉ đóng sau khi gửi thành công.",
                    0, 24, 192, 412, 40, checkin, ID_CHECKIN_ERROR, hinst, font,
                );
                create_control(
                    "BUTTON",
                    "Xác nhận điểm danh",
                    WS_TABSTOP | BS_DEFPUSHBUTTON,
                    140,
                    242,
                    296,
                    40,
                    checkin,
                    ID_CHECKIN_SUBMIT,
                    hinst,
                    font,
                );
                SetTimer(checkin, 1, 1000, null_mut());
            }

            // --- Bong bóng: giữa mép trên, không kích hoạt (không cướp focus).
            let bubble_cls = to_wide("QLPM_BubbleClass");
            let bubble_title = to_wide("QLPM-AI");
            let bubble = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                bubble_cls.as_ptr(),
                bubble_title.as_ptr(),
                WS_POPUP,
                (sw - bubble_width(false, false)) / 2,
                0,
                bubble_width(false, false),
                BUBBLE_H,
                null_mut(),
                null_mut(),
                hinst,
                null_mut(),
            );
            if !bubble.is_null() {
                SetTimer(bubble, 2, 2000, null_mut());
            }

            // --- Panel giao tiếp / trả lời giáo viên. ---
            let panel_cls = to_wide("QLPM_PanelClass");
            let panel_title = to_wide("QLPM-AI — Trao đổi với giáo viên");
            let panel = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                panel_cls.as_ptr(),
                panel_title.as_ptr(),
                WS_POPUP | WS_CAPTION,
                (sw - PANEL_W) / 2,
                BUBBLE_H + 6,
                PANEL_W,
                PANEL_H,
                null_mut(),
                null_mut(),
                hinst,
                null_mut(),
            );
            if !panel.is_null() {
                create_control(
                    "STATIC",
                    "",
                    0,
                    16,
                    12,
                    328,
                    28,
                    panel,
                    ID_PANEL_TITLE,
                    hinst,
                    title_font,
                );
                create_control(
                    "STATIC",
                    "",
                    0,
                    16,
                    44,
                    328,
                    52,
                    panel,
                    ID_PANEL_MESSAGE,
                    hinst,
                    font,
                );
                let edit = create_control(
                    "EDIT",
                    "",
                    WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL,
                    16,
                    104,
                    240,
                    32,
                    panel,
                    ID_PANEL_EDIT,
                    hinst,
                    font,
                );
                let cue = to_wide("Nhắn ngắn cho thầy/cô…");
                SendMessageW(edit, EM_SETCUEBANNER, 1, cue.as_ptr() as isize);
                create_control(
                    "BUTTON",
                    "Gửi",
                    WS_TABSTOP | BS_DEFPUSHBUTTON,
                    264,
                    104,
                    80,
                    32,
                    panel,
                    ID_BTN_SEND,
                    hinst,
                    font,
                );
                create_control(
                    "BUTTON",
                    "Thu gọn bong bóng",
                    WS_TABSTOP,
                    16,
                    150,
                    180,
                    34,
                    panel,
                    ID_BTN_COLLAPSE,
                    hinst,
                    font,
                );
                create_control(
                    "BUTTON",
                    "Đóng",
                    WS_TABSTOP,
                    264,
                    150,
                    80,
                    34,
                    panel,
                    ID_BTN_CLOSE_PANEL,
                    hinst,
                    font,
                );
                create_control(
                    "STATIC",
                    "",
                    0,
                    16,
                    196,
                    328,
                    48,
                    panel,
                    ID_PANEL_FEEDBACK,
                    hinst,
                    font,
                );
            }

            with_inner(|inner| {
                inner.hwnds = Hwnds {
                    checkin: checkin as isize,
                    bubble: bubble as isize,
                    panel: panel as isize,
                };
            });
            let _ = ready_tx.send(bubble as isize);
            if bubble.is_null() {
                THREAD_STARTED.store(false, Ordering::SeqCst);
                return;
            }
            // Áp trạng thái đã đặt trước khi luồng UI kịp chạy.
            PostMessageW(bubble, WM_QLPM_SYNC, 0, 0);

            let mut msg: Msg = std::mem::zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                let h = hwnds();
                let mut handled = false;
                for w in [h.checkin, h.panel] {
                    if w != 0 {
                        let dlg = w as HWND;
                        if IsWindowVisible(dlg) != 0
                            && (msg.hwnd == dlg || IsChild(dlg, msg.hwnd) != 0)
                            && IsDialogMessageW(dlg, &mut msg) != 0
                        {
                            handled = true;
                            break;
                        }
                    }
                }
                if handled {
                    continue;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            with_inner(|inner| {
                inner.hwnds = Hwnds::default();
            });
            THREAD_STARTED.store(false, Ordering::SeqCst);
        }
    }

    /// Hạ mọi cửa sổ lớp học xuống dưới overlay khóa và hủy kéo bong
    /// bóng đang dở. Gọi định kỳ từ timer bong bóng khi màn hình khóa,
    /// vì khóa có thể bật sau lần apply_sync gần nhất.
    unsafe fn demote_below_lock_overlay() {
        let h = hwnds();
        for hwnd in [h.checkin, h.bubble, h.panel] {
            if hwnd != 0 {
                SetWindowPos(
                    hwnd as HWND,
                    HWND_NOTOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
        // Khóa màn hình chồng kiosk thi/chiếu khóa: phiếu (và panel
        // khi chiếu khóa) ẩn hẳn theo lớp phủ đó, không chỉ hạ lớp,
        // để mở khóa màn hình xong không hiện lại sớm giữa thi/chiếu.
        let overlay = classroom_overlay_now();
        if overlay.demote_checkin() && h.checkin != 0 {
            ShowWindow(h.checkin as HWND, SW_HIDE);
        }
        if overlay.demote_panel() && h.panel != 0 {
            ShowWindow(h.panel as HWND, SW_HIDE);
        }
        let was_dragging = with_inner(|inner| {
            let was = inner.drag.dragging;
            inner.drag.dragging = false;
            inner.drag.moved = false;
            was
        });
        if was_dragging {
            ReleaseCapture();
        }
    }

    /// Đồng bộ cửa sổ theo trạng thái (chạy trên luồng UI). Không giữ khóa
    /// khi gọi WinAPI có thể gửi message đồng bộ (WM_PAINT...).
    unsafe fn apply_sync() {
        let (state, bubble_pos) = with_inner(|inner| {
            let state = inner.state.clone();
            // Tiêu thụ các cờ một-lần sau khi đã chụp snapshot.
            inner.state.checkin_fresh = false;
            inner.state.panel_bring_front = false;
            (state, inner.bubble_pos)
        });
        let h = hwnds();
        let (sw, sh) = primary_screen();
        let (vx, vy, vw, vh) = virtual_screen();
        // Màn hình đang khóa: điểm danh/bong bóng/panel không đẩy
        // topmost giành chỗ với overlay khóa (vẫn giữ trạng thái, mở
        // khóa xong timer/đồng bộ sau sẽ đưa lên lại).
        let screen_locked = crate::screen_lock::shared_desired_locked();
        // apply_sync xử lý cả điểm danh lẫn panel nên lấy cả hai
        // quyền khôi phục; timer chạy sau không đặt focus trùng.
        let (restore_checkin, restore_panel) = with_inner(|inner| {
            inner.unlock_gate.observe(screen_locked);
            if screen_locked {
                (false, false)
            } else {
                (
                    inner.unlock_gate.take_checkin_restore(state.checkin_open),
                    inner.unlock_gate.take_panel_restore(state.panel_open),
                )
            }
        });
        let transition = if restore_checkin || restore_panel {
            ScreenLockTransition::JustUnlocked
        } else {
            ScreenLockTransition::None
        };
        let mut plan = classroom_zorder_plan(
            transition,
            screen_locked,
            state.checkin_open,
            state.bubble_enabled,
            state.panel_open,
            state.chat_enabled,
            classroom_overlay_now(),
        );
        // Chỉ cửa sổ còn pending mới được foreground/focus: pending
        // kia có thể đã bị timer của nó lấy trước.
        plan.checkin_focus &= restore_checkin;
        plan.panel_foreground &= restore_panel;
        plan.panel_focus &= restore_panel;
        let insert_after = if screen_locked {
            HWND_NOTOPMOST
        } else {
            HWND_TOPMOST
        };
        // Bong bóng hạ riêng khi thi lý thuyết/chiếu khóa, kể cả khi
        // màn hình không khóa; điểm danh/panel giữ insert_after trên.
        let bubble_insert_after = if plan.bubble_demote {
            HWND_NOTOPMOST
        } else {
            insert_after
        };

        // Điểm danh
        if h.checkin != 0 {
            let checkin = h.checkin as HWND;
            if state.checkin_open {
                if state.checkin_fresh {
                    set_text(GetDlgItem(checkin, ID_CHECKIN_NAME as i32), "");
                    set_text(GetDlgItem(checkin, ID_CHECKIN_CLASS as i32), "");
                    set_text(
                        GetDlgItem(checkin, ID_CHECKIN_ERROR as i32),
                        "Nhập đầy đủ họ tên và lớp rồi bấm Xác nhận. Cửa sổ chỉ đóng sau khi gửi thành công.",
                    );
                }
                set_text(
                    GetDlgItem(checkin, ID_CHECKIN_PROMPT as i32),
                    &state.checkin_prompt,
                );
                let was_visible = IsWindowVisible(checkin) != 0;
                if plan.checkin_demote {
                    // Kiosk thi/chiếu khóa vừa chiếm màn hình khi
                    // phiếu đang mở dở: ẩn phiếu xuống dưới lớp phủ,
                    // không kích hoạt/không giành focus của hộp mật
                    // khẩu khẩn cấp. Chỉ ẩn cửa sổ nên họ tên/lớp đã
                    // nhập còn nguyên; hết thi/chiếu, apply_sync/
                    // timer hiện lại phiếu và đặt focus tiếp.
                    SetWindowPos(
                        checkin,
                        HWND_NOTOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                    ShowWindow(checkin, SW_HIDE);
                } else {
                    // Đang khóa màn hình: hiện dưới overlay mà không
                    // kích hoạt/cướp focus của prompt mật khẩu.
                    let flags = if screen_locked {
                        SWP_SHOWWINDOW | SWP_NOACTIVATE
                    } else {
                        SWP_SHOWWINDOW
                    };
                    SetWindowPos(
                        checkin,
                        insert_after,
                        (sw - CHECKIN_W) / 2,
                        (sh - CHECKIN_H) / 2,
                        CHECKIN_W,
                        CHECKIN_H,
                        flags,
                    );
                    ShowWindow(
                        checkin,
                        if screen_locked {
                            SW_SHOWNOACTIVATE
                        } else {
                            SW_SHOW
                        },
                    );
                    if plan.checkin_foreground {
                        SetForegroundWindow(checkin);
                    }
                    if !screen_locked && (!was_visible || state.checkin_fresh || plan.checkin_focus)
                    {
                        // Hiện lại sau thi/chiếu/khóa: focus vào ô
                        // chưa nhập để gõ tiếp, không nhảy về ô họ
                        // tên khi học sinh đã nhập dở.
                        let name_edit = GetDlgItem(checkin, ID_CHECKIN_NAME as i32);
                        let class_edit = GetDlgItem(checkin, ID_CHECKIN_CLASS as i32);
                        let target = if get_text(name_edit).trim().is_empty() {
                            name_edit
                        } else {
                            class_edit
                        };
                        SetFocus(target);
                    }
                }
            } else {
                ShowWindow(checkin, SW_HIDE);
            }
        }

        // Bong bóng
        let default_bubble_w = bubble_width(state.chat_enabled, state.bubble_collapsed);
        let mut bubble_rect = Rect {
            left: (sw - default_bubble_w) / 2,
            top: 0,
            right: (sw + default_bubble_w) / 2,
            bottom: BUBBLE_H,
        };
        if h.bubble != 0 {
            let bubble = h.bubble as HWND;
            if state.bubble_enabled {
                let w = bubble_width(state.chat_enabled, state.bubble_collapsed);
                let (mut x, mut y) = bubble_pos.unwrap_or(((sw - w) / 2, 0));
                x = x.clamp(vx, (vx + vw - w).max(vx));
                y = y.clamp(vy, (vy + vh - BUBBLE_H).max(vy));
                SetWindowPos(
                    bubble,
                    bubble_insert_after,
                    x,
                    y,
                    w,
                    BUBBLE_H,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                ShowWindow(bubble, SW_SHOWNOACTIVATE);
                InvalidateRect(bubble, null(), 1);
                bubble_rect = Rect {
                    left: x,
                    top: y,
                    right: x + w,
                    bottom: y + BUBBLE_H,
                };
            } else {
                ShowWindow(bubble, SW_HIDE);
            }
        }

        // Panel
        if h.panel != 0 {
            let panel = h.panel as HWND;
            if state.panel_open {
                let (title, message) = if state.message_from_teacher {
                    (state.teacher_title.clone(), state.teacher_text.clone())
                } else {
                    (
                        format!("Máy {} — nhắn tin với giáo viên", state.machine_number),
                        "Em nhắn ngắn cho thầy/cô rồi bấm Gửi nhé.".to_string(),
                    )
                };
                set_text(GetDlgItem(panel, ID_PANEL_TITLE as i32), &title);
                set_text(GetDlgItem(panel, ID_PANEL_MESSAGE as i32), &message);
                // Chat đóng: ô nhắn + nút Gửi bị vô hiệu ngay, kể cả panel
                // thông báo của giáo viên đang mở.
                EnableWindow(
                    GetDlgItem(panel, ID_PANEL_EDIT as i32),
                    if state.chat_enabled { 1 } else { 0 },
                );
                EnableWindow(
                    GetDlgItem(panel, ID_BTN_SEND as i32),
                    if state.chat_enabled { 1 } else { 0 },
                );
                let feedback = if !state.chat_enabled && state.feedback.is_empty() {
                    "Giáo viên chưa mở nhắn tin cho máy này. Em vẫn giơ tay được trên bong bóng."
                        .to_string()
                } else {
                    state.feedback.clone()
                };
                set_text(GetDlgItem(panel, ID_PANEL_FEEDBACK as i32), &feedback);
                let collapse_btn = GetDlgItem(panel, ID_BTN_COLLAPSE as i32);
                EnableWindow(collapse_btn, if state.bubble_locked { 0 } else { 1 });
                set_text(
                    collapse_btn,
                    if state.bubble_locked {
                        "Đã khóa thu gọn"
                    } else {
                        "Thu gọn"
                    },
                );
                let (px, py) = if state.bubble_enabled {
                    let center = (bubble_rect.left + bubble_rect.right) / 2;
                    let px = (center - PANEL_W / 2).clamp(vx, (vx + vw - PANEL_W).max(vx));
                    let mut py = bubble_rect.bottom + 6;
                    if py + PANEL_H > vy + vh {
                        py = (bubble_rect.top - PANEL_H - 6).max(vy);
                    }
                    (px, py)
                } else {
                    ((sw - PANEL_W) / 2, 48)
                };
                let panel_was_visible = IsWindowVisible(panel) != 0;
                if plan.panel_demote {
                    // Chiếu khóa chiếm toàn màn hình: ẩn panel đang
                    // mở, giữ nguyên nội dung đang nhắn, không giành
                    // focus của hộp mật khẩu khẩn cấp. Hết chiếu
                    // panel hiện lại ở nhánh dưới.
                    SetWindowPos(
                        panel,
                        HWND_NOTOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                    ShowWindow(panel, SW_HIDE);
                } else {
                    let panel_flags = if screen_locked {
                        SWP_SHOWWINDOW | SWP_NOACTIVATE
                    } else {
                        SWP_SHOWWINDOW
                    };
                    SetWindowPos(panel, insert_after, px, py, PANEL_W, PANEL_H, panel_flags);
                    ShowWindow(
                        panel,
                        if screen_locked {
                            SW_SHOWNOACTIVATE
                        } else {
                            SW_SHOW
                        },
                    );
                    // Hiện lại sau chiếu khóa (panel_was_visible=false
                    // mà panel vẫn đang mở) cũng đưa lên trước một
                    // lần, trừ khi phiếu điểm danh đang chiếm màn
                    // hình (plan.checkin_topmost).
                    let restore_panel = !panel_was_visible && !plan.checkin_topmost;
                    if !screen_locked
                        && (state.panel_bring_front || plan.panel_foreground || restore_panel)
                    {
                        SetForegroundWindow(panel);
                        if state.chat_enabled
                            && (state.panel_bring_front || plan.panel_focus || restore_panel)
                        {
                            SetFocus(GetDlgItem(panel, ID_PANEL_EDIT as i32));
                        }
                    }
                }
            } else {
                ShowWindow(panel, SW_HIDE);
            }
        }
    }

    unsafe fn submit_checkin(hwnd: HWND) {
        // Phiếu đang ẩn dưới kiosk thi/chiếu khóa: phím Enter lọt
        // qua khe đua không nộp thay học sinh, nội dung giữ nguyên
        // chờ hiện lại sau thi/chiếu.
        if classroom_overlay_now().demote_checkin() {
            return;
        }
        let name = get_text(GetDlgItem(hwnd, ID_CHECKIN_NAME as i32));
        let class = get_text(GetDlgItem(hwnd, ID_CHECKIN_CLASS as i32));
        let error_hwnd = GetDlgItem(hwnd, ID_CHECKIN_ERROR as i32);
        let (name, class) = match validate_checkin_input(&name, &class) {
            Ok(v) => v,
            Err(e) => {
                set_text(error_hwnd, &e);
                return;
            }
        };
        // Lấy callback ra, thả khóa rồi mới gọi (callback ghi mạng).
        let submit = with_inner(|inner| inner.submit.clone());
        let Some(submit) = submit else {
            set_text(
                error_hwnd,
                "Mất kết nối với máy giáo viên, chưa gửi được điểm danh. Em chờ giáo viên kết nối lại nhé.",
            );
            return;
        };
        match submit(name, class) {
            Ok(()) => {
                with_inner(|inner| inner.state.complete_checkin());
                ShowWindow(hwnd, SW_HIDE);
            }
            Err(e) => {
                set_text(
                    error_hwnd,
                    &format!("Chưa gửi được điểm danh ({e}). Em bấm Xác nhận lại nhé."),
                );
            }
        }
    }

    unsafe extern "system" fn checkin_wnd_proc(
        hwnd: HWND,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        match msg {
            WM_CLOSE => return 0, // Alt+F4 / đóng: chặn, điểm danh là bắt buộc
            WM_SYSCOMMAND if w_param & 0xFFF0 == SC_CLOSE => return 0,
            WM_TIMER => {
                let screen_locked = crate::screen_lock::shared_desired_locked();
                // Timer điểm danh chỉ lấy quyền khôi phục điểm danh;
                // pending panel để dành cho apply_sync/timer bong
                // bóng, và focus điểm danh không bị đặt trùng nếu
                // apply_sync đã khôi phục trước.
                let (transition, open, bubble_enabled, panel_open, chat_enabled) =
                    with_inner(|inner| {
                        inner.unlock_gate.observe(screen_locked);
                        let restore = !screen_locked
                            && inner
                                .unlock_gate
                                .take_checkin_restore(inner.state.checkin_open);
                        (
                            if restore {
                                ScreenLockTransition::JustUnlocked
                            } else {
                                ScreenLockTransition::None
                            },
                            inner.state.checkin_open,
                            inner.state.bubble_enabled,
                            inner.state.panel_open,
                            inner.state.chat_enabled,
                        )
                    });
                let overlay = classroom_overlay_now();
                if screen_locked {
                    demote_below_lock_overlay();
                    if overlay.demote_checkin() {
                        // Khóa màn hình chồng thi/chiếu khóa: phiếu
                        // ẩn hẳn, mở khóa màn hình xong vẫn chờ hết
                        // thi/chiếu mới hiện lại.
                        ShowWindow(hwnd, SW_HIDE);
                    }
                    return 0;
                }
                let plan = classroom_zorder_plan(
                    transition,
                    false,
                    open,
                    bubble_enabled,
                    panel_open,
                    chat_enabled,
                    overlay,
                );
                if plan.checkin_demote {
                    // Lưới an toàn 1 giây nếu notify_zorder_changed
                    // bị lỡ: ẩn phiếu, tuyệt đối không foreground/
                    // focus tranh hộp mật khẩu khẩn cấp. Hết thi/
                    // chiếu, nhịp timer sau hiện lại phiếu (nhánh
                    // checkin_topmost dưới) với nội dung đã nhập.
                    SetWindowPos(
                        hwnd,
                        HWND_NOTOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                    ShowWindow(hwnd, SW_HIDE);
                    return 0;
                }
                if plan.checkin_topmost {
                    SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                    );
                    if plan.checkin_foreground {
                        SetForegroundWindow(hwnd);
                    }
                    // Vừa mở khóa, hoặc focus đang nằm ngoài cửa sổ
                    // điểm danh (overlay khóa vừa ẩn): đặt focus vào
                    // ô chưa nhập để học sinh gõ tiếp được ngay. Đang
                    // gõ trong điểm danh thì không đụng con trỏ.
                    let focus = GetFocus();
                    if plan.checkin_focus || focus.is_null() || IsChild(hwnd, focus) == 0 {
                        let name_edit = GetDlgItem(hwnd, ID_CHECKIN_NAME as i32);
                        let class_edit = GetDlgItem(hwnd, ID_CHECKIN_CLASS as i32);
                        let target = if get_text(name_edit).trim().is_empty() {
                            name_edit
                        } else {
                            class_edit
                        };
                        SetFocus(target);
                    }
                }
                return 0;
            }
            WM_COMMAND => {
                let id = w_param & 0xFFFF;
                if id == ID_CHECKIN_SUBMIT || id == 1 {
                    submit_checkin(hwnd);
                    return 0;
                }
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, w_param, l_param)
    }

    // Marker colors for the per-pixel alpha pass: the bubble background
    // is almost fully transparent (alpha 16 keeps the whole rectangle
    // clickable — alpha 0 pixels would let clicks fall through), the
    // pill behind the hand is translucent, everything else (number,
    // hand, chat label) is opaque. Colors are COLORREF (BGR).
    const BUBBLE_BG_MARKER: u32 = 0x0020_1A14;
    const BUBBLE_PILL_IDLE: u32 = 0x0025_333A;
    const BUBBLE_PILL_RAISED: u32 = 0x002E_5A0E;

    /// Draw the bubble content (number + hand + optional chat label)
    /// into any DC. Shared by the layered renderer and the solid
    /// fallback paint.
    unsafe fn draw_bubble_content(
        hdc: *mut c_void,
        width: i32,
        height: i32,
        machine_number: &str,
        collapsed: bool,
        chat_enabled: bool,
        hand_raised: bool,
    ) {
        let full = Rect {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        let bg = CreateSolidBrush(BUBBLE_BG_MARKER);
        FillRect(hdc, &full, bg);
        DeleteObject(bg);

        let font_name = to_wide("Segoe UI");
        let font = CreateFontW(19, 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 0, 0, font_name.as_ptr());
        let old_font = SelectObject(hdc, font);
        SetBkMode(hdc, TRANSPARENT);

        // Text with a dark halo so it stays readable over any lesson
        // content showing through the transparent background.
        let halo_text = |left: i32, cell_w: i32, text: &str| {
            let wide = to_wide(text);
            for (dx, dy) in [
                (-1, 0),
                (1, 0),
                (0, -1),
                (0, 1),
                (-1, -1),
                (1, 1),
                (-1, 1),
                (1, -1),
            ] {
                SetTextColor(hdc, 0x0000_0000);
                let mut rc = Rect {
                    left: left + dx,
                    top: dy,
                    right: left + cell_w + dx,
                    bottom: height + dy,
                };
                DrawTextW(
                    hdc,
                    wide.as_ptr(),
                    -1,
                    &mut rc,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            }
            SetTextColor(hdc, 0x00FF_FFFF);
            let mut rc = Rect {
                left,
                top: 0,
                right: left + cell_w,
                bottom: height,
            };
            DrawTextW(
                hdc,
                wide.as_ptr(),
                -1,
                &mut rc,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        };

        if collapsed {
            halo_text(0, width, "»");
        } else {
            halo_text(0, BUBBLE_MACHINE_W, machine_number);

            // Hand cell: translucent pill + hand silhouette. Raised =
            // solid green hand, white outline, radiating ticks and a
            // stronger pill; idle = cream hand, amber outline.
            let hand_left = BUBBLE_MACHINE_W;
            let cx = hand_left + BUBBLE_HAND_W / 2;
            let pill_color = if hand_raised {
                BUBBLE_PILL_RAISED
            } else {
                BUBBLE_PILL_IDLE
            };
            let pill_brush = CreateSolidBrush(pill_color);
            let pill_pen = CreatePen(0, 1, pill_color);
            let old_brush = SelectObject(hdc, pill_brush);
            let old_pen = SelectObject(hdc, pill_pen);
            RoundRect(hdc, cx - 30, 3, cx + 30, height - 3, 16, 16);

            let (fill, outline) = if hand_raised {
                (0x0050_B000, 0x00FF_FFFF) // green #00B050, white outline
            } else {
                (0x00D6_F3FF, 0x0010_557A) // cream #FFF3D6, dark amber outline
            };
            let hand_brush = CreateSolidBrush(fill);
            let hand_pen = CreatePen(0, 2, outline);
            SelectObject(hdc, hand_brush);
            SelectObject(hdc, hand_pen);
            let points: Vec<Point> = hand_polygon(cx)
                .iter()
                .map(|(x, y)| Point { x: *x, y: *y })
                .collect();
            Polygon(hdc, points.as_ptr(), points.len() as i32);
            // Finger separations.
            let line_pen = CreatePen(0, 1, outline);
            SelectObject(hdc, line_pen);
            for x in [cx - 4, cx + 4, cx + 11] {
                MoveToEx(hdc, x, 12, null_mut());
                LineTo(hdc, x, 18);
            }
            if hand_raised {
                // Radiating ticks above the fingers: "đang giơ" at a glance.
                let tick_pen = CreatePen(0, 3, 0x0050_B000);
                SelectObject(hdc, tick_pen);
                for (x1, y1, x2, y2) in [(cx - 24, 8, cx - 28, 3), (cx + 24, 8, cx + 28, 3)] {
                    MoveToEx(hdc, x1, y1, null_mut());
                    LineTo(hdc, x2, y2);
                }
                SelectObject(hdc, old_pen);
                DeleteObject(tick_pen);
            }
            SelectObject(hdc, old_brush);
            SelectObject(hdc, old_pen);
            DeleteObject(pill_brush);
            DeleteObject(pill_pen);
            DeleteObject(hand_brush);
            DeleteObject(hand_pen);
            DeleteObject(line_pen);

            if chat_enabled {
                halo_text(BUBBLE_MACHINE_W + BUBBLE_HAND_W, BUBBLE_CHAT_W, "Nhắn tin");
            }
        }
        SelectObject(hdc, old_font);
        DeleteObject(font);
    }

    /// Render the bubble as a per-pixel-alpha layered window so the
    /// background is transparent and only the machine number and the
    /// hand show over the lesson. Returns false when layered rendering
    /// is unavailable (caller falls back to a solid paint).
    unsafe fn render_bubble_layered(hwnd: HWND) -> bool {
        let (machine_number, collapsed, chat_enabled, hand_raised) = with_inner(|inner| {
            (
                inner.state.machine_number.clone(),
                inner.state.bubble_collapsed,
                inner.state.chat_enabled,
                inner.state.hand_raised,
            )
        });
        let mut rc = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        GetClientRect(hwnd, &mut rc);
        let (width, height) = (rc.right - rc.left, rc.bottom - rc.top);
        if width <= 0 || height <= 0 {
            return false;
        }
        let mut win_rc = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        GetWindowRect(hwnd, &mut win_rc);

        let screen_dc = GetDC(null_mut());
        if screen_dc.is_null() {
            return false;
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            ReleaseDC(null_mut(), screen_dc);
            return false;
        }
        let bmi = BitmapInfo {
            header: BitmapInfoHeader {
                bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                bi_width: width,
                bi_height: -height, // top-down
                bi_planes: 1,
                bi_bit_count: 32,
                bi_compression: 0, // BI_RGB
                bi_size_image: 0,
                bi_x_pels_per_meter: 0,
                bi_y_pels_per_meter: 0,
                bi_clr_used: 0,
                bi_clr_important: 0,
            },
            colors: [0],
        };
        let mut bits: *mut c_void = null_mut();
        let dib = CreateDIBSection(mem_dc, &bmi, 0, &mut bits, null_mut(), 0);
        if dib.is_null() || bits.is_null() {
            DeleteDC(mem_dc);
            ReleaseDC(null_mut(), screen_dc);
            return false;
        }
        let old_bmp = SelectObject(mem_dc, dib);
        draw_bubble_content(
            mem_dc,
            width,
            height,
            &machine_number,
            collapsed,
            chat_enabled,
            hand_raised,
        );

        // Per-pixel alpha from the marker colors. GDI drawing leaves
        // the alpha byte at 0, so set it explicitly for every pixel.
        let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, (width * height) as usize);
        for pixel in pixels.iter_mut() {
            let rgb = *pixel & 0x00FF_FFFF;
            let alpha: u32 = match rgb {
                BUBBLE_BG_MARKER => 16,
                BUBBLE_PILL_IDLE => 64,
                BUBBLE_PILL_RAISED => 175,
                _ => 255,
            };
            *pixel = (alpha << 24) | rgb;
        }

        let pos = Point {
            x: win_rc.left,
            y: win_rc.top,
        };
        let size = Size {
            cx: width,
            cy: height,
        };
        let src = Point { x: 0, y: 0 };
        let blend = BlendFunction {
            blend_op: 0, // AC_SRC_OVER
            blend_flags: 0,
            source_constant_alpha: 255,
            alpha_format: 1, // AC_SRC_ALPHA
        };
        const ULW_ALPHA: u32 = 0x0000_0002;
        let ok = UpdateLayeredWindow(
            hwnd, screen_dc, &pos, &size, mem_dc, &src, 0, &blend, ULW_ALPHA,
        ) != 0;
        SelectObject(mem_dc, old_bmp);
        DeleteObject(dib);
        DeleteDC(mem_dc);
        ReleaseDC(null_mut(), screen_dc);
        ok
    }

    unsafe fn paint_bubble(hwnd: HWND) {
        if render_bubble_layered(hwnd) {
            ValidateRect(hwnd, null());
            return;
        }
        // Fallback: mostly-opaque layered window with a solid paint, so
        // the bubble never ends up invisible if per-pixel alpha fails.
        const LWA_ALPHA: u32 = 0x0000_0002;
        SetLayeredWindowAttributes(hwnd, 0, 235, LWA_ALPHA);
        let (machine_number, collapsed, chat_enabled, hand_raised) = with_inner(|inner| {
            (
                inner.state.machine_number.clone(),
                inner.state.bubble_collapsed,
                inner.state.chat_enabled,
                inner.state.hand_raised,
            )
        });
        let mut ps: PaintStruct = std::mem::zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        if hdc.is_null() {
            return;
        }
        let mut rc = Rect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        GetClientRect(hwnd, &mut rc);
        draw_bubble_content(
            hdc,
            rc.right - rc.left,
            rc.bottom - rc.top,
            &machine_number,
            collapsed,
            chat_enabled,
            hand_raised,
        );
        EndPaint(hwnd, &ps);
    }

    /// Bấm Giơ tay/Hạ tay: gửi StudentEvent kind 1 (giơ) hoặc 5 (hạ) và chỉ
    /// đổi trạng thái nút sau khi gửi thành công.
    unsafe fn toggle_hand() {
        let (kind, sender) = with_inner(|inner| {
            (
                inner.state.next_hand_event_kind(),
                inner.event_sender.clone(),
            )
        });
        let result = match sender {
            Some(sender) => sender(kind, String::new()),
            None => Err("Mất kết nối với máy giáo viên".to_string()),
        };
        match result {
            Ok(()) => {
                with_inner(|inner| {
                    inner.state.mark_hand_event_sent(kind);
                    inner.state.feedback = format!("Đã gửi: {}.", student_event_label(kind));
                });
                post_sync();
            }
            Err(e) => {
                with_inner(|inner| {
                    inner.state.teacher_title = "Chưa gửi được".to_string();
                    inner.state.teacher_text =
                        format!("Chưa gửi được tín hiệu giơ tay ({e}). Em bấm lại nhé.");
                    inner.state.message_from_teacher = true;
                    inner.state.panel_open = true;
                    inner.state.panel_bring_front = true;
                });
                post_sync();
            }
        }
    }

    unsafe extern "system" fn bubble_wnd_proc(
        hwnd: HWND,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        match msg {
            WM_QLPM_SYNC => {
                apply_sync();
                return 0;
            }
            WM_PAINT => {
                paint_bubble(hwnd);
                return 0;
            }
            WM_CLOSE => return 0,
            WM_SYSCOMMAND if w_param & 0xFFF0 == SC_CLOSE => return 0,
            WM_TIMER => {
                let screen_locked = crate::screen_lock::shared_desired_locked();
                // Timer bong bóng chỉ lấy quyền khôi phục panel;
                // pending điểm danh để dành cho apply_sync/timer
                // điểm danh, panel không bị foreground/focus trùng
                // nếu apply_sync đã khôi phục trước.
                let (transition, enabled, checkin_open, panel_open, chat_enabled) =
                    with_inner(|inner| {
                        inner.unlock_gate.observe(screen_locked);
                        let restore = !screen_locked
                            && inner.unlock_gate.take_panel_restore(inner.state.panel_open);
                        (
                            if restore {
                                ScreenLockTransition::JustUnlocked
                            } else {
                                ScreenLockTransition::None
                            },
                            inner.state.bubble_enabled,
                            inner.state.checkin_open,
                            inner.state.panel_open,
                            inner.state.chat_enabled,
                        )
                    });
                if screen_locked {
                    demote_below_lock_overlay();
                    return 0;
                }
                let plan = classroom_zorder_plan(
                    transition,
                    false,
                    checkin_open,
                    enabled,
                    panel_open,
                    chat_enabled,
                    classroom_overlay_now(),
                );
                if plan.bubble_demote {
                    // Thi lý thuyết/chiếu khóa bắt đầu sau khi bong
                    // bóng đã topmost: hạ chủ động mỗi nhịp timer,
                    // không chỉ thôi đẩy lên.
                    SetWindowPos(
                        hwnd,
                        HWND_NOTOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                } else if plan.bubble_topmost {
                    // Bong bóng luôn topmost khi bật (không kích hoạt);
                    // điểm danh/panel được timer/apply_sync đưa lên
                    // trên bong bóng theo thứ tự ưu tiên của chúng.
                    SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
                if plan.panel_demote {
                    // Chiếu khóa: ẩn panel đang mở (lưới an toàn nếu
                    // apply_sync bị lỡ), giữ nội dung đang nhắn.
                    let panel = hwnds().panel;
                    if panel != 0 && IsWindowVisible(panel as HWND) != 0 {
                        SetWindowPos(
                            panel as HWND,
                            HWND_NOTOPMOST,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                        ShowWindow(panel as HWND, SW_HIDE);
                    }
                }
                // Panel không có timer riêng: khôi phục topmost (và
                // foreground/focus đúng một lần khi vừa mở khóa) tại
                // đây, nếu không panel kẹt NOTOPMOST sau khóa màn hình.
                // Panel đang mở mà bị ẩn dưới chiếu khóa vừa kết thúc
                // thì nhờ apply_sync hiện lại (giữ nội dung đã nhắn).
                if plan.panel_topmost {
                    let panel = hwnds().panel;
                    if panel != 0 && IsWindowVisible(panel as HWND) == 0 {
                        post_sync();
                    } else if panel != 0 {
                        SetWindowPos(
                            panel as HWND,
                            HWND_TOPMOST,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                        if transition == ScreenLockTransition::JustUnlocked {
                            if plan.panel_foreground {
                                SetForegroundWindow(panel as HWND);
                            }
                            if plan.panel_focus {
                                SetFocus(GetDlgItem(panel as HWND, ID_PANEL_EDIT as i32));
                            }
                        }
                    }
                }
                return 0;
            }
            WM_LBUTTONDOWN => {
                if crate::screen_lock::shared_desired_locked() {
                    // Màn hình đang khóa: bong bóng không nhận thao tác,
                    // không kéo lên trên overlay khóa được.
                    return 0;
                }
                let mut cursor = Point { x: 0, y: 0 };
                GetCursorPos(&mut cursor);
                let mut rect = Rect {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                GetWindowRect(hwnd, &mut rect);
                with_inner(|inner| {
                    inner.drag = DragState {
                        dragging: true,
                        moved: false,
                        start_cursor: (cursor.x, cursor.y),
                        start_window: (rect.left, rect.top),
                    };
                });
                SetCapture(hwnd);
                return 0;
            }
            WM_MOUSEMOVE => {
                let drag = with_inner(|inner| {
                    if inner.drag.dragging {
                        Some((inner.drag.start_cursor, inner.drag.start_window))
                    } else {
                        None
                    }
                });
                if let Some(((sx, sy), (wx, wy))) = drag {
                    let mut cursor = Point { x: 0, y: 0 };
                    GetCursorPos(&mut cursor);
                    let dx = cursor.x - sx;
                    let dy = cursor.y - sy;
                    if dx.abs() > 4 || dy.abs() > 4 {
                        with_inner(|inner| inner.drag.moved = true);
                        let (vx, vy, vw, vh) = virtual_screen();
                        let w = with_inner(|i| {
                            bubble_width(i.state.chat_enabled, i.state.bubble_collapsed)
                        });
                        let nx = (wx + dx).clamp(vx, (vx + vw - w).max(vx));
                        let ny = (wy + dy).clamp(vy, (vy + vh - BUBBLE_H).max(vy));
                        // Kéo trong lúc khóa/thi/chiếu khóa vừa bật:
                        // không đẩy bong bóng lên topmost trên overlay.
                        let insert_after =
                            if crate::screen_lock::shared_desired_locked() || bubble_demote_now() {
                                HWND_NOTOPMOST
                            } else {
                                HWND_TOPMOST
                            };
                        SetWindowPos(
                            hwnd,
                            insert_after,
                            nx,
                            ny,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                }
                return 0;
            }
            WM_LBUTTONUP => {
                if crate::screen_lock::shared_desired_locked() {
                    // Khóa bật giữa lúc nhấn-thả (WM_LBUTTONDOWN đã
                    // qua trước khi khóa): hủy kéo/bấm, không giơ
                    // tay/mở panel/thu gọn dưới overlay khóa.
                    with_inner(|inner| {
                        inner.drag.dragging = false;
                        inner.drag.moved = false;
                    });
                    ReleaseCapture();
                    return 0;
                }
                let (was_dragging, moved) = with_inner(|inner| {
                    let r = (inner.drag.dragging, inner.drag.moved);
                    inner.drag.dragging = false;
                    inner.drag.moved = false;
                    r
                });
                ReleaseCapture();
                if !was_dragging {
                    return 0;
                }
                if moved {
                    let mut rect = Rect {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    GetWindowRect(hwnd, &mut rect);
                    with_inner(|inner| {
                        inner.bubble_pos = Some((rect.left, rect.top));
                    });
                    post_sync(); // panel đi theo vị trí mới
                } else {
                    // Bấm (không kéo): theo vùng bấm trên bong bóng.
                    let mut cursor = Point { x: 0, y: 0 };
                    GetCursorPos(&mut cursor);
                    let mut rect = Rect {
                        left: 0,
                        top: 0,
                        right: 0,
                        bottom: 0,
                    };
                    GetWindowRect(hwnd, &mut rect);
                    let hit = with_inner(|inner| {
                        bubble_hit(
                            cursor.x - rect.left,
                            inner.state.chat_enabled,
                            inner.state.bubble_collapsed,
                        )
                    });
                    match hit {
                        BubbleHit::Collapsed => {
                            with_inner(|inner| inner.state.expand_bubble());
                            post_sync();
                        }
                        BubbleHit::HandButton => toggle_hand(),
                        BubbleHit::ChatButton => {
                            with_inner(|inner| {
                                inner.state.toggle_panel();
                            });
                            post_sync();
                        }
                        BubbleHit::MachineNumber => {}
                    }
                }
                return 0;
            }
            WM_LBUTTONDBLCLK => {
                if crate::screen_lock::shared_desired_locked() {
                    return 0;
                }
                // Nhấp đúp số máy: thu gọn (nếu giáo viên không khóa).
                let mut cursor = Point { x: 0, y: 0 };
                GetCursorPos(&mut cursor);
                let mut rect = Rect {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                GetWindowRect(hwnd, &mut rect);
                let hit = with_inner(|inner| {
                    bubble_hit(
                        cursor.x - rect.left,
                        inner.state.chat_enabled,
                        inner.state.bubble_collapsed,
                    )
                });
                if hit == BubbleHit::MachineNumber {
                    let result = with_inner(|inner| inner.state.collapse_bubble());
                    if let Err(e) = result {
                        with_inner(|inner| {
                            inner.state.teacher_title = "Bong bóng đang bị khóa".to_string();
                            inner.state.teacher_text = e;
                            inner.state.message_from_teacher = true;
                            inner.state.panel_open = true;
                            inner.state.panel_bring_front = true;
                        });
                    }
                    post_sync();
                }
                return 0;
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, w_param, l_param)
    }

    unsafe fn send_student_event(panel: HWND, kind: u8, text: &str) {
        // Panel đang ẩn dưới chiếu khóa: Enter lọt qua khe đua không
        // gửi tin thay học sinh, nội dung giữ nguyên chờ hết chiếu.
        // Trong giờ thi panel vẫn hiện nên chat gửi bình thường.
        if classroom_overlay_now().demote_panel() {
            return;
        }
        let feedback_hwnd = GetDlgItem(panel, ID_PANEL_FEEDBACK as i32);
        let (kind, text) = match validate_student_event(kind, text) {
            Ok(v) => v,
            Err(e) => {
                set_text(feedback_hwnd, &e);
                return;
            }
        };
        if let Err(e) = with_inner(|inner| inner.state.ensure_can_send_event(kind)) {
            set_text(feedback_hwnd, &e);
            return;
        }
        let sender = with_inner(|inner| inner.event_sender.clone());
        let Some(sender) = sender else {
            set_text(
                feedback_hwnd,
                "Mất kết nối với máy giáo viên, chưa gửi được. Em thử lại sau nhé.",
            );
            return;
        };
        match sender(kind, text) {
            Ok(()) => {
                let msg = if kind == STUDENT_EVENT_MESSAGE {
                    "Đã gửi tin nhắn cho giáo viên.".to_string()
                } else {
                    format!("Đã gửi: {}.", student_event_label(kind))
                };
                with_inner(|inner| inner.state.feedback = msg.clone());
                set_text(feedback_hwnd, &msg);
                if kind == STUDENT_EVENT_MESSAGE {
                    set_text(GetDlgItem(panel, ID_PANEL_EDIT as i32), "");
                }
            }
            Err(e) => {
                set_text(
                    feedback_hwnd,
                    &format!("Chưa gửi được ({e}). Em thử lại nhé."),
                );
            }
        }
    }

    unsafe extern "system" fn panel_wnd_proc(
        hwnd: HWND,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        match msg {
            WM_CLOSE => return 0, // đóng bằng nút Đóng trong panel
            WM_SYSCOMMAND if w_param & 0xFFF0 == SC_CLOSE => return 0,
            WM_COMMAND => {
                match w_param & 0xFFFF {
                    ID_BTN_SEND | 1 => {
                        let text = get_text(GetDlgItem(hwnd, ID_PANEL_EDIT as i32));
                        send_student_event(hwnd, STUDENT_EVENT_MESSAGE, &text);
                    }
                    ID_BTN_COLLAPSE => {
                        let result = with_inner(|inner| inner.state.collapse_bubble());
                        match result {
                            Ok(()) => post_sync(),
                            Err(e) => set_text(GetDlgItem(hwnd, ID_PANEL_FEEDBACK as i32), &e),
                        }
                    }
                    ID_BTN_CLOSE_PANEL => {
                        with_inner(|inner| inner.state.close_panel());
                        post_sync();
                    }
                    _ => return DefWindowProcW(hwnd, msg, w_param, l_param),
                }
                return 0;
            }
            WM_DESTROY => return 0,
            _ => {}
        }
        DefWindowProcW(hwnd, msg, w_param, l_param)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkin_requires_name_and_class() {
        assert!(validate_checkin_input("", "7A9").is_err());
        assert!(validate_checkin_input("Nguyễn Minh Anh", "").is_err());
        assert!(validate_checkin_input("  ", "  ").is_err());
        assert_eq!(
            validate_checkin_input("  Nguyễn Minh Anh ", " 7A9 ").unwrap(),
            ("Nguyễn Minh Anh".to_string(), "7A9".to_string())
        );
        assert!(validate_checkin_input(&"a".repeat(81), "7A9").is_err());
    }

    #[test]
    fn checkin_name_must_be_minimally_valid() {
        assert!(validate_checkin_input("Nguyễn Minh Anh", "7A9").is_ok());
        assert!(validate_checkin_input("Anh", "7A9").is_ok());
        assert!(validate_checkin_input("A B", "7A9").is_ok());
        for bad in ["A", "An", "12 34", "123", "---"] {
            assert!(validate_checkin_input(bad, "7A9").is_err(), "{bad}");
        }
    }

    #[test]
    fn student_event_validation() {
        assert_eq!(validate_student_event(1, "").unwrap(), (1, String::new()));
        assert!(validate_student_event(4, "   ").is_err());
        assert_eq!(
            validate_student_event(4, " Thầy ơi ").unwrap(),
            (4, "Thầy ơi".to_string())
        );
        assert_eq!(
            validate_student_event(5, "thừa").unwrap(),
            (5, String::new())
        );
        assert!(validate_student_event(0, "").is_err());
        assert!(validate_student_event(6, "").is_err());
        assert!(validate_student_event(4, &"a".repeat(501)).is_err());
    }

    #[test]
    fn checkin_state_refresh_keeps_open_and_cancel_closes() {
        let mut st = ClassroomState::default();
        assert!(!st.request_checkin("Nhập tên"), "first request opens fresh");
        assert!(st.checkin_open && st.checkin_fresh);
        assert!(
            st.request_checkin("Nhập lại nhé"),
            "second request refreshes"
        );
        assert!(st.checkin_open && !st.checkin_fresh);
        assert_eq!(st.checkin_prompt, "Nhập lại nhé");
        assert!(st.cancel_checkin());
        assert!(!st.checkin_open);
        assert!(!st.cancel_checkin(), "nothing to cancel twice");
        st.request_checkin("");
        assert_eq!(st.checkin_prompt, DEFAULT_CHECKIN_PROMPT);
        st.complete_checkin();
        assert!(!st.checkin_open);
    }

    #[test]
    fn bubble_shows_machine_number_and_hand_only_by_default() {
        let mut st = ClassroomState::default();
        // Mặc định: số máy + giơ tay, không chat.
        st.set_bubble(true, false, "07", false);
        assert_eq!(st.machine_number, "07");
        assert!(!st.chat_enabled);
        assert!(st.ensure_can_send_event(STUDENT_EVENT_MESSAGE).is_err());
        assert!(st.ensure_can_send_event(STUDENT_EVENT_RAISE_HAND).is_ok());
        assert!(!st.toggle_panel(), "no chat panel while chat is closed");
        assert_eq!(bubble_width(false, false), BUBBLE_MACHINE_W + BUBBLE_HAND_W);
        assert_eq!(bubble_hit(50, false, false), BubbleHit::MachineNumber);
        assert_eq!(bubble_hit(120, false, false), BubbleHit::HandButton);
        assert_eq!(bubble_hit(250, false, false), BubbleHit::MachineNumber);

        // Giáo viên mở chat: panel + ô nhắn dùng được.
        st.set_bubble(true, false, "07", true);
        assert!(st.ensure_can_send_event(STUDENT_EVENT_MESSAGE).is_ok());
        assert!(st.toggle_panel() && st.panel_open);
        assert_eq!(bubble_hit(250, true, false), BubbleHit::ChatButton);

        // Giáo viên đóng chat: khóa nhắn tin ngay, panel chat đóng.
        st.set_bubble(true, false, "07", false);
        assert!(!st.panel_open);
        assert!(st.ensure_can_send_event(STUDENT_EVENT_MESSAGE).is_err());
        // Giơ tay vẫn luôn dùng được.
        assert!(st.ensure_can_send_event(STUDENT_EVENT_RAISE_HAND).is_ok());
    }

    #[test]
    fn hand_button_toggles_raise_and_lower() {
        let mut st = ClassroomState::default();
        st.set_bubble(true, true, "12", false);
        assert_eq!(st.next_hand_event_kind(), STUDENT_EVENT_RAISE_HAND);
        st.mark_hand_event_sent(STUDENT_EVENT_RAISE_HAND);
        assert!(st.hand_raised);
        assert_eq!(st.next_hand_event_kind(), STUDENT_EVENT_CLEAR);
        st.mark_hand_event_sent(STUDENT_EVENT_CLEAR);
        assert!(!st.hand_raised);
    }

    #[test]
    fn hand_ack_lowers_hand_silently_without_panel() {
        let mut st = ClassroomState::default();
        st.set_bubble(true, false, "07", false);
        st.mark_hand_event_sent(STUDENT_EVENT_RAISE_HAND);
        assert!(st.hand_raised);
        // Exact hand-clear confirmation from the teacher side.
        assert!(st.show_message(
            "Giáo viên đã ghi nhận",
            "Thầy/cô đã ghi nhận yêu cầu của em."
        ));
        assert!(!st.hand_raised, "ack lowers the hand");
        assert!(!st.panel_open, "ack must not open the exchange panel");
        assert!(!st.panel_bring_front);
        assert!(!st.message_from_teacher);
        // A normal teacher message still opens the panel.
        assert!(!st.show_message("Thầy nhắc", "Em mở bài 3 nhé"));
        assert!(st.panel_open && st.message_from_teacher);
        // A message merely mentioning the words is not swallowed.
        assert!(!is_hand_ack_message(
            "Thông báo",
            "Thầy đã ghi nhận danh sách lớp"
        ));
    }

    #[test]
    fn hand_polygon_fits_hand_cell() {
        let cx = BUBBLE_MACHINE_W + BUBBLE_HAND_W / 2;
        let points = hand_polygon(cx);
        assert_eq!(points.len(), 22);
        for (x, y) in points {
            assert!(
                (BUBBLE_MACHINE_W..BUBBLE_MACHINE_W + BUBBLE_HAND_W).contains(&x),
                "x={x}"
            );
            assert!((0..40).contains(&y), "y={y}");
        }
        // Middle finger is the highest point; thumb sticks out left.
        assert_eq!(points.iter().map(|(_, y)| *y).min(), Some(2));
        assert!(points.iter().map(|(x, _)| *x).min().unwrap() < cx - 15);
    }

    #[test]
    fn bubble_lock_blocks_collapse_and_teacher_disable_hides_panel() {
        let mut st = ClassroomState::default();
        st.set_bubble(true, true, "07", true);
        assert!(st.bubble_enabled && st.bubble_locked);
        assert!(
            st.collapse_bubble().is_err(),
            "locked bubble cannot collapse"
        );
        assert!(!st.bubble_collapsed);

        st.set_bubble(true, false, "", true);
        assert_eq!(st.machine_number, DEFAULT_MACHINE_NUMBER);
        assert!(st.toggle_panel());
        assert!(st.panel_open);
        st.collapse_bubble().unwrap();
        assert!(st.bubble_collapsed && !st.panel_open);
        assert_eq!(bubble_hit(10, true, true), BubbleHit::Collapsed);
        st.expand_bubble();
        assert!(!st.bubble_collapsed);

        st.show_message("Thầy trả lời", "Em thử lại bước 2 nhé");
        assert!(st.panel_open && st.message_from_teacher && st.panel_bring_front);
        // Đóng chat khi panel thông báo đang mở: panel vẫn hiện, nhắn bị khóa.
        st.set_bubble(true, false, "07", false);
        assert!(st.panel_open && st.message_from_teacher);
        assert!(st.ensure_can_send_event(STUDENT_EVENT_MESSAGE).is_err());
        st.set_bubble(false, false, "", false);
        assert!(!st.bubble_enabled && !st.panel_open && !st.message_from_teacher);
        assert!(!st.chat_enabled);
    }

    #[test]
    fn disconnect_reset_hides_everything() {
        let mut st = ClassroomState::default();
        st.request_checkin("x");
        st.set_bubble(true, true, "07", true);
        st.show_message("t", "nội dung");
        st.reset_for_disconnect();
        assert!(!st.checkin_open && !st.bubble_enabled && !st.panel_open);
    }

    #[test]
    fn zorder_plan_lock_demotes_and_unlock_restores_focus() {
        let mut tracker = ScreenLockTracker::default();
        assert_eq!(tracker.observe(false), ScreenLockTransition::None);
        // Vừa khóa: hạ mọi cửa sổ, không topmost/focus giành overlay.
        assert_eq!(tracker.observe(true), ScreenLockTransition::JustLocked);
        let plan = classroom_zorder_plan(
            ScreenLockTransition::JustLocked,
            true,
            true,
            true,
            true,
            true,
            ClassroomOverlay::default(),
        );
        assert!(plan.demote_all);
        assert!(!plan.checkin_topmost && !plan.checkin_focus);
        assert!(!plan.bubble_topmost && !plan.panel_topmost && !plan.panel_focus);
        // Vừa mở khóa, điểm danh đang mở: khôi phục topmost+focus điểm
        // danh, bong bóng topmost, panel không giành focus.
        assert_eq!(tracker.observe(false), ScreenLockTransition::JustUnlocked);
        let plan = classroom_zorder_plan(
            ScreenLockTransition::JustUnlocked,
            false,
            true,
            true,
            true,
            true,
            ClassroomOverlay::default(),
        );
        assert!(plan.checkin_topmost && plan.checkin_foreground && plan.checkin_focus);
        assert!(plan.bubble_topmost);
        assert!(!plan.panel_topmost && !plan.panel_focus);
        // Vừa mở khóa, không điểm danh, panel chat đang mở: panel
        // topmost+foreground+focus ô nhắn.
        let plan = classroom_zorder_plan(
            ScreenLockTransition::JustUnlocked,
            false,
            false,
            true,
            true,
            true,
            ClassroomOverlay::default(),
        );
        assert!(plan.panel_topmost && plan.panel_foreground && plan.panel_focus);
        assert!(plan.bubble_topmost);
        // Định kỳ sau đó: giữ topmost nhưng không cướp focus lại.
        let plan = classroom_zorder_plan(
            ScreenLockTransition::None,
            false,
            false,
            true,
            true,
            true,
            ClassroomOverlay::default(),
        );
        assert!(plan.panel_topmost && !plan.panel_foreground && !plan.panel_focus);
        assert_eq!(tracker.observe(false), ScreenLockTransition::None);
    }

    #[test]
    fn checkin_and_bubble_demote_during_exam_or_locked_broadcast() {
        assert!(bubble_should_demote(true, false), "kiosk thi lý thuyết");
        assert!(bubble_should_demote(false, true), "chiếu khóa");
        assert!(bubble_should_demote(true, true));
        assert!(!bubble_should_demote(false, false));
        assert!(checkin_blocked_by_exam(true));
        assert!(!checkin_blocked_by_exam(false));

        let exam = ClassroomOverlay {
            exam_active: true,
            broadcast_locked: false,
        };
        let broadcast = ClassroomOverlay {
            exam_active: false,
            broadcast_locked: true,
        };

        // Ca biên v1.7.3: phiếu điểm danh mở sẵn (chưa nộp) rồi giáo
        // viên bật Chiếu khóa Chế độ 1. Phiếu phải ẩn xuống dưới màn
        // hình chiếu, tuyệt đối không topmost/foreground/focus tranh
        // hộp mật khẩu khẩn cấp; panel đang mở cũng ẩn, bong bóng hạ.
        let plan = classroom_zorder_plan(
            ScreenLockTransition::None,
            false,
            true,
            true,
            true,
            true,
            broadcast,
        );
        assert!(plan.checkin_demote);
        assert!(!plan.checkin_topmost && !plan.checkin_foreground && !plan.checkin_focus);
        assert!(plan.bubble_demote && !plan.bubble_topmost);
        assert!(plan.panel_demote && !plan.panel_topmost && !plan.panel_focus);
        assert!(!plan.demote_all);

        // Phiếu mở sẵn rồi ca thi lý thuyết bắt đầu: phiếu ẩn dưới
        // kiosk, bong bóng hạ, nhưng panel chat vẫn topmost được
        // (mở panel không tính vi phạm chuyển cửa sổ) vì phiếu đang
        // ẩn không còn chiếm màn hình.
        let plan = classroom_zorder_plan(
            ScreenLockTransition::None,
            false,
            true,
            true,
            true,
            true,
            exam,
        );
        assert!(plan.checkin_demote && !plan.checkin_foreground && !plan.checkin_focus);
        assert!(plan.bubble_demote && !plan.bubble_topmost);
        assert!(!plan.panel_demote && plan.panel_topmost);

        // Khóa màn hình chồng chiếu khóa: mở khóa màn hình xong
        // phiếu vẫn ẩn theo chiếu, không hiện lại sớm.
        let plan = classroom_zorder_plan(
            ScreenLockTransition::JustUnlocked,
            true,
            true,
            true,
            true,
            true,
            broadcast,
        );
        assert!(plan.demote_all && plan.checkin_demote && plan.panel_demote);
        assert!(!plan.checkin_focus && !plan.panel_focus);

        // Hết thi/chiếu: phiếu còn mở dở khôi phục topmost +
        // foreground như thường (apply_sync/timer hiện lại và đặt
        // focus vào ô chưa nhập, nội dung đã nhập giữ trong ô).
        let plan = classroom_zorder_plan(
            ScreenLockTransition::None,
            false,
            true,
            true,
            true,
            true,
            ClassroomOverlay::default(),
        );
        assert!(!plan.checkin_demote && plan.checkin_topmost && plan.checkin_foreground);
        assert!(!plan.bubble_demote && plan.bubble_topmost);
        assert!(!plan.panel_demote && !plan.panel_topmost);
    }

    #[test]
    fn unlock_restore_gate_grants_each_window_once() {
        let mut gate = UnlockRestoreGate::default();
        assert_eq!(gate.observe(false), ScreenLockTransition::None);
        assert!(!gate.take_checkin_restore(true));
        assert!(!gate.take_panel_restore(true));

        assert_eq!(gate.observe(true), ScreenLockTransition::JustLocked);
        assert_eq!(gate.observe(false), ScreenLockTransition::JustUnlocked);
        // Ba nơi quan sát cùng hỏi: điểm danh chỉ được khôi phục
        // một lần, panel một lần, không giật focus trùng.
        assert!(gate.take_checkin_restore(true));
        assert!(!gate.take_checkin_restore(true));
        assert!(gate.take_panel_restore(true));
        assert!(!gate.take_panel_restore(true));
        assert_eq!(gate.observe(false), ScreenLockTransition::None);
        assert!(!gate.take_checkin_restore(true));

        // Cửa sổ đang đóng lúc mở khóa: pending bị hủy, mở cửa sổ
        // sau đó không bị focus bất ngờ từ lần mở khóa cũ.
        assert_eq!(gate.observe(true), ScreenLockTransition::JustLocked);
        assert_eq!(gate.observe(false), ScreenLockTransition::JustUnlocked);
        assert!(!gate.take_checkin_restore(false));
        assert!(!gate.take_checkin_restore(true));
        // Khóa lại trước khi ai lấy pending panel: pending bị xóa.
        assert_eq!(gate.observe(true), ScreenLockTransition::JustLocked);
        assert!(!gate.take_panel_restore(true));
        assert_eq!(gate.observe(false), ScreenLockTransition::JustUnlocked);
        assert!(gate.take_panel_restore(true), "mở khóa mới cấp lại pending");
    }
}
