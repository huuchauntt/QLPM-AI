use super::*;

/// Explicit action targets: `targets=all` or a list of machine ids.
pub(super) enum ParsedTargets {
    All,
    List(Vec<String>),
}

impl ParsedTargets {
    /// `None` for all-stations helpers in lan_server.
    pub(super) fn as_option(&self) -> Option<&[String]> {
        match self {
            ParsedTargets::All => None,
            ParsedTargets::List(ids) => Some(ids),
        }
    }
}

pub(super) fn parse_targets(query: Option<&str>) -> Result<ParsedTargets, ActionError> {
    // Targets are mandatory and explicit: only `targets=all` means the whole
    // room. Missing/empty targets are a client error, never "everyone".
    let raw_targets =
        query.and_then(|q| query_param(q, "targets").or_else(|| query_param(q, "target")));
    let Some(raw_targets) = raw_targets else {
        return Err(ActionError::bad_request(
            "Missing required query parameter: targets (use targets=all for the whole room)",
        ));
    };
    let targets: Vec<String> = raw_targets
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect();
    if targets.is_empty() {
        return Err(ActionError::bad_request(
            "Empty targets: use targets=all for the whole room or list machine ids",
        ));
    }
    if targets.len() == 1 && targets[0].eq_ignore_ascii_case("all") {
        return Ok(ParsedTargets::All);
    }
    if targets.iter().any(|t| t.eq_ignore_ascii_case("all")) {
        return Err(ActionError::bad_request(
            "targets=all must not be combined with machine ids",
        ));
    }
    if let Some(invalid) = targets.iter().find(|t| !validate_machine_id(t)) {
        return Err(ActionError::bad_request(format!(
            "Invalid machine_id in targets: {invalid}"
        )));
    }
    Ok(ParsedTargets::List(targets))
}

pub(super) fn dispatch_packet(
    server: &TeacherServerHandle,
    query: Option<&str>,
    packet: &TeacherPacket,
) -> Result<crate::lan_server::DispatchReport, ActionError> {
    // Mọi lệnh qua đây (máy giáo viên lẫn điện thoại LAN, cùng một
    // handler) đều qua bảng quy tắc ca kiểm tra ở máy chủ: đích chỉ
    // định có máy thuộc ca thì chặn hẳn, cả lớp bỏ qua + báo máy.
    match parse_targets(query)? {
        ParsedTargets::All => server
            .send_to_all_report(packet)
            .map_err(ActionError::from_dispatch),
        ParsedTargets::List(targets) => server
            .send_to_targets_report(&targets, packet)
            .map_err(ActionError::from_dispatch),
    }
}

pub(super) fn packet_request_id(packet: &TeacherPacket) -> u64 {
    match packet {
        TeacherPacket::RemoteInput { request_id, .. }
        | TeacherPacket::SetBubble { request_id, .. }
        | TeacherPacket::ShowMessage { request_id, .. }
        | TeacherPacket::CancelCheckIn { request_id } => *request_id,
        _ => 0,
    }
}

pub(super) fn parse_bool_param(query: Option<&str>, key: &str) -> Result<Option<bool>, String> {
    match query
        .and_then(|q| query_param(q, key))
        .map(|v| v.trim().to_ascii_lowercase())
        .as_deref()
    {
        None => Ok(None),
        Some("1" | "true" | "yes" | "on") => Ok(Some(true)),
        Some("0" | "false" | "no" | "off") => Ok(Some(false)),
        Some(_) => Err(format!("Invalid query parameter: {key}=true|false")),
    }
}

/// Trường `audio` của `POST /api/broadcast/start`: thiếu trường thì
/// mặc định tắt tiếng (client cũ không gửi vẫn chiếu hình như trước);
/// chấp nhận bool JSON (`true`/`false` qua parse_flat_json) và dạng
/// chuỗi/query `1/0/yes/no/on/off`. Giá trị lạ báo lỗi rõ thay vì đoán.
pub(super) fn parse_broadcast_audio(raw: Option<&str>) -> Result<bool, String> {
    match raw.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") => Ok(false),
        Some("1" | "true" | "yes" | "on") => Ok(true),
        Some("0" | "false" | "no" | "off") => Ok(false),
        Some(_) => Err(
            "Tham số audio phải là true hoặc false (âm thanh kèm hình chiếu, mặc định tắt)."
                .to_string(),
        ),
    }
}

pub(super) fn parse_u16_param(query: Option<&str>, key: &str) -> Result<Option<u16>, String> {
    match query.and_then(|q| query_param(q, key)) {
        None => Ok(None),
        Some(raw) => raw
            .trim()
            .parse::<u16>()
            .map(Some)
            .map_err(|_| format!("Invalid query parameter: {key} must be an integer 0..=65535")),
    }
}

pub(super) fn check_text_len(field: &str, text: &str, max_chars: usize) -> Result<(), String> {
    if text.chars().count() > max_chars {
        return Err(format!(
            "Query parameter {field} exceeds {max_chars} characters"
        ));
    }
    Ok(())
}

/// Build a validated RemoteInput packet from query parameters.
/// kind: 1=move (request_id forced to 0), 2/3=button down/up, 4=wheel,
/// 5/6=key down/up, 7=text. x/y are permille 0..=1000, button 0..=2,
/// modifiers is a 4-bit mask (Shift/Ctrl/Alt/Win).
pub(super) fn build_remote_input_packet(
    query: Option<&str>,
    request_id: u64,
) -> Result<TeacherPacket, String> {
    let kind = parse_u16_param(query, "kind")?
        .ok_or_else(|| "Missing required query parameter: kind (1..7)".to_string())?;
    if !(REMOTE_INPUT_MOVE as u16..=REMOTE_INPUT_TEXT as u16).contains(&kind) {
        return Err("Invalid query parameter: kind must be 1..7".to_string());
    }
    let kind = kind as u8;

    let x = parse_u16_param(query, "x")?;
    let y = parse_u16_param(query, "y")?;
    let needs_xy = matches!(
        kind,
        REMOTE_INPUT_MOVE | REMOTE_INPUT_BUTTON_DOWN | REMOTE_INPUT_BUTTON_UP | REMOTE_INPUT_WHEEL
    );
    if needs_xy && (x.is_none() || y.is_none()) {
        return Err("Missing required query parameters: x and y (permille 0..=1000)".to_string());
    }
    let x = x.unwrap_or(0);
    let y = y.unwrap_or(0);
    if x > 1000 || y > 1000 {
        return Err("Invalid query parameters: x and y must be permille 0..=1000".to_string());
    }

    let button = parse_u16_param(query, "button")?.unwrap_or(0);
    if button > 2 {
        return Err(
            "Invalid query parameter: button must be 0 (left), 1 (right) or 2 (middle)".to_string(),
        );
    }

    let wheel = match query.and_then(|q| query_param(q, "wheel")) {
        None => 0i16,
        Some(raw) => raw.trim().parse::<i16>().map_err(|_| {
            "Invalid query parameter: wheel must be an integer -32768..=32767".to_string()
        })?,
    };
    if kind == REMOTE_INPUT_WHEEL && wheel == 0 {
        return Err(
            "Missing or invalid query parameter: wheel must be non-zero for kind=4".to_string(),
        );
    }

    let key_code = parse_u16_param(query, "key")?
        .or(parse_u16_param(query, "key_code")?)
        .unwrap_or(0);
    if matches!(kind, REMOTE_INPUT_KEY_DOWN | REMOTE_INPUT_KEY_UP) && !(1..=255).contains(&key_code)
    {
        return Err(
            "Missing or invalid query parameter: key (Windows virtual-key code 1..=255)"
                .to_string(),
        );
    }

    let modifiers = parse_u16_param(query, "modifiers")?.unwrap_or(0);
    if modifiers > 0x0F {
        return Err("Invalid query parameter: modifiers must be a 4-bit mask 0..=15".to_string());
    }

    let text = query
        .and_then(|q| query_param(q, "text"))
        .unwrap_or_default();
    check_text_len("text", &text, MAX_REMOTE_INPUT_TEXT_CHARS)?;
    if kind == REMOTE_INPUT_TEXT && text.is_empty() {
        return Err("Missing required query parameter: text for kind=7".to_string());
    }

    Ok(TeacherPacket::RemoteInput {
        // Move is fire-and-forget at pointer rate: request_id 0, no ack.
        request_id: if kind == REMOTE_INPUT_MOVE {
            0
        } else {
            request_id
        },
        kind,
        x,
        y,
        button: button as u8,
        wheel,
        key_code,
        modifiers: modifiers as u8,
        text,
    })
}

/// Validated bubble parameters. `machine_number` is an override; when
/// absent each station keeps its persisted number (see lan_server
/// `send_bubble`). Chat defaults to off.
pub(super) struct BubbleParams {
    pub(super) enabled: bool,
    pub(super) locked: bool,
    pub(super) machine_number: Option<String>,
    pub(super) chat_enabled: bool,
}

pub(super) fn parse_bubble_params(query: Option<&str>) -> Result<BubbleParams, String> {
    let enabled = parse_bool_param(query, "enabled")?
        .ok_or_else(|| "Missing required query parameter: enabled=true|false".to_string())?;
    let locked = parse_bool_param(query, "locked")?.unwrap_or(false);
    let chat_enabled = parse_bool_param(query, "chat_enabled")?.unwrap_or(false);
    let machine_number = match query.and_then(|q| query_param(q, "machine_number")) {
        Some(raw) if !raw.trim().is_empty() => Some(validate_machine_number(&raw)?),
        _ => None,
    };
    Ok(BubbleParams {
        enabled,
        locked,
        machine_number,
        chat_enabled,
    })
}

/// Partial per-rule SafeGuard update; at least one rule must be present.
/// Unspecified rules keep each station's current state when merged in
/// lan_server `send_rules`.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct RulesParams {
    pub(super) internet_lock: Option<bool>,
    pub(super) app_lock: Option<bool>,
    pub(super) sensitive_keywords: Option<bool>,
    pub(super) coccoc_lock: Option<bool>,
}

pub(super) fn parse_rules_params(query: Option<&str>) -> Result<RulesParams, String> {
    let params = RulesParams {
        internet_lock: parse_bool_param(query, "internet_lock")?,
        app_lock: parse_bool_param(query, "app_lock")?,
        sensitive_keywords: parse_bool_param(query, "sensitive_keywords")?,
        coccoc_lock: parse_bool_param(query, "coccoc_lock")?,
    };
    if params == RulesParams::default() {
        return Err(
            "Missing query parameters: set at least one of internet_lock, app_lock, sensitive_keywords, coccoc_lock (true|false)"
                .to_string(),
        );
    }
    Ok(params)
}

/// Build a validated ShowMessage packet (`text` is required, title has a
/// teacher-friendly default).
pub(super) fn build_message_packet(
    query: Option<&str>,
    request_id: u64,
) -> Result<TeacherPacket, String> {
    let text = query
        .and_then(|q| query_param(q, "text"))
        .unwrap_or_default();
    if text.trim().is_empty() {
        return Err("Missing required query parameter: text".to_string());
    }
    check_text_len("text", &text, MAX_SHOW_MESSAGE_TEXT_CHARS)?;
    let title = query
        .and_then(|q| query_param(q, "title"))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Thông báo từ giáo viên".to_string());
    check_text_len("title", &title, MAX_SHOW_MESSAGE_TITLE_CHARS)?;
    Ok(TeacherPacket::ShowMessage {
        request_id,
        title,
        text,
    })
}

/// Trần số MAC trong một yêu cầu bật máy qua mạng (phòng máy tối đa
/// 128 kết nối; 256 đủ cho cả phòng kể cả máy đang tắt).
pub(super) const MAX_WOL_MACS: usize = 256;

/// Tên tệp gửi bài phải là một thành phần đường dẫn Windows an toàn
/// thuần túy: không thư mục/traversal, không ký tự cấm, không tên
/// thiết bị CON/NUL/COM1..., không chấm/khoảng trắng cuối tên.

/// (tránh hiểu nhầm bát phân), không ký tự lạ.
pub(super) fn parse_strict_ipv4(raw: &str) -> Option<[u8; 4]> {
    let parts: Vec<&str> = raw.trim().split('.').collect();
    if parts.len() != 4 {
        return None;
    }
    let mut octets = [0u8; 4];
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty()
            || part.len() > 3
            || !part.chars().all(|c| c.is_ascii_digit())
            || (part.len() > 1 && part.starts_with('0'))
        {
            return None;
        }
        octets[i] = part.parse().ok()?;
    }
    Some(octets)
}

/// Địa chỉ broadcast Wake-on-LAN: IPv4 thật trong mạng cục bộ/broadcast
/// toàn mạng. Chặn hostname, cổng chèn thêm, loopback, multicast và
/// 0.0.0.0 — gói WOL chỉ được phát trong LAN của phòng máy.
pub(super) fn validate_wol_broadcast(raw: Option<&str>) -> Result<String, String> {
    let raw = raw.map(str::trim).filter(|v| !v.is_empty());
    let Some(raw) = raw else {
        return Ok("255.255.255.255".to_string());
    };
    let Some(octets) = parse_strict_ipv4(raw) else {
        return Err(format!(
            "Địa chỉ broadcast Wake-on-LAN không hợp lệ: '{raw}' (cần IPv4, ví dụ 255.255.255.255 hoặc 192.168.1.255)."
        ));
    };
    if octets[0] == 0 || octets[0] == 127 || (224..=239).contains(&octets[0]) {
        return Err(format!(
            "Địa chỉ broadcast Wake-on-LAN không hợp lệ: '{raw}' (không dùng loopback/multicast/0.x)."
        ));
    }
    Ok(format!(
        "{}.{}.{}.{}",
        octets[0], octets[1], octets[2], octets[3]
    ))
}

/// Subnet LAN cho khóa Internet: `AUTO` (agent tự suy) hoặc CIDR IPv4
/// nghiêm ngặt `a.b.c.d/prefix` với prefix 1..=32, chuẩn hóa về địa
/// chỉ mạng. `/0` bị từ chối vì nghĩa là toàn bộ Internet — khóa sẽ
/// vô hiệu. Chuỗi lạ không bao giờ được gửi xuống agent.
pub(super) fn validate_lan_subnet(raw: Option<&str>) -> Result<String, String> {
    let raw = raw.map(str::trim).filter(|v| !v.is_empty());
    let Some(raw) = raw else {
        return Ok("AUTO".to_string());
    };
    if raw.eq_ignore_ascii_case("AUTO") {
        return Ok("AUTO".to_string());
    }
    let invalid = || {
        format!(
            "Subnet khóa Internet không hợp lệ: '{raw}' (cần AUTO hoặc CIDR IPv4, ví dụ 192.168.1.0/24)."
        )
    };
    let (ip_part, prefix_part) = raw.split_once('/').ok_or_else(invalid)?;
    if prefix_part.is_empty()
        || prefix_part.len() > 2
        || !prefix_part.chars().all(|c| c.is_ascii_digit())
        || (prefix_part.len() > 1 && prefix_part.starts_with('0'))
    {
        return Err(invalid());
    }
    let prefix: u32 = prefix_part.parse().map_err(|_| invalid())?;
    if prefix == 0 || prefix > 32 {
        return Err(invalid());
    }
    let octets = parse_strict_ipv4(ip_part).ok_or_else(invalid)?;
    let ip = u32::from_be_bytes(octets);
    let mask = u32::MAX << (32 - prefix);
    let network = (ip & mask).to_be_bytes();
    Ok(format!(
        "{}.{}.{}.{}/{}",
        network[0], network[1], network[2], network[3], prefix
    ))
}
