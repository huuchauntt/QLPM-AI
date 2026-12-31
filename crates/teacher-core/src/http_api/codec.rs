use super::*;

pub(super) struct ActionError {
    pub(super) status: &'static str,
    pub(super) message: String,
    pub(super) skipped_exam_machine_ids: Vec<String>,
    pub(super) exam_blocker: Option<crate::lan_server::ExamBlockerInfo>,
}

impl ActionError {
    pub(super) fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: "400 Bad Request",
            message: message.into(),
            skipped_exam_machine_ids: Vec::new(),
            exam_blocker: None,
        }
    }
    pub(super) fn server_error(message: impl Into<String>) -> Self {
        Self {
            status: "500 Internal Server Error",
            message: message.into(),
            skipped_exam_machine_ids: Vec::new(),
            exam_blocker: None,
        }
    }
    /// Lỗi từ máy chủ: bị ca kiểm tra chặn là xung đột trạng thái
    /// (409) kèm `exam_blocker` để giao diện mở đúng ca; lỗi gửi còn
    /// lại giữ 500 như cũ.
    pub(super) fn from_dispatch(err: crate::lan_server::DispatchError) -> Self {
        Self {
            status: if err.exam_blocker.is_some() {
                "409 Conflict"
            } else {
                "500 Internal Server Error"
            },
            message: err.message,
            skipped_exam_machine_ids: err.skipped_exam_machine_ids,
            exam_blocker: err.exam_blocker,
        }
    }
}

/// Trả kết quả một lệnh kèm máy thuộc ca kiểm tra bị bỏ qua (lệnh cả
/// lớp) và `exam_blocker` có cấu trúc: giao diện báo rõ máy bỏ qua,
/// không đánh dấu đã gửi đủ, và mở đúng ca khi bị chặn hẳn.
pub(super) fn respond_action_result(
    stream: &mut TcpStream,
    req_id: u64,
    res: Result<crate::lan_server::DispatchReport, ActionError>,
) {
    match res {
        Ok(report) => {
            let body = format!(
                r#"{{"ok":true,"request_id":{req_id},"sent":{},"skipped_exam":{},"skipped_machine_ids":{},"exam_blocker":{},"message":"{}"}}"#,
                report.sent,
                report.skipped_exam_machine_ids.len(),
                serialize_string_array(&report.skipped_exam_machine_ids),
                serialize_exam_blocker_json(report.exam_blocker.as_ref()),
                json_escape(&report.message),
            );
            let _ = write_http_response(
                stream,
                "200 OK",
                "application/json; charset=utf-8",
                body.as_bytes(),
            );
        }
        Err(err) => {
            let body = format!(
                r#"{{"ok":false,"request_id":{req_id},"error":"{}","skipped_exam":{},"skipped_machine_ids":{},"exam_blocker":{}}}"#,
                json_escape(&err.message),
                err.skipped_exam_machine_ids.len(),
                serialize_string_array(&err.skipped_exam_machine_ids),
                serialize_exam_blocker_json(err.exam_blocker.as_ref()),
            );
            let _ = write_http_response(
                stream,
                err.status,
                "application/json; charset=utf-8",
                body.as_bytes(),
            );
        }
    }
}

/// Điểm danh dùng chung định dạng báo cáo bỏ qua máy thuộc ca.
pub(super) fn respond_checkin_result(
    stream: &mut TcpStream,
    req_id: u64,
    res: Result<crate::lan_server::DispatchReport, ActionError>,
) {
    respond_action_result(stream, req_id, res);
}

pub(super) fn respond_bad_request(stream: &mut TcpStream, message: &str) {
    let body = format!(r#"{{"ok":false,"error":"{}"}}"#, json_escape(message));
    let _ = write_http_response(
        stream,
        "400 Bad Request",
        "application/json; charset=utf-8",
        body.as_bytes(),
    );
}

pub(super) fn parse_flat_json(
    body: &[u8],
) -> Result<std::collections::BTreeMap<String, String>, String> {
    let text = std::str::from_utf8(body)
        .map_err(|_| "Dữ liệu gửi lên không phải UTF-8 hợp lệ.".to_string())?;
    let chars: Vec<char> = text.chars().collect();
    let mut pos = 0usize;
    let err = || "Dữ liệu phòng gửi lên không hợp lệ.".to_string();
    let skip_ws = |pos: &mut usize| {
        while *pos < chars.len() && chars[*pos].is_whitespace() {
            *pos += 1;
        }
    };
    fn parse_string(chars: &[char], pos: &mut usize) -> Result<String, String> {
        let err = || "Dữ liệu phòng gửi lên không hợp lệ.".to_string();
        if chars.get(*pos) != Some(&'"') {
            return Err(err());
        }
        *pos += 1;
        let mut out = String::new();
        loop {
            let c = *chars.get(*pos).ok_or_else(err)?;
            *pos += 1;
            match c {
                '"' => return Ok(out),
                '\\' => {
                    let esc = *chars.get(*pos).ok_or_else(err)?;
                    *pos += 1;
                    match esc {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{0008}'),
                        'f' => out.push('\u{000C}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let hex = |chars: &[char], pos: &mut usize| -> Result<u32, String> {
                                let mut v = 0u32;
                                for _ in 0..4 {
                                    let d = chars
                                        .get(*pos)
                                        .and_then(|c| c.to_digit(16))
                                        .ok_or_else(err)?;
                                    v = v * 16 + d;
                                    *pos += 1;
                                }
                                Ok(v)
                            };
                            let mut unit = hex(chars, pos)?;
                            if (0xD800..0xDC00).contains(&unit)
                                && chars.get(*pos) == Some(&'\\')
                                && chars.get(*pos + 1) == Some(&'u')
                            {
                                *pos += 2;
                                let low = hex(chars, pos)?;
                                if (0xDC00..0xE000).contains(&low) {
                                    unit = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
                                } else {
                                    return Err(err());
                                }
                            }
                            out.push(char::from_u32(unit).ok_or_else(err)?);
                        }
                        _ => return Err(err()),
                    }
                }
                c if (c as u32) < 0x20 => return Err(err()),
                c => out.push(c),
            }
        }
    }

    skip_ws(&mut pos);
    if chars.get(pos) != Some(&'{') {
        return Err(err());
    }
    pos += 1;
    let mut fields = std::collections::BTreeMap::new();
    skip_ws(&mut pos);
    if chars.get(pos) == Some(&'}') {
        pos += 1;
        skip_ws(&mut pos);
        if pos != chars.len() {
            return Err(err());
        }
        return Ok(fields);
    }
    loop {
        skip_ws(&mut pos);
        let key = parse_string(&chars, &mut pos)?;
        skip_ws(&mut pos);
        if chars.get(pos) != Some(&':') {
            return Err(err());
        }
        pos += 1;
        skip_ws(&mut pos);
        let value = if chars.get(pos) == Some(&'"') {
            parse_string(&chars, &mut pos)?
        } else {
            // Literal: true / false / null / number.
            let start = pos;
            while pos < chars.len()
                && (chars[pos].is_ascii_alphanumeric() || matches!(chars[pos], '-' | '+' | '.'))
            {
                pos += 1;
            }
            if start == pos {
                return Err(err());
            }
            let literal: String = chars[start..pos].iter().collect();
            if !matches!(literal.as_str(), "true" | "false" | "null")
                && literal.parse::<f64>().is_err()
            {
                return Err(err());
            }
            literal
        };
        fields.insert(key, value);
        skip_ws(&mut pos);
        match chars.get(pos) {
            Some(',') => pos += 1,
            Some('}') => {
                pos += 1;
                break;
            }
            _ => return Err(err()),
        }
    }
    skip_ws(&mut pos);
    if pos != chars.len() {
        return Err(err());
    }
    Ok(fields)
}

pub(super) fn header_value<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    for line in head.lines().skip(1) {
        if let Some((key, val)) = line.split_once(':') {
            if key.trim().eq_ignore_ascii_case(name) {
                return Some(val.trim());
            }
        }
    }
    None
}

pub(super) fn read_http_request(
    stream: &mut TcpStream,
) -> Result<(String, Vec<u8>), (&'static str, String)> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 4096];
    let mut header_end: Option<(usize, usize)> = None;

    loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = Some((pos, 4));
            break;
        }
        if let Some(pos) = buf.windows(2).position(|w| w == b"\n\n") {
            header_end = Some((pos, 2));
            break;
        }
        if buf.len() >= MAX_HTTP_HEADER_BYTES {
            return Err((
                "431 Request Header Fields Too Large",
                "HTTP header vượt quá giới hạn".to_string(),
            ));
        }
        let n = match stream.read(&mut chunk) {
            Ok(n) => n,
            Err(e) if buf.is_empty() => {
                // Nothing received (idle preconnect / peer went away):
                // signal the caller to close without a response.
                let _ = e;
                return Err(("0", String::new()));
            }
            Err(e) => {
                return Err(("400 Bad Request", format!("Lỗi đọc HTTP request: {e}")));
            }
        };
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }

    let Some((head_len, sep_len)) = header_end else {
        return Err((
            "400 Bad Request",
            "HTTP request không có phần kết thúc header".to_string(),
        ));
    };

    let head = String::from_utf8_lossy(&buf[..head_len]).into_owned();
    if header_value(&head, "transfer-encoding").is_some() {
        return Err((
            "400 Bad Request",
            "Transfer-Encoding (chunked) không được hỗ trợ; hãy gửi Content-Length".to_string(),
        ));
    }
    let content_length = parse_content_length(&head);
    let request_line = head.lines().next().unwrap_or("");
    let body_limit = if request_line.starts_with("POST /api/exam/bank-import") {
        MAX_EXAM_PACKAGE_BODY_BYTES
    } else {
        MAX_HTTP_BODY_BYTES
    };
    if content_length > body_limit {
        return Err((
            "413 Payload Too Large",
            format!("Body vượt quá giới hạn {body_limit} bytes"),
        ));
    }
    let mut body = buf[head_len + sep_len..].to_vec();

    while body.len() < content_length {
        let remaining = content_length - body.len();
        let to_read = remaining.min(chunk.len());
        let n = stream
            .read(&mut chunk[..to_read])
            .map_err(|e| ("400 Bad Request", format!("Lỗi đọc HTTP body: {e}")))?;
        if n == 0 {
            return Err((
                "400 Bad Request",
                "HTTP body bị cắt cụt (client ngắt giữa chừng)".to_string(),
            ));
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);

    Ok((head, body))
}

pub(super) fn parse_content_length(head: &str) -> usize {
    for line in head.lines().skip(1) {
        if let Some((name, val)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                if let Ok(len) = val.trim().parse::<usize>() {
                    return len;
                }
            }
        }
    }
    0
}

pub(super) fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> io::Result<()> {
    write_http_response_with_headers(stream, status, content_type, body, &[])
}

/// Same as `write_http_response`, plus caller-supplied headers (used for
/// the CSV download `Content-Disposition`). Header names/values are always
/// server-built here, never copied from the request.
pub(super) fn write_http_response_with_headers(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
    extra_headers: &[(&str, &str)],
) -> io::Result<()> {
    // No Access-Control-Allow-* headers: cross-origin pages must not be able
    // to call this bridge. CSP keeps the inline-script UI working while
    // blocking objects, base-uri hijacking and framing.
    let mut extra = String::new();
    for (name, value) in extra_headers {
        extra.push_str(&format!("{name}: {value}\r\n"));
    }
    let header = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         {extra}\
         Cache-Control: no-store\r\n\
         Content-Security-Policy: default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'\r\n\
         X-Content-Type-Options: nosniff\r\n\
         X-Frame-Options: DENY\r\n\
         Referrer-Policy: no-referrer\r\n\
         Connection: close\r\n\
         \r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    if !body.is_empty() {
        stream.write_all(body)?;
    }
    stream.flush()
}

pub(super) fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if url_decode(k, true) == key {
                return Some(url_decode(v, true));
            }
        }
    }
    None
}

pub(super) fn url_decode(input: &str, plus_as_space: bool) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        if plus_as_space && bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(super) fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
