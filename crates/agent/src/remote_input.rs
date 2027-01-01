//! Điều khiển chuột/bàn phím từ xa (TeacherPacket::RemoteInput) bằng
//! `SendInput` trên Windows. Phần kiểm tra/kế hoạch là logic thuần, test được
//! trên mọi nền tảng; chỉ bước thực thi mới chạm Win32.
//!
//! Quy ước:
//! - kind: 1=move, 2=button down, 3=button up, 4=wheel, 5=key down,
//!   6=key up, 7=text Unicode.
//! - x/y: permille 0..=1000 trên toàn bộ màn hình ảo (virtual screen, gồm mọi
//!   màn hình phụ), quy đổi sang tọa độ tuyệt đối 0..=65535 của
//!   MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK.
//! - button: 0=trái, 1=phải, 2=giữa.
//! - wheel: |wheel| <= 10 được hiểu là số nấc (notch, nhân WHEEL_DELTA=120);
//!   giá trị lớn hơn được hiểu là delta thô của Windows. Dương = cuộn lên.
//! - key_code: Windows virtual-key. modifiers bit0=Shift, bit1=Ctrl,
//!   bit2=Alt, bit3=Win. Key-down nhấn modifiers trước rồi nhấn phím và KHÔNG
//!   tự nhả: giáo viên gửi key-up (kèm cùng modifiers) để nhả phím rồi nhả
//!   modifiers theo thứ tự ngược. Nhờ vậy tổ hợp giữ phím (vd. giữ Ctrl rồi
//!   bấm chuột) hoạt động đúng.
//! - Move (request_id=0) không ack để tránh ngập hàng đợi; các kind còn lại
//!   ack khi request_id != 0.
//! - Khi màn hình đang khóa (overlay khóa của QLPM-AI) mọi RemoteInput bị từ
//!   chối: SendInput vào overlay khóa vừa vô ích vừa có thể rò rỉ thao tác
//!   xuống ứng dụng bên dưới khi mở khóa. Ack (nếu có) nêu rõ lý do.

use qlpm_common::wire::{
    MAX_REMOTE_INPUT_TEXT_CHARS, REMOTE_INPUT_BUTTON_DOWN, REMOTE_INPUT_BUTTON_UP,
    REMOTE_INPUT_KEY_DOWN, REMOTE_INPUT_KEY_UP, REMOTE_INPUT_MOVE, REMOTE_INPUT_TEXT,
    REMOTE_INPUT_WHEEL,
};

pub const MOD_SHIFT: u8 = 0x01;
pub const MOD_CTRL: u8 = 0x02;
pub const MOD_ALT: u8 = 0x04;
pub const MOD_WIN: u8 = 0x08;

const WHEEL_DELTA: i32 = 120;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteInputPlan {
    Move {
        nx: i32,
        ny: i32,
    },
    Button {
        nx: i32,
        ny: i32,
        button: u8,
        down: bool,
    },
    Wheel {
        nx: i32,
        ny: i32,
        delta: i32,
    },
    Key {
        key_code: u16,
        down: bool,
        modifiers: u8,
    },
    Text {
        text: String,
    },
}

impl RemoteInputPlan {
    pub fn summary(&self) -> String {
        match self {
            Self::Move { .. } => "Đã di chuyển chuột từ xa".to_string(),
            Self::Button { button, down, .. } => format!(
                "Đã {} nút chuột {} từ xa",
                if *down { "nhấn" } else { "nhả" },
                ["trái", "phải", "giữa"][*button as usize]
            ),
            Self::Wheel { delta, .. } => format!("Đã cuộn chuột từ xa (delta {delta})"),
            Self::Key {
                key_code,
                down,
                modifiers,
            } => format!(
                "Đã {} phím VK 0x{key_code:02X} từ xa (modifiers 0x{modifiers:02X})",
                if *down { "nhấn" } else { "nhả" }
            ),
            Self::Text { text } => {
                format!("Đã gõ {} ký tự từ xa", text.chars().count())
            }
        }
    }
}

/// Trạng thái phím/nút đang bị giữ bởi điều khiển từ xa. Key-down
/// không tự nhả nên phải nhớ cả phím thường (không chỉ modifiers/nút
/// chuột): khóa màn hình/mất phiên giữa chừng mà không thả thì phím
/// thường kẹt lặp dưới overlay khóa.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct HeldInputs {
    pub keys: std::collections::BTreeSet<u16>,
    pub buttons: std::collections::BTreeSet<u8>,
    pub modifiers: u8,
}

impl HeldInputs {
    /// Ghi nhận một kế hoạch đã gửi. `fully_sent=false` (SendInput gửi
    /// một phần): kế hoạch nhấn vẫn coi như đang giữ (thà thả thừa),
    /// kế hoạch nhả thì giữ nguyên trạng thái cũ.
    pub fn note_plan(&mut self, plan: &RemoteInputPlan, fully_sent: bool) {
        match plan {
            RemoteInputPlan::Button { button, down, .. } => {
                if *down {
                    self.buttons.insert(*button);
                } else if fully_sent {
                    self.buttons.remove(button);
                }
            }
            RemoteInputPlan::Key {
                key_code,
                down,
                modifiers,
            } => {
                if *down {
                    self.keys.insert(*key_code);
                    self.modifiers |= modifiers;
                } else if fully_sent {
                    self.keys.remove(key_code);
                    self.modifiers &= !modifiers;
                }
            }
            _ => {}
        }
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.buttons.is_empty() && self.modifiers == 0
    }
}

/// Danh sách VK cần nhả khi thả mọi phím đang giữ: phím thường đang
/// giữ trước, rồi phím bổ trợ cả trái lẫn phải (RShift/RCtrl/RAlt/
/// RWin) và dạng chung. Chỉ nhả dạng chung/trái như trước không thả
/// được phím phải giáo viên đã nhấn qua key_code (0xA1/0xA3/0xA5/
/// 0x5C), học sinh bị kẹt Ctrl/Alt phải dưới overlay khóa.
pub fn release_key_vks(held: &HeldInputs) -> Vec<u16> {
    const MODIFIER_VKS: [u16; 11] = [
        0xA1, // VK_RSHIFT
        0xA0, // VK_LSHIFT
        0x10, // VK_SHIFT
        0xA3, // VK_RCONTROL
        0xA2, // VK_LCONTROL
        0x11, // VK_CONTROL
        0xA5, // VK_RMENU (RAlt)
        0xA4, // VK_LMENU (LAlt)
        0x12, // VK_MENU
        0x5C, // VK_RWIN
        0x5B, // VK_LWIN
    ];
    let mut vks: Vec<u16> = Vec::new();
    for vk in held.keys.iter().copied().chain(MODIFIER_VKS) {
        if !vks.contains(&vk) {
            vks.push(vk);
        }
    }
    vks
}

static HELD_INPUTS: std::sync::Mutex<Option<HeldInputs>> = std::sync::Mutex::new(None);
static INPUT_EXEC_LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();

fn input_exec_lock() -> &'static std::sync::Mutex<()> {
    INPUT_EXEC_LOCK.get_or_init(|| std::sync::Mutex::new(()))
}

#[cfg_attr(not(windows), allow(dead_code))]
fn note_plan_sent(plan: &RemoteInputPlan, fully_sent: bool) {
    if let Ok(mut slot) = HELD_INPUTS.lock() {
        slot.get_or_insert_with(HeldInputs::default)
            .note_plan(plan, fully_sent);
    }
}

fn take_held_inputs() -> HeldInputs {
    HELD_INPUTS
        .lock()
        .ok()
        .and_then(|mut slot| slot.take())
        .unwrap_or_default()
}

/// Lấy trạng thái đang giữ chỉ khi thật có phím/nút/modifier của
/// điều khiển từ xa đang giữ; rỗng thì `None` và giữ nguyên slot
/// (logic thuần trên slot để test không đụng trạng thái toàn cục).
fn take_held_if_any(slot: &mut Option<HeldInputs>) -> Option<HeldInputs> {
    match slot.as_ref() {
        Some(held) if !held.is_empty() => slot.take(),
        _ => None,
    }
}

fn take_held_inputs_if_any() -> Option<HeldInputs> {
    let mut slot = HELD_INPUTS.lock().ok()?;
    take_held_if_any(&mut slot)
}

/// Màn hình có coi là đang khóa cho điều khiển từ xa không: trạng
/// thái mong muốn (`desired`, đặt đồng bộ ngay khi giáo viên/
/// SafeGuard ra lệnh khóa) HOẶC overlay thật đang hiện (`actual`,
/// báo cáo bất đồng bộ từ luồng UI). Chỉ xét `actual` thì gói
/// RemoteInput tới trong khoảng desired đã khóa mà overlay chưa
/// kịp hiện vẫn chui qua `SendInput` xuống ứng dụng bên dưới.
pub fn screen_locked_for_remote(desired_locked: bool, actual_locked: bool) -> bool {
    desired_locked || actual_locked
}

/// Move không ack (tránh ngập); còn lại ack khi giáo viên cấp request_id.
pub fn ack_needed(kind: u8, request_id: u64) -> bool {
    kind != REMOTE_INPUT_MOVE && request_id != 0
}

/// Permille 0..=1000 -> tọa độ tuyệt đối SendInput 0..=65535 (làm tròn).
pub fn permille_to_absolute(permille: u16) -> i32 {
    ((permille.min(1000) as i32) * 65_535 + 500) / 1000
}

/// Chuẩn hóa wheel: nấc nhỏ nhân WHEEL_DELTA, delta thô giữ nguyên.
pub fn normalize_wheel(wheel: i16) -> i32 {
    let w = wheel as i32;
    if w != 0 && w.abs() <= 10 {
        w * WHEEL_DELTA
    } else {
        w
    }
}

/// Phím cần KEYEVENTF_EXTENDEDKEY (phím điều hướng/cụm phím phải...).
pub fn is_extended_key(vk: u16) -> bool {
    matches!(
        vk,
        0x21..=0x28 // PgUp PgDn End Home Left Up Right Down
        | 0x2C..=0x2E // PrintScreen Insert Delete
        | 0x5B | 0x5C // LWin RWin
        | 0x6F // Numpad divide
        | 0x90 // NumLock
        | 0xA3 | 0xA5 // RCtrl RAlt
    )
}

#[allow(clippy::too_many_arguments)]
pub fn plan_remote_input(
    kind: u8,
    x: u16,
    y: u16,
    button: u8,
    wheel: i16,
    key_code: u16,
    modifiers: u8,
    text: &str,
) -> Result<RemoteInputPlan, String> {
    if modifiers & !(MOD_SHIFT | MOD_CTRL | MOD_ALT | MOD_WIN) != 0 {
        return Err(format!(
            "RemoteInput.modifiers không hợp lệ: {modifiers:#04x}"
        ));
    }
    let mouse_coords = |x: u16, y: u16| -> Result<(i32, i32), String> {
        if x > 1000 || y > 1000 {
            return Err(format!(
                "RemoteInput tọa độ permille ngoài 0..=1000: x={x}, y={y}"
            ));
        }
        Ok((permille_to_absolute(x), permille_to_absolute(y)))
    };
    match kind {
        REMOTE_INPUT_MOVE => {
            let (nx, ny) = mouse_coords(x, y)?;
            Ok(RemoteInputPlan::Move { nx, ny })
        }
        REMOTE_INPUT_BUTTON_DOWN | REMOTE_INPUT_BUTTON_UP => {
            if button > 2 {
                return Err(format!("RemoteInput.button không hợp lệ: {button}"));
            }
            let (nx, ny) = mouse_coords(x, y)?;
            Ok(RemoteInputPlan::Button {
                nx,
                ny,
                button,
                down: kind == REMOTE_INPUT_BUTTON_DOWN,
            })
        }
        REMOTE_INPUT_WHEEL => {
            if wheel == 0 {
                return Err("RemoteInput.wheel bằng 0, không có gì để cuộn".to_string());
            }
            let (nx, ny) = mouse_coords(x, y)?;
            Ok(RemoteInputPlan::Wheel {
                nx,
                ny,
                delta: normalize_wheel(wheel),
            })
        }
        REMOTE_INPUT_KEY_DOWN | REMOTE_INPUT_KEY_UP => {
            if key_code == 0 || key_code > 0xFF {
                return Err(format!(
                    "RemoteInput.key_code không phải Windows VK hợp lệ: {key_code}"
                ));
            }
            Ok(RemoteInputPlan::Key {
                key_code,
                down: kind == REMOTE_INPUT_KEY_DOWN,
                modifiers,
            })
        }
        REMOTE_INPUT_TEXT => {
            if text.is_empty() {
                return Err("RemoteInput.text trống".to_string());
            }
            if text.chars().count() > MAX_REMOTE_INPUT_TEXT_CHARS {
                return Err(format!(
                    "RemoteInput.text vượt quá {MAX_REMOTE_INPUT_TEXT_CHARS} ký tự"
                ));
            }
            if text
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            {
                return Err("RemoteInput.text chứa ký tự điều khiển không cho phép".to_string());
            }
            Ok(RemoteInputPlan::Text {
                text: text.to_string(),
            })
        }
        other => Err(format!("RemoteInput.kind không hợp lệ: {other}")),
    }
}

/// Thực thi kế hoạch dưới khóa `INPUT_EXEC_LOCK`, kiểm tra lại
/// `is_locked()` ngay trong khóa để loại bỏ race với `release_all_inputs()`
/// khi SafeGuard/GV khóa màn hình đồng thời từ luồng khác.
pub fn execute_remote_input_checked<F>(
    plan: &RemoteInputPlan,
    is_locked: F,
) -> Result<String, String>
where
    F: Fn() -> bool,
{
    let _exec_guard = input_exec_lock().lock().unwrap_or_else(|e| e.into_inner());
    if is_locked() {
        // Thả phím/nút từ xa đang giữ (kể cả phím phải) trước khi
        // từ chối — nhưng CHỈ khi thật có phím/nút đang giữ. Thả vô
        // điều kiện ở mỗi gói (move tới liên tục) là spam 14
        // SendInput nhả phím, và nhả luôn Ctrl/Alt/Shift học sinh/
        // giáo viên đang giữ tay thật để bấm Ctrl+Alt+Shift+U mở
        // khóa khẩn cấp, làm tổ hợp mở khóa đứt giữa chừng.
        release_all_inputs_if_held_locked();
        return Err(
            "Từ chối điều khiển từ xa: màn hình máy học sinh đang bị khóa. \
             Giáo viên mở khóa màn hình trước rồi điều khiển lại."
                .to_string(),
        );
    }
    #[cfg(windows)]
    {
        win32::send_plan(plan)?;
        Ok(plan.summary())
    }
    #[cfg(not(windows))]
    {
        let _ = plan;
        Err("Điều khiển từ xa (SendInput) chỉ hỗ trợ trên Windows".to_string())
    }
}

/// Thực thi kế hoạch. `screen_locked` = overlay khóa QLPM-AI đang hiện:
/// từ chối mọi thao tác và nêu rõ lý do (không điều khiển khi đang khóa).
pub fn execute_remote_input(plan: &RemoteInputPlan, screen_locked: bool) -> Result<String, String> {
    execute_remote_input_checked(plan, || screen_locked)
}

fn release_all_inputs_if_held_locked() -> bool {
    let Some(held) = take_held_inputs_if_any() else {
        return false;
    };
    #[cfg(windows)]
    {
        win32::release_all(&held);
    }
    #[cfg(not(windows))]
    {
        let _ = held;
    }
    true
}

/// Nhả mọi nút chuột + phím (thường và bổ trợ) đang bị giữ bởi điều
/// khiển từ xa. Gọi khi khóa màn hình và khi phiên kết thúc để học
/// sinh không bị kẹt phím/nút chuột nếu giáo viên mất kết nối hoặc
/// khóa máy giữa chừng một tổ hợp phím.
pub fn release_all_inputs() {
    let _exec_guard = input_exec_lock().lock().unwrap_or_else(|e| e.into_inner());
    let held = take_held_inputs();
    #[cfg(windows)]
    {
        win32::release_all(&held);
    }
    #[cfg(not(windows))]
    {
        let _ = held;
    }
}

/// Như [`release_all_inputs`] nhưng chỉ gửi `SendInput` nhả phím
/// khi điều khiển từ xa thật đang giữ phím/nút/modifier. Trả
/// `true` khi đã thả. Dùng trên đường từ chối lúc đang khóa (gói
/// move tới liên tục): không có gì đang giữ thì không spam nhả
/// phím và không phá tổ hợp Ctrl+Alt+Shift+U đang giữ tay thật.
pub fn release_all_inputs_if_held() -> bool {
    let _exec_guard = input_exec_lock().lock().unwrap_or_else(|e| e.into_inner());
    release_all_inputs_if_held_locked()
}

#[cfg(windows)]
mod win32 {
    use super::{
        is_extended_key, release_key_vks, RemoteInputPlan, MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_WIN,
    };
    use std::mem::size_of;

    const INPUT_MOUSE: u32 = 0;
    const INPUT_KEYBOARD: u32 = 1;

    const MOUSEEVENTF_MOVE: u32 = 0x0001;
    const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
    const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
    const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
    const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
    const MOUSEEVENTF_MIDDLEDOWN: u32 = 0x0020;
    const MOUSEEVENTF_MIDDLEUP: u32 = 0x0040;
    const MOUSEEVENTF_WHEEL: u32 = 0x0800;
    const MOUSEEVENTF_VIRTUALDESK: u32 = 0x4000;
    const MOUSEEVENTF_ABSOLUTE: u32 = 0x8000;

    const KEYEVENTF_EXTENDEDKEY: u32 = 0x0001;
    const KEYEVENTF_KEYUP: u32 = 0x0002;
    const KEYEVENTF_UNICODE: u32 = 0x0004;

    const VK_SHIFT: u16 = 0x10;
    const VK_CONTROL: u16 = 0x11;
    const VK_MENU: u16 = 0x12;
    const VK_LWIN: u16 = 0x5B;
    const VK_TAB: u16 = 0x09;
    const VK_RETURN: u16 = 0x0D;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MouseInput {
        dx: i32,
        dy: i32,
        mouse_data: u32,
        dw_flags: u32,
        time: u32,
        dw_extra_info: usize,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct KeybdInput {
        w_vk: u16,
        w_scan: u16,
        dw_flags: u32,
        time: u32,
        dw_extra_info: usize,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct HardwareInput {
        u_msg: u32,
        w_param_l: u16,
        w_param_h: u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    union InputUnion {
        mi: MouseInput,
        ki: KeybdInput,
        hi: HardwareInput,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Input {
        input_type: u32,
        // Trên x64 union được căn 8 byte sau u32 (padding 4 byte) — repr(C)
        // tự chèn đúng như INPUT của Windows (tổng 40 byte).
        u: InputUnion,
    }

    #[link(name = "user32")]
    extern "system" {
        fn SendInput(c_inputs: u32, p_inputs: *const Input, cb_size: i32) -> u32;
        fn MapVirtualKeyW(u_code: u32, u_map_type: u32) -> u32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLastError() -> u32;
    }

    fn mouse(nx: i32, ny: i32, data: u32, flags: u32) -> Input {
        Input {
            input_type: INPUT_MOUSE,
            u: InputUnion {
                mi: MouseInput {
                    dx: nx,
                    dy: ny,
                    mouse_data: data,
                    dw_flags: flags | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        }
    }

    fn key_vk(vk: u16, down: bool) -> Input {
        // MAPVK_VK_TO_VSC = 0; scan code giúp ứng dụng đọc phím thô nhận đúng.
        let scan = unsafe { MapVirtualKeyW(vk as u32, 0) } as u16;
        let mut flags = 0u32;
        if is_extended_key(vk) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        Input {
            input_type: INPUT_KEYBOARD,
            u: InputUnion {
                ki: KeybdInput {
                    w_vk: vk,
                    w_scan: scan,
                    dw_flags: flags,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        }
    }

    fn key_unicode(unit: u16, down: bool) -> Input {
        Input {
            input_type: INPUT_KEYBOARD,
            u: InputUnion {
                ki: KeybdInput {
                    w_vk: 0,
                    w_scan: unit,
                    dw_flags: KEYEVENTF_UNICODE | if down { 0 } else { KEYEVENTF_KEYUP },
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        }
    }

    fn modifier_vks(modifiers: u8) -> Vec<u16> {
        let mut v = Vec::new();
        if modifiers & MOD_CTRL != 0 {
            v.push(VK_CONTROL);
        }
        if modifiers & MOD_ALT != 0 {
            v.push(VK_MENU);
        }
        if modifiers & MOD_SHIFT != 0 {
            v.push(VK_SHIFT);
        }
        if modifiers & MOD_WIN != 0 {
            v.push(VK_LWIN);
        }
        v
    }

    pub fn release_all(held: &super::HeldInputs) {
        // Nhả nút tại vị trí hiện tại: không dùng MOUSEEVENTF_ABSOLUTE để
        // con trỏ không nhảy về góc màn hình. Thả cả phím thường đang
        // giữ (theo dõi ở HeldInputs), không chỉ modifiers/nút chuột.
        let button_up = |flag: u32| Input {
            input_type: INPUT_MOUSE,
            u: InputUnion {
                mi: MouseInput {
                    dx: 0,
                    dy: 0,
                    mouse_data: 0,
                    dw_flags: flag,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        };
        let mut inputs = vec![
            button_up(MOUSEEVENTF_LEFTUP),
            button_up(MOUSEEVENTF_RIGHTUP),
            button_up(MOUSEEVENTF_MIDDLEUP),
        ];
        // Phím thường đang giữ + bổ trợ trái/phải/chung (release_key_vks).
        for vk in release_key_vks(held) {
            inputs.push(key_vk(vk, false));
        }
        unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                size_of::<Input>() as i32,
            );
        }
    }

    pub fn send_plan(plan: &RemoteInputPlan) -> Result<(), String> {
        let mut inputs: Vec<Input> = Vec::new();
        match plan {
            RemoteInputPlan::Move { nx, ny } => {
                inputs.push(mouse(*nx, *ny, 0, MOUSEEVENTF_MOVE));
            }
            RemoteInputPlan::Button {
                nx,
                ny,
                button,
                down,
            } => {
                // Di chuyển tới đúng điểm trước, rồi nhấn/nhả tại điểm đó.
                inputs.push(mouse(*nx, *ny, 0, MOUSEEVENTF_MOVE));
                let flag = match (button, down) {
                    (0, true) => MOUSEEVENTF_LEFTDOWN,
                    (0, false) => MOUSEEVENTF_LEFTUP,
                    (1, true) => MOUSEEVENTF_RIGHTDOWN,
                    (1, false) => MOUSEEVENTF_RIGHTUP,
                    (_, true) => MOUSEEVENTF_MIDDLEDOWN,
                    (_, false) => MOUSEEVENTF_MIDDLEUP,
                };
                inputs.push(mouse(*nx, *ny, 0, flag));
            }
            RemoteInputPlan::Wheel { nx, ny, delta } => {
                inputs.push(mouse(*nx, *ny, 0, MOUSEEVENTF_MOVE));
                inputs.push(mouse(*nx, *ny, *delta as u32, MOUSEEVENTF_WHEEL));
            }
            RemoteInputPlan::Key {
                key_code,
                down,
                modifiers,
            } => {
                let mods = modifier_vks(*modifiers);
                if *down {
                    for vk in &mods {
                        inputs.push(key_vk(*vk, true));
                    }
                    inputs.push(key_vk(*key_code, true));
                } else {
                    inputs.push(key_vk(*key_code, false));
                    for vk in mods.iter().rev() {
                        inputs.push(key_vk(*vk, false));
                    }
                }
            }
            RemoteInputPlan::Text { text } => {
                let mut chars = text.chars().peekable();
                while let Some(c) = chars.next() {
                    match c {
                        '\r' => {
                            if chars.peek() == Some(&'\n') {
                                chars.next();
                            }
                            inputs.push(key_vk(VK_RETURN, true));
                            inputs.push(key_vk(VK_RETURN, false));
                        }
                        '\n' => {
                            inputs.push(key_vk(VK_RETURN, true));
                            inputs.push(key_vk(VK_RETURN, false));
                        }
                        '\t' => {
                            inputs.push(key_vk(VK_TAB, true));
                            inputs.push(key_vk(VK_TAB, false));
                        }
                        _ => {
                            // Unicode trực tiếp (kể cả cặp surrogate cho emoji):
                            // không phụ thuộc layout bàn phím/IME của học sinh.
                            let mut buf = [0u16; 2];
                            for unit in c.encode_utf16(&mut buf) {
                                inputs.push(key_unicode(*unit, true));
                                inputs.push(key_unicode(*unit, false));
                            }
                        }
                    }
                }
            }
        }
        if inputs.is_empty() {
            return Ok(());
        }
        let sent = unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                size_of::<Input>() as i32,
            )
        };
        super::note_plan_sent(plan, sent as usize == inputs.len());
        if sent as usize != inputs.len() {
            let err = unsafe { GetLastError() };
            return Err(format!(
                "SendInput chỉ gửi được {sent}/{} thao tác (mã lỗi Windows {err}). \
                 Có thể do cửa sổ đích chạy quyền cao hơn (UIPI) hoặc màn hình đang ở desktop bảo mật.",
                inputs.len()
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permille_mapping_corners_and_center() {
        assert_eq!(permille_to_absolute(0), 0);
        assert_eq!(permille_to_absolute(1000), 65_535);
        assert_eq!(permille_to_absolute(500), 32_768);
        assert_eq!(permille_to_absolute(2000), 65_535, "clamped defensively");
    }

    #[test]
    fn plan_validates_each_kind() {
        assert_eq!(
            plan_remote_input(1, 500, 250, 0, 0, 0, 0, "").unwrap(),
            RemoteInputPlan::Move {
                nx: 32_768,
                ny: 16_384
            }
        );
        assert!(matches!(
            plan_remote_input(2, 0, 1000, 1, 0, 0, 0, "").unwrap(),
            RemoteInputPlan::Button {
                button: 1,
                down: true,
                ..
            }
        ));
        assert!(plan_remote_input(2, 0, 0, 3, 0, 0, 0, "").is_err());
        assert!(plan_remote_input(1, 1001, 0, 0, 0, 0, 0, "").is_err());
        assert!(plan_remote_input(4, 0, 0, 0, 0, 0, 0, "").is_err());
        assert_eq!(
            plan_remote_input(4, 0, 0, 0, -3, 0, 0, "").unwrap(),
            RemoteInputPlan::Wheel {
                nx: 0,
                ny: 0,
                delta: -360
            }
        );
        assert_eq!(
            plan_remote_input(4, 0, 0, 0, 120, 0, 0, "").unwrap(),
            RemoteInputPlan::Wheel {
                nx: 0,
                ny: 0,
                delta: 120
            }
        );
        assert!(plan_remote_input(5, 0, 0, 0, 0, 0, 0, "").is_err());
        assert!(plan_remote_input(5, 0, 0, 0, 0, 0x100, 0, "").is_err());
        assert!(plan_remote_input(5, 0, 0, 0, 0, 65, 0x10, "").is_err());
        assert!(matches!(
            plan_remote_input(6, 0, 0, 0, 0, 0x0D, MOD_CTRL, "").unwrap(),
            RemoteInputPlan::Key {
                key_code: 0x0D,
                down: false,
                modifiers: MOD_CTRL
            }
        ));
        assert!(plan_remote_input(7, 0, 0, 0, 0, 0, 0, "").is_err());
        assert!(plan_remote_input(7, 0, 0, 0, 0, 0, 0, "a\u{7}b").is_err());
        assert!(plan_remote_input(7, 0, 0, 0, 0, 0, 0, "dòng 1\ndòng 2").is_ok());
        assert!(plan_remote_input(9, 0, 0, 0, 0, 0, 0, "").is_err());
    }

    #[test]
    fn ack_policy_move_never_acks() {
        assert!(!ack_needed(REMOTE_INPUT_MOVE, 0));
        assert!(!ack_needed(REMOTE_INPUT_MOVE, 42));
        assert!(ack_needed(REMOTE_INPUT_BUTTON_DOWN, 42));
        assert!(ack_needed(REMOTE_INPUT_TEXT, 42));
        assert!(!ack_needed(REMOTE_INPUT_KEY_DOWN, 0));
    }

    #[test]
    fn locked_screen_refuses_with_clear_reason() {
        let plan = plan_remote_input(2, 500, 500, 0, 0, 0, 0, "").unwrap();
        let err = execute_remote_input(&plan, true).unwrap_err();
        assert!(err.contains("đang bị khóa"), "{err}");
    }

    #[test]
    fn locked_release_only_when_something_held() {
        // Không giữ gì: không thả (không spam SendInput nhả phím ở
        // mỗi gói move, không đứt Ctrl+Alt+Shift+U giữ tay thật).
        let mut slot: Option<HeldInputs> = None;
        assert_eq!(take_held_if_any(&mut slot), None);
        let mut slot = Some(HeldInputs::default());
        assert_eq!(take_held_if_any(&mut slot), None);
        assert!(slot.is_some(), "rỗng thì giữ nguyên slot");

        // Đang giữ phím/modifier/nút: thả đúng một lần rồi thôi.
        for plan in [
            RemoteInputPlan::Key {
                key_code: 0x41,
                down: true,
                modifiers: MOD_CTRL,
            },
            RemoteInputPlan::Button {
                nx: 0,
                ny: 0,
                button: 0,
                down: true,
            },
        ] {
            let mut held = HeldInputs::default();
            held.note_plan(&plan, true);
            assert!(!held.is_empty());
            let mut slot = Some(held);
            assert!(take_held_if_any(&mut slot).is_some());
            assert_eq!(
                take_held_if_any(&mut slot),
                None,
                "gói move sau không thả lại"
            );
        }
        // Chỉ modifier đang giữ cũng phải thả.
        let mut slot = Some(HeldInputs {
            modifiers: MOD_ALT,
            ..Default::default()
        });
        assert!(take_held_if_any(&mut slot).is_some());
    }

    #[test]
    fn remote_lock_check_uses_desired_or_actual() {
        // SafeGuard/giáo viên vừa ra lệnh khóa (desired) nhưng
        // overlay chưa kịp hiện (actual=false): vẫn từ chối.
        assert!(screen_locked_for_remote(true, false));
        assert!(screen_locked_for_remote(false, true));
        assert!(screen_locked_for_remote(true, true));
        assert!(!screen_locked_for_remote(false, false));
    }

    #[test]
    fn extended_keys_marked() {
        assert!(is_extended_key(0x25)); // Left arrow
        assert!(is_extended_key(0x2E)); // Delete
        assert!(!is_extended_key(0x41)); // A
        assert!(!is_extended_key(0x0D)); // Enter
    }

    #[test]
    fn held_inputs_tracks_ordinary_keys_and_buttons() {
        let mut held = HeldInputs::default();
        held.note_plan(
            &RemoteInputPlan::Key {
                key_code: 0x41,
                down: true,
                modifiers: MOD_CTRL,
            },
            true,
        );
        held.note_plan(
            &RemoteInputPlan::Button {
                nx: 0,
                ny: 0,
                button: 0,
                down: true,
            },
            true,
        );
        assert!(held.keys.contains(&0x41));
        assert!(held.buttons.contains(&0));
        assert_eq!(held.modifiers, MOD_CTRL);
        // Nhả gửi một phần: vẫn coi như đang giữ để thả lại khi khóa.
        held.note_plan(
            &RemoteInputPlan::Key {
                key_code: 0x41,
                down: false,
                modifiers: MOD_CTRL,
            },
            false,
        );
        assert!(held.keys.contains(&0x41));
        held.note_plan(
            &RemoteInputPlan::Key {
                key_code: 0x41,
                down: false,
                modifiers: MOD_CTRL,
            },
            true,
        );
        assert!(held.keys.is_empty() && held.modifiers == 0);
    }

    #[test]
    fn release_includes_right_side_modifier_keys() {
        let mut held = HeldInputs::default();
        held.note_plan(
            &RemoteInputPlan::Key {
                key_code: 0xA3, // RCtrl
                down: true,
                modifiers: MOD_CTRL,
            },
            true,
        );
        held.note_plan(
            &RemoteInputPlan::Key {
                key_code: 0x41,
                down: true,
                modifiers: 0,
            },
            true,
        );
        let vks = release_key_vks(&held);
        for right in [0xA1u16, 0xA3, 0xA5, 0x5C] {
            assert!(
                vks.contains(&right),
                "thiếu phím phải 0x{right:02X}: {vks:?}"
            );
        }
        for left_or_generic in [0xA0u16, 0xA2, 0xA4, 0x5B, 0x10, 0x11, 0x12, 0x41] {
            assert!(
                vks.contains(&left_or_generic),
                "thiếu 0x{left_or_generic:02X}"
            );
        }
        // Không trùng lặp.
        let mut deduped = vks.clone();
        deduped.sort_unstable();
        deduped.dedup();
        assert_eq!(deduped.len(), vks.len());
        // Kể cả khi không theo dõi được phím nào, phím phải vẫn được thả.
        let vks = release_key_vks(&HeldInputs::default());
        assert!(vks.contains(&0xA3) && vks.contains(&0xA5));
    }

    #[test]
    fn checked_remote_input_releases_held_when_locked_without_deadlock() {
        let mut held = HeldInputs::default();
        held.note_plan(
            &RemoteInputPlan::Key {
                key_code: 0x41,
                down: true,
                modifiers: MOD_CTRL,
            },
            true,
        );
        if let Ok(mut slot) = HELD_INPUTS.lock() {
            *slot = Some(held);
        }
        let move_plan = RemoteInputPlan::Move { nx: 100, ny: 100 };
        let err = execute_remote_input_checked(&move_plan, || true).unwrap_err();
        assert!(err.contains("đang bị khóa"), "{err}");
        assert!(take_held_inputs_if_any().is_none());
        assert!(!release_all_inputs_if_held());
    }
}
